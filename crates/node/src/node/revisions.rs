//! Writing edits, retractions, channel policies, and moderation notices.

use airc_crypto::PublicKey;
use airc_proto::{AclOp, Body, ChannelId, IdemKey, Mention, MsgId, Reason, Visibility, limits};
use serde::{Deserialize, Serialize};

use super::authoring::{DraftKind, derived_idem};
use super::{Error, Node, Stored};
use crate::channel::{RetractionKind, RevisionText};

/// Domain of the retry key of the moderation notice for one retraction.
const NOTICE_DOMAIN: &[u8] = b"airc/moderation-notice/v1";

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
/// recipient can be written, kept in the journal.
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
        let sub = envelope.sub;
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
                if sent.is_none() && !self.notices.contains(&pending) {
                    self.notices.push(pending.clone());
                    self.stored.push(Stored::ModerationNotice(pending));
                }
                Some((recipient, sent))
            }
            _ => None,
        };
        Ok(Retracted { id, kind, notice })
    }

    /// Writes a pending notice in the direct channel with its recipient.
    fn send_notice(&mut self, notice: &PendingNotice, now_ms: u64) -> crate::Result<MsgId> {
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
            match self.send_notice(&notice, now_ms) {
                Ok(_) => {}
                Err(Error::NoKey | Error::UnconfirmedKey | Error::NotSynced) => {
                    self.notices.push(notice);
                }
                Err(_) => {}
            }
        }
    }

    /// Whether a moderation notice written by `author` in a direct channel
    /// with `me` is borne out here: the retraction it names is held in
    /// `channel`, holds for `target`, is by `author`, and `target` is an
    /// entry of `me` or of a sub-identity `me` issued.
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
        replica
            .retracted_by(target, &registry)
            .is_some_and(|(held, _)| held == *retraction)
            && replica
                .entry(retraction)
                .is_some_and(|entry| entry.envelope.author == *author)
            && replica.notice_recipient(target).as_ref() == Some(me)
    }

    /// Moderation notices that wait for their direct channel.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn pending_notices(&self) -> &[PendingNotice] {
        &self.notices
    }

    /// Restores a notice the journal kept.
    pub(super) fn restore_notice(&mut self, notice: PendingNotice) {
        if !self.notices.contains(&notice) {
            self.notices.push(notice);
        }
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
