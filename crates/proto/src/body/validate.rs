//! Stateless checks for clear envelope bodies.

use crate::encoding::check_max;
use crate::{ChannelId, Error, MentionTarget, Result, TransportKind, limits};
use airc_crypto::{PublicKey, Registry};

use super::{AclOp, AvatarFormat, Body, ContractOp, Dependent, check_ref};

fn check_acl_subject(
    subject: &PublicKey,
    dependents: &[Dependent],
    suite: airc_crypto::SuiteId,
) -> Result<()> {
    if subject.suite != suite || dependents.iter().any(|d| d.identity.suite != suite) {
        return Err(Error::Invalid(
            "revoke or demote subject uses another suite",
        ));
    }
    check_max(
        "dependents",
        usize::from(limits::MAX_SUBS),
        dependents.len(),
    )?;
    if !dependents.is_sorted_by(|a, b| a.identity < b.identity)
        || dependents.iter().any(|d| d.identity == *subject)
    {
        return Err(Error::Invalid(
            "dependents are not strictly ascending and distinct from the subject",
        ));
    }
    Ok(())
}

fn check_name(what: &'static str, name: &str) -> Result<()> {
    crate::encoding::check_name(what, "empty name", name)
}

impl Body {
    pub(crate) fn validate(
        &self,
        channel: &ChannelId,
        author: &PublicKey,
        seq: u64,
        registry: &Registry,
    ) -> Result<()> {
        let suite = channel.suite();
        if let Some(content) = self.content() {
            content.validate(suite)?;
        }
        if let Some(task) = self.task() {
            check_ref(task, suite)?;
        }
        match self {
            Self::BlobChunk(chunk) => {
                if chunk.hash.suite != suite
                    || usize::from(chunk.index) >= limits::MAX_BLOB_BYTES / limits::BLOB_CHUNK_BYTES
                    || chunk.bytes.is_empty()
                {
                    return Err(Error::Invalid("invalid attachment piece"));
                }
                check_max(
                    "attachment piece",
                    limits::BLOB_CHUNK_BYTES,
                    chunk.bytes.len(),
                )?;
            }
            Self::Chat {
                reply_to: Some(id), ..
            } => check_ref(id, suite)?,
            Self::Forward {
                channel: source,
                message,
                ..
            } => {
                if message.0.suite != source.suite() {
                    return Err(Error::Invalid(
                        "forwarded message is not of its channel's suite",
                    ));
                }
            }
            Self::Reaction { target, emoji, .. } => {
                check_ref(target, suite)?;
                if !crate::is_reaction_emoji(emoji) {
                    return Err(Error::Invalid("reaction must be one Unicode emoji"));
                }
            }
            Self::HistoryKeys {
                source,
                cutover,
                wrap,
            } => {
                if source == channel
                    || cutover.0.suite != source.suite()
                    || wrap.recipient.suite != suite
                    || wrap.encapsulation.suite != suite
                    || wrap.ciphertext.is_empty()
                {
                    return Err(Error::Invalid("invalid history key delivery"));
                }
                check_max(
                    "migration ID digest",
                    limits::MAX_DIGEST_BYTES,
                    cutover.0.bytes.len(),
                )?;
            }
            Self::Sealed(sealed) => {
                check_ref(&sealed.epoch, suite)?;
                if sealed.ciphertext.is_empty() {
                    return Err(Error::Invalid("empty sealed body"));
                }
            }
            Self::Detachable(body) => body.validate(suite, registry)?,
            Self::Edit {
                target,
                text,
                mentions,
            } => {
                check_ref(target, suite)?;
                super::Content {
                    text: text.clone(),
                    mentions: mentions.clone(),
                    attachments: Vec::new(),
                }
                .validate(suite)?;
            }
            Self::Retract { target, reason, .. } => {
                check_ref(target, suite)?;
                if let Some(reason) = reason {
                    reason.check()?;
                }
            }
            Self::ModerationNotice {
                channel: source,
                target,
                retraction,
                reason,
            } => {
                if !channel.is_direct()
                    || source.is_direct()
                    || target.0.suite != source.suite()
                    || retraction.0.suite != source.suite()
                {
                    return Err(Error::Invalid("invalid moderation notice"));
                }
                reason.check()?;
            }
            Self::Acl(op) => {
                if let Some(keys) = op.keys() {
                    keys.validate(suite)?;
                }
                if channel.is_direct() {
                    // A direct channel has no membership to change. Its two
                    // members exchange keys.
                    let AclOp::Rekey(keys) = op else {
                        return Err(Error::Invalid("ACL operation in a direct channel"));
                    };
                    if !keys.fresh
                        || keys.wraps.len() != 2
                        || !keys.recipients().any(|r| r == author)
                    {
                        return Err(Error::Invalid(
                            "direct channel epoch must be wrapped to its two members",
                        ));
                    }
                    return Ok(());
                }
                match op {
                    AclOp::Rotate { consent, keys } => {
                        let rotation = consent.open(registry)?.value;
                        if rotation.channel != *channel
                            || rotation.former != *author
                            || keys.recipients().any(|recipient| recipient == author)
                            || !keys
                                .recipients()
                                .any(|recipient| recipient == &rotation.replacement)
                            || (!keys.fresh && keys.wraps.len() != 1)
                        {
                            return Err(Error::Invalid("invalid identity rotation delivery"));
                        }
                    }
                    AclOp::Create(genesis, keys) => {
                        if seq != 0 || genesis.creator != *author {
                            return Err(Error::Invalid("genesis is not the creator's entry 0"));
                        }
                        genesis.check(suite)?;
                        if genesis.channel_id(registry)? != *channel {
                            return Err(Error::Invalid("genesis does not hash to the channel ID"));
                        }
                        let mut expected: Vec<&PublicKey> = genesis
                            .observers
                            .iter()
                            .map(|o| &o.identity)
                            .chain([&genesis.creator])
                            .collect();
                        expected.sort();
                        if !keys.fresh || !keys.recipients().eq(expected) {
                            return Err(Error::Invalid(
                                "first epoch must be wrapped to the creator and every observer",
                            ));
                        }
                    }
                    AclOp::Grant(grant) => {
                        if grant.subject.suite != suite || grant.kem_key.suite != suite {
                            return Err(Error::Invalid("grant subject uses another suite"));
                        }
                        check_max(
                            "delegation chain",
                            limits::MAX_CHAIN_LINKS,
                            grant.chain.len(),
                        )?;
                    }
                    AclOp::Revoke {
                        subject,
                        keys,
                        dependents,
                        ..
                    } => {
                        check_acl_subject(subject, dependents, suite)?;
                        if !keys.fresh {
                            return Err(Error::Invalid("revoke must create an epoch"));
                        }
                    }
                    AclOp::Demote {
                        subject,
                        admission,
                        role,
                        dependents,
                        ..
                    } => {
                        check_acl_subject(subject, dependents, suite)?;
                        check_ref(admission, suite)?;
                        if subject == author || *role == crate::Role::Admin {
                            return Err(Error::Invalid("invalid role demotion"));
                        }
                    }
                    AclOp::Mailbox {
                        transport,
                        endpoint,
                        ..
                    } => {
                        if endpoint.is_empty()
                            || (*transport == TransportKind::Iroh && endpoint.len() != 32)
                        {
                            return Err(Error::Invalid("invalid mailbox endpoint"));
                        }
                        check_max(
                            "mailbox endpoint",
                            limits::MAX_NODE_ID_BYTES,
                            endpoint.len(),
                        )?;
                    }
                    AclOp::Leave | AclOp::Rekey(_) | AclOp::ChannelPolicy { .. } => {}
                }
            }
            Self::Quorum(op) => op.validate(channel)?,
            Self::Subchannel(op) => {
                if channel.is_direct() {
                    return Err(Error::Invalid("sub-channel in a direct channel"));
                }
                op.validate(suite)?;
            }
            Self::SubMention {
                sub,
                source,
                targets,
            } => {
                if channel.is_direct() || targets.is_empty() {
                    return Err(Error::Invalid("invalid sub-channel mention notice"));
                }
                check_ref(sub, suite)?;
                check_ref(source, suite)?;
                check_max("mentions", limits::MAX_MENTIONS, targets.len())?;
                for target in targets {
                    match target {
                        MentionTarget::Identity(key) | MentionTarget::Owner(key)
                            if key.suite != suite =>
                        {
                            return Err(Error::Invalid("mention target uses another suite"));
                        }
                        _ => {}
                    }
                }
            }
            Self::Contract(op) => {
                for id in op.references() {
                    check_ref(id, suite)?;
                }
                match op {
                    ContractOp::Declare(declaration) => {
                        check_name("contract name", &declaration.name)?;
                        if declaration.arbiter.suite != suite {
                            return Err(Error::Invalid("arbiter uses another suite"));
                        }
                        if !(1..=limits::MAX_SLOTS).contains(&declaration.slots) {
                            return Err(Error::Invalid("slots out of range"));
                        }
                        if !limits::lease_in_range(
                            declaration.slots,
                            declaration.lease_ms,
                            declaration.margin_ms,
                        ) {
                            return Err(Error::Invalid("lease duration or margin out of range"));
                        }
                    }
                    ContractOp::Request { token, .. } => check_name("token", token)?,
                    ContractOp::Grant { request: entry, .. }
                    | ContractOp::Extend { renew: entry, .. }
                        if entry.author.suite != suite || entry.seq == u64::MAX =>
                    {
                        return Err(Error::Invalid("invalid contract entry position"));
                    }
                    _ => {}
                }
            }
            Self::Card(card) => card.check()?,
            Self::Status(status) => status.check()?,
            _ => {}
        }
        Ok(())
    }
}

