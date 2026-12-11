//! Writing edits, retractions, channel policies, and moderation notices.

use airc_crypto::PublicKey;
use airc_proto::{
    AclOp, Body, ChannelId, IdemKey, Mention, MsgId, Reason, Visibility, decode_strict, encode,
    limits,
};
use serde::{Deserialize, Serialize};

use super::authoring::{DraftKind, NOTICE_DOMAIN, derived_idem};
use super::{Error, Node, Stored};
use crate::channel::{RetractionKind, RevisionText};

/// New text and mentions for a chat message of the writer.
pub struct EditMessage {
    /// The message revised.
    pub target: MsgId,
    /// The new text.
    pub text: String,
    /// The new addressees.
    pub mentions: Vec<Mention>,
}

/// A retraction to write.
pub struct RetractMessage {
    /// The message retracted.
    pub target: MsgId,
    /// Whether a moderation retraction shows a placeholder. A self
    /// retraction is always shown.
    pub visibility: Visibility,
    /// Why, for a moderation retraction. The author is always told.
    pub reason: Option<Reason>,
    /// Whether the reason is written in the retraction, where every member
    /// reads it.
    pub public: bool,
}

/// A retraction written, and what became of its notice.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Retracted {
    /// The retraction entry.
    pub id: MsgId,
    /// Self retraction or moderation retraction.
    pub kind: RetractionKind,
    /// For a moderation retraction: the identity told, and the notice in
    /// its direct channel, `None` while it waits.
    pub notice: Option<(PublicKey, Option<MsgId>)>,
}

/// A moderation notice that waits until the direct channel with its
/// recipient can be written. The journal and checkpoints keep it as a
/// [`SealedNotice`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PendingNotice {
    /// The moderator, a local identity.
    pub moderator: PublicKey,
    /// The author of the retracted message, or the issuer of a
    /// sub-identity author.
    pub recipient: PublicKey,
    /// Channel of the retracted message.
    pub channel: ChannelId,
    /// The retracted message.
    pub target: MsgId,
    /// The retraction.
    pub retraction: MsgId,
    /// Why.
    pub reason: Reason,
}

/// Key derivation context of the key that seals queued moderation notices.
const NOTICE_SEAL_CONTEXT: &str = "airc queued moderation notice v1";

/// A [`PendingNotice`] as the journal and checkpoints keep it: the
/// moderator in clear, the notice sealed with the suite AEAD under a key
/// derived from the moderator's identity secret key. Whoever cannot read
/// the moderator's secret key cannot read the reason, a reason withheld
/// from the public retraction included.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SealedNotice {
    /// The moderator, a local identity, whose secret key opens the notice.
    pub moderator: PublicKey,
    /// AEAD nonce, fresh for each notice.
    #[serde(with = "airc_crypto::bytes")]
    pub nonce: Vec<u8>,
    /// The canonical encoding of the [`PendingNotice`], sealed. The
    /// associated data is the context and the encoded moderator.
    #[serde(with = "airc_crypto::bytes")]
    pub ciphertext: Vec<u8>,
}

/// A notice that waits, in clear for the node and sealed for storage.
#[derive(Clone, Debug)]
pub(super) struct QueuedNotice {
    pub(super) notice: PendingNotice,
    pub(super) sealed: SealedNotice,
}

impl Node {
    /// Writes an edit of a chat message `me` wrote and can read: new text
    /// and mentions, in the message's stream. Refused when the channel
    /// policy disallows edits, after [`limits::EDIT_WINDOW_MS`] from the
    /// message by `now_ms`, and for a retracted message.
    pub fn edit(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        edit: EditMessage,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let EditMessage {
            target,
            text,
            mentions,
        } = edit;
        let (reader, replica, registry) = self.reading(me, channel)?;
        if replica.is_retracted(&target, registry) {
            return Err(Error::NotEditable("the message was retracted"));
        }
        let Some((envelope, body)) = replica.raw_entry(reader.identity, &target, registry) else {
            return Err(Error::UnknownMessage);
        };
        if !matches!(body, Body::Chat { .. }) {
            return Err(Error::NotEditable("only a chat message can be edited"));
        }
        if envelope.author != *me {
            return Err(Error::NotEditable("only the author can edit a message"));
        }
        if replica.policy().is_some_and(|policy| !policy.edits) {
            return Err(Error::NotEditable(
                "the channel policy does not allow edits",
            ));
        }
        if now_ms < envelope.timestamp_ms || now_ms - envelope.timestamp_ms > limits::EDIT_WINDOW_MS
        {
            return Err(Error::NotEditable("the edit window has passed"));
        }
        let sub = envelope.sub.clone();
        self.author_in(
            me,
            channel,
            sub.as_ref(),
            Body::Edit {
                target,
                text,
                mentions,
            },
            Some(idem),
            now_ms,
        )
    }

