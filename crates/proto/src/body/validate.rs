//! Stateless checks for clear envelope bodies.

use crate::encoding::check_max;
use crate::migration::MigrationId;
use crate::{ChannelId, Error, Mention, MentionTarget, MsgId, Result, TransportKind, Wrap, limits};
use airc_crypto::{PublicKey, Registry, SuiteId};

use super::{AclOp, AvatarFormat, BlobChunk, Body, ContractOp, Dependent, check_ref};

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
    /// The stateless checks of a body in `channel`, written by `author` at
    /// `seq`. Each family's checks are a function of their own.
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
            Self::BlobChunk(chunk) => chunk.validate(suite)?,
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
            } => validate_history_keys(channel, source, cutover, wrap)?,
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
                validate_text(suite, text, mentions)?;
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
            Self::Acl(op) => op.validate(channel, author, seq, registry)?,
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
            } => validate_sub_mention(channel, sub, source, targets)?,
            Self::Contract(op) => op.validate(suite)?,
            Self::Card(card) => card.check()?,
            Self::Status(status) => status.check()?,
            _ => {}
        }
        Ok(())
    }
}

/// Checks text and its mentions in `suite`: sizes, spans, and suite tags.
/// A chat's content and an edit's new text share these checks.
pub(crate) fn validate_text(suite: SuiteId, text: &str, mentions: &[Mention]) -> Result<()> {
    check_max("text", limits::MAX_TEXT_BYTES, text.len())?;
    check_max("mentions", limits::MAX_MENTIONS, mentions.len())?;
    let mut cursor = 0usize;
    for mention in mentions {
        match &mention.target {
            MentionTarget::Identity(key) | MentionTarget::Owner(key) if key.suite != suite => {
                return Err(Error::Invalid("mention target uses another suite"));
            }
            _ => {}
        }
        if let Some(span) = mention.span {
            let (start, end) = (span.start as usize, span.end as usize);
            if start >= end || end > text.len() {
                return Err(Error::Invalid("mention span out of range"));
            }
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return Err(Error::Invalid("mention span splits a character"));
            }
            if start < cursor {
                return Err(Error::Invalid("mention spans overlap or are unordered"));
            }
            cursor = end;
        }
    }
    Ok(())
}

impl BlobChunk {
    /// The piece's hash suite, index, and size.
    fn validate(&self, suite: SuiteId) -> Result<()> {
        if self.hash.suite != suite
            || usize::from(self.index) >= limits::MAX_BLOB_BYTES / limits::BLOB_CHUNK_BYTES
            || self.bytes.is_empty()
        {
            return Err(Error::Invalid("invalid attachment piece"));
        }
        check_max(
            "attachment piece",
            limits::BLOB_CHUNK_BYTES,
            self.bytes.len(),
        )
    }
}

/// A history key delivery: another source, and a wrap in `channel`'s suite.
fn validate_history_keys(
    channel: &ChannelId,
    source: &ChannelId,
    cutover: &MigrationId,
    wrap: &Wrap,
) -> Result<()> {
    let suite = channel.suite();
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
    )
}

/// A sub-channel mention notice: a group channel, and targets in its suite.
fn validate_sub_mention(
    channel: &ChannelId,
    sub: &MsgId,
    source: &MsgId,
    targets: &[MentionTarget],
) -> Result<()> {
    let suite = channel.suite();
    if channel.is_direct() || targets.is_empty() {
        return Err(Error::Invalid("invalid sub-channel mention notice"));
    }
    check_ref(sub, suite)?;
    check_ref(source, suite)?;
    check_max("mentions", limits::MAX_MENTIONS, targets.len())?;
    for target in targets {
        match target {
            MentionTarget::Identity(key) | MentionTarget::Owner(key) if key.suite != suite => {
                return Err(Error::Invalid("mention target uses another suite"));
            }
            _ => {}
        }
    }
    Ok(())
}

impl AclOp {
    /// The checks of a membership operation in `channel` by `author` at
    /// `seq`. A direct channel allows only a rekey to its two members.
    fn validate(
        &self,
        channel: &ChannelId,
        author: &PublicKey,
        seq: u64,
        registry: &Registry,
    ) -> Result<()> {
        let suite = channel.suite();
        if let Some(keys) = self.keys() {
            keys.validate(suite)?;
        }
        if channel.is_direct() {
            // A direct channel has no membership to change. Its two
            // members exchange keys.
            let Self::Rekey(keys) = self else {
                return Err(Error::Invalid("ACL operation in a direct channel"));
            };
            if !keys.fresh || keys.wraps.len() != 2 || !keys.recipients().any(|r| r == author) {
                return Err(Error::Invalid(
                    "direct channel epoch must be wrapped to its two members",
                ));
            }
            return Ok(());
        }
        match self {
            Self::Rotate { consent, keys } => {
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
            Self::Create(genesis, keys) => {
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
            Self::Grant(grant) => {
                if grant.subject.suite != suite || grant.kem_key.suite != suite {
                    return Err(Error::Invalid("grant subject uses another suite"));
                }
                check_max(
                    "delegation chain",
                    limits::MAX_CHAIN_LINKS,
                    grant.chain.len(),
                )?;
            }
            Self::Revoke {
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
            Self::Demote {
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
            Self::Mailbox {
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
            Self::Leave | Self::Rekey(_) | Self::ChannelPolicy { .. } => {}
        }
        Ok(())
    }
}

impl ContractOp {
    /// The checks of a contract operation in `suite`: references, names,
    /// slots, lease, and entry positions.
    fn validate(&self, suite: SuiteId) -> Result<()> {
        for id in self.references() {
            check_ref(id, suite)?;
        }
        match self {
            Self::Declare(declaration) => {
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
            Self::Request { token, .. } => check_name("token", token)?,
            Self::Grant { request: entry, .. } | Self::Extend { renew: entry, .. }
                if entry.author.suite != suite || entry.seq == u64::MAX =>
            {
                return Err(Error::Invalid("invalid contract entry position"));
            }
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
        if self.creator.suite != suite
            || self.creator_kem.suite != suite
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