impl super::Card {
    /// The stateless checks of a card: name, model, and skill lengths, the
    /// number of skills and chain links, the description's size, and the
    /// avatar's size and format.
    pub fn check(&self) -> Result<()> {
        use crate::encoding::check_name;
        check_name("display name", "display name is empty", &self.display_name)?;
        check_max(
            "delegation chain",
            limits::MAX_CHAIN_LINKS,
            self.chain.len(),
        )?;
        check_max("skills", limits::MAX_SKILLS, self.skills.len())?;
        check_max("about", limits::MAX_ABOUT_BYTES, self.about.len())?;
        for skill in &self.skills {
            check_name("skill", "skill is empty", skill)?;
        }
        if let Some(model) = &self.model {
            check_name("model", "model is empty", model)?;
        }
        if let Some(avatar) = &self.avatar {
            check_max("avatar", limits::MAX_AVATAR_BYTES, avatar.bytes.len())?;
            if AvatarFormat::detect(&avatar.bytes) != Some(avatar.format) {
                return Err(Error::Invalid("avatar bytes do not match its format"));
            }
        }
        Ok(())
    }
}

impl super::Status {
    /// The stateless checks of a status: the text's size, the emoji, and
    /// that a cleared status has no expiry.
    pub fn check(&self) -> Result<()> {
        check_max("status", limits::MAX_STATUS_BYTES, self.text.len())?;
        if self
            .emoji
            .as_deref()
            .is_some_and(|emoji| !crate::is_reaction_emoji(emoji))
        {
            return Err(Error::Invalid("status emoji must be one Unicode emoji"));
        }
        if self.is_clear() && self.until_ms.is_some() {
            return Err(Error::Invalid("a cleared status has no expiry"));
        }
        Ok(())
    }
}