    /// Every revision of a chat message `me` can read: the original, then
    /// each valid edit by log position. `None` for a message `me` cannot
    /// read, such as a retracted one.
    pub fn revisions(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
    ) -> crate::Result<Option<Vec<RevisionText>>> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica.revisions(reader.identity, message, registry))
    }

    /// Retracts a chat message `me` has authority over. A moderation
    /// retraction also tells the author, or the issuer of a sub-identity
    /// author, in their direct channel; when that channel cannot be written
    /// yet, the notice waits in the journal and [`Node::tick`] retries it.
    pub fn retract(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        retract: RetractMessage,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<Retracted> {
        let RetractMessage {
            target,
            visibility,
            reason,
            public,
        } = retract;
        let existing = self.existing(me, channel, Some(idem))?;
        let registry = self.registry.clone();
        // The retraction cites the membership the draft of the entry will.
        let auth = self.draft(me, channel, DraftKind::Next)?.auth;
        let replica = self.replica(channel)?;
        if existing.is_none() {
            if replica.is_retracted(&target, &registry) {
                return Err(Error::NotRetractable("the message is already retracted"));
            }
            match replica.raw_entry(me, &target, &registry) {
                Some((_, Body::Chat { .. })) => {}
                Some(_) => {
                    return Err(Error::NotRetractable(
                        "only a chat message can be retracted",
                    ));
                }
                None => return Err(Error::UnknownMessage),
            }
        }
        // A retry reports the retraction it wrote, whatever the membership
        // has become since.
        let held = existing
            .as_ref()
            .and_then(|_| replica.retracted_by(&target, &registry))
            .map(|(_, kind)| kind);
        let kind = match held {
            Some(kind) => kind,
            None => replica
                .retraction_authority(me, &auth, &target, &registry)
                .ok_or(Error::NotRetractable(
                    "this identity has no authority to retract the message",
                ))?,
        };
        let recipient = replica.notice_recipient(&target);
        let (visibility, written_reason) = match kind {
            RetractionKind::SelfRetraction => (Visibility::Shown, None),
            RetractionKind::Moderation => (visibility, reason.clone().filter(|_| public)),
        };
        let id = match existing {
            Some(id) => id,
            None => self.author(
                me,
                channel,
                Body::Retract {
                    target: target.clone(),
                    visibility,
                    reason: written_reason,
                },
                Some(idem),
                now_ms,
            )?,
        };
        let notice = match (kind, recipient) {
            (RetractionKind::Moderation, Some(recipient)) if recipient != *me => {
                let pending = PendingNotice {
                    moderator: me.clone(),
                    recipient: recipient.clone(),
                    channel: channel.clone(),
                    target,
                    retraction: id.clone(),
                    reason: reason.unwrap_or(Reason {
                        code: airc_proto::ReasonCode::Other,
                        text: None,
                    }),
                };
                let sent = self.send_notice(&pending, now_ms).ok();
                if sent.is_none() && !self.notices.iter().any(|q| q.notice == pending) {
                    let sealed = self.seal_notice(&pending)?;
                    self.stored
                        .push(Stored::SealedModerationNotice(sealed.clone()));
                    self.notices.push(QueuedNotice {
                        notice: pending,
                        sealed,
                    });
                }
                Some((recipient, sent))
            }
            _ => None,
        };
        Ok(Retracted { id, kind, notice })
    }

    /// Writes a pending notice in the direct channel with its recipient.
    fn send_notice(&mut self, notice: &PendingNotice, now_ms: u64) -> crate::Result<MsgId> {
        self.require_lifecycle_writable(&notice.channel)?;
        let idem = derived_idem(
            &self.registry,
            notice.channel.suite(),
            &[NOTICE_DOMAIN, &notice.retraction.0.bytes],
        )?;
        let direct = self.direct(&notice.moderator, &notice.recipient)?;
        self.author(
            &notice.moderator,
            &direct,
            Body::ModerationNotice {
                channel: notice.channel.clone(),
                target: notice.target.clone(),
                retraction: notice.retraction.clone(),
                reason: notice.reason.clone(),
            },
            Some(idem),
            now_ms,
        )
    }

    /// Retries the moderation notices that wait. A notice that fails for a
    /// reason that time does not clear, such as a moderator that is no
    /// longer local, is dropped: it was the moderator's courtesy, and the
    /// retraction holds without it.
    pub(super) fn send_pending_notices(&mut self, now_ms: u64) {
        for notice in std::mem::take(&mut self.notices) {
            match self.send_notice(&notice.notice, now_ms) {
                Ok(_) => {}
                Err(
                    Error::NoKey | Error::UnconfirmedKey | Error::NotSynced | Error::SigningHeld,
                ) => {
                    self.notices.push(notice);
                }
                Err(_) => {}
            }
        }
    }

    /// Whether a moderation notice written by `author` in a direct channel
    /// with `me` is borne out here: the retraction it names is held in
    /// `channel`, is by `author`, has authority over `target`, a retraction
    /// holds for `target` (this one or another), and `target` is an entry
    /// of `me` or of a sub-identity `me` issued.
    pub fn notice_holds(
        &mut self,
        me: &PublicKey,
        author: &PublicKey,
        channel: &ChannelId,
        target: &MsgId,
        retraction: &MsgId,
    ) -> bool {
        let registry = self.registry.clone();
        let Some(replica) = self.channels.get_mut(channel) else {
            return false;
        };
        replica.retraction_holds(target, retraction, author, &registry)
            && replica.notice_recipient(target).as_ref() == Some(me)
    }

    /// Moderation notices that wait for their direct channel.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn pending_notices(&self) -> Vec<PendingNotice> {
        self.notices.iter().map(|q| q.notice.clone()).collect()
    }

    /// The key that seals the notices of local identity `moderator`.
    fn notice_key(
        &self,
        moderator: &PublicKey,
    ) -> crate::Result<(airc_crypto::SymmetricKey, &dyn airc_crypto::Suite)> {
        let local = self.locals.get(moderator).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(moderator.suite)?;
        let key = suite.derive_key(
            NOTICE_SEAL_CONTEXT,
            local.secret.expose(),
            suite.aead_key_len(),
        );
        Ok((key, suite))
    }

    /// Associated data of a sealed notice of `moderator`.
    fn notice_aad(moderator: &PublicKey) -> crate::Result<Vec<u8>> {
        Ok([NOTICE_SEAL_CONTEXT.as_bytes(), &encode(moderator)?].concat())
    }

    /// Seals `notice` for the journal under its moderator's key.
    pub(super) fn seal_notice(&mut self, notice: &PendingNotice) -> crate::Result<SealedNotice> {
        let nonce_len = self.registry.get(notice.moderator.suite)?.aead_nonce_len();
        let mut nonce = vec![0u8; nonce_len];
        self.entropy.fill(&mut nonce)?;
        let (key, suite) = self.notice_key(&notice.moderator)?;
        let plain = encode(notice)?;
        let ciphertext = suite.seal(&key, &nonce, &Self::notice_aad(&notice.moderator)?, &plain)?;
        Ok(SealedNotice {
            moderator: notice.moderator.clone(),
            nonce,
            ciphertext,
        })
    }

    /// The notice `sealed` holds. `None` when its moderator is no longer
    /// local or it does not open.
    fn open_notice(&self, sealed: &SealedNotice) -> Option<PendingNotice> {
        let (key, suite) = self.notice_key(&sealed.moderator).ok()?;
        let aad = Self::notice_aad(&sealed.moderator).ok()?;
        let plain = suite
            .open(&key, &sealed.nonce, &aad, &sealed.ciphertext)
            .ok()?;
        let notice: PendingNotice = decode_strict(&plain).ok()?;
        (notice.moderator == sealed.moderator).then_some(notice)
    }

    pub(super) fn discard_channel_notices(&mut self, channel: &ChannelId) {
        self.notices
            .retain(|queued| &queued.notice.channel != channel);
    }

    /// Restores a sealed notice the journal or a checkpoint kept. A notice
    /// whose moderator is no longer local is dropped, as
    /// [`Node::send_pending_notices`] would drop it.
    pub(super) fn restore_sealed_notice(&mut self, sealed: SealedNotice) {
        if let Some(notice) = self.open_notice(&sealed)
            && self.require_not_deleted(&notice.channel).is_ok()
            && !self.notices.iter().any(|q| q.notice == notice)
        {
            self.notices.push(QueuedNotice { notice, sealed });
        }
    }

    /// Restores a notice that a build before journal version 29 kept in
    /// clear, and seals it. The driver then writes a checkpoint, which
    /// replaces the clear record: see [`Node::holds_clear_notices`].
    pub(super) fn restore_clear_notice(&mut self, notice: PendingNotice) -> crate::Result<()> {
        self.clear_notices = true;
        if self.require_not_deleted(&notice.channel).is_err()
            || self.notices.iter().any(|q| q.notice == notice)
        {
            return Ok(());
        }
        match self.seal_notice(&notice) {
            Ok(sealed) => self.notices.push(QueuedNotice { notice, sealed }),
            // The moderator is no longer local: the notice would be dropped.
            Err(Error::UnknownIdentity) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Whether a restored record or checkpoint held a moderation notice in
    /// clear, as builds before journal version 29 wrote it. The driver
    /// writes a checkpoint, which holds the notices sealed and replaces
    /// the records and the checkpoint that held them in clear, and compacts
    /// the journal. Cleared by [`Node::checkpoint_written`].
    pub fn holds_clear_notices(&self) -> bool {
        self.clear_notices
    }

    /// Sets the channel policy of a group channel. Admins only.
    pub fn set_channel_policy(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        policy: crate::Policy,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(
            me,
            channel,
            Body::Acl(AclOp::ChannelPolicy {
                edits: policy.edits,
                operator_retraction: policy.operator_retraction,
            }),
            Some(idem),
            now_ms,
        )
    }

    /// The current policy of a group channel; `None` for a direct channel.
    pub fn channel_policy(&mut self, channel: &ChannelId) -> crate::Result<Option<crate::Policy>> {
        Ok(self.replica(channel)?.policy())
    }
}