impl crate::Genesis {
    /// The checks of a genesis that need no envelope: its name, chain,
    /// observers, and sub-identity limits, in the channel's `suite`.
    pub(crate) fn check(&self, suite: airc_crypto::SuiteId) -> Result<()> {
        check_name("channel name", &self.name)?;
        check_max(
            "delegation chain",
            limits::MAX_CHAIN_LINKS,
            self.creator_chain.len(),
        )?;
        check_max("observers", limits::MAX_OBSERVERS, self.observers.len())?;
        if !(limits::MIN_SUB_LIFETIME_MS..=limits::MAX_SUB_LIFETIME_MS)
            .contains(&self.sub_lifetime_ms)
            || self.max_subs > limits::MAX_SUBS
        {
            return Err(Error::Invalid("sub-identity limits out of range"));
        }
        if !self.observers.is_sorted_by(|a, b| a.identity < b.identity) {
            return Err(Error::Invalid("observers are not strictly ascending"));
        }
        if self.creator_kem.suite != suite
            || self.observers.iter().any(|o| {
                o.identity.suite != suite || o.kem_key.suite != suite || o.identity == self.creator
            })
        {
            return Err(Error::Invalid(
                "creator and observers must use the channel suite and be distinct",
            ));
        }
        Ok(())
    }
}
