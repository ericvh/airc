//! Local membership changes and the key epochs they author.

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::{
    AclOp, Body, ChannelId, Delegation, Grant, HistoryAccess, IdemKey, KeyUpdate, MsgId, Role,
    Signed,
};

use super::epochs::{KEYS_PER_ENTRY, KeyUpdateKind, Recipient, recipients_of};
use super::{DraftKind, Node};

/// Admission or access changes for a group member.
pub struct MemberAdmission<'a> {
    /// Identity receiving the grant.
    pub subject: &'a PublicKey,
    /// Encryption key supplied by the subject.
    pub kem_key: &'a KemPublicKey,
    /// Subject's delegation chain, root first.
    pub chain: &'a [Signed<Delegation>],
    /// Role to grant.
    pub role: Role,
    /// History access to grant.
    pub history: HistoryAccess,
}

impl Node {
    /// Admits `subject`, or raises its role or history access.
    ///
    /// Admitting creates a key epoch for the new membership. With full
    /// history the subject is also given every earlier content key `me`
    /// holds; otherwise it can read content from this epoch on. `kem_key` is
    /// the subject's KEM key, obtained from the subject.
    pub fn grant(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        admission: MemberAdmission<'_>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let MemberAdmission {
            subject,
            kem_key,
            chain,
            role,
            history,
        } = admission;
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.verify_membership_delegation(chain, subject, channel, now_ms)?;
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let members = self.replica(channel)?.members_at(&draft.auth);
        let may_deliver = members
            .get(me)
            .is_some_and(|member| member.role >= Role::Operator);
        let held = self.replica(channel)?.held_keys(me);
        let mut earlier = match history {
            HistoryAccess::Full => held,
            HistoryAccess::FromGrant => held
                .into_iter()
                .map(|(id, keys)| (id, keys.control_only()))
                .collect(),
        };
        // What does not fit this entry follows in entries of its own.
        let mut later = earlier.split_off(earlier.len().min(KEYS_PER_ENTRY));
        let mut wrapped_to = kem_key.clone();
        let keys = match members.get(subject) {
            // An existing member's role changes nothing about keys. Raising
            // its history access delivers the earlier content keys.
            Some(member) if history > member.history => {
                wrapped_to = member.kem_key.clone();
                let recipient = Recipient {
                    earlier,
                    ..Recipient::new(subject.clone(), wrapped_to.clone())
                };
                self.key_update(
                    draft.slot(me, channel),
                    KeyUpdateKind::EarlierOnly,
                    vec![recipient],
                )?
            }
            Some(_) => {
                later.clear();
                KeyUpdate::default()
            }
            None => {
                let mut recipients = recipients_of(&members);
                recipients.push(Recipient {
                    earlier,
                    ..Recipient::new(subject.clone(), kem_key.clone())
                });
                self.key_update(draft.slot(me, channel), KeyUpdateKind::NewEpoch, recipients)?
            }
        };
        let grant = Grant {
            subject: subject.clone(),
            chain: chain.to_vec(),
            role,
            history,
            kem_key: kem_key.clone(),
            keys,
        };
        let body = Body::Acl(AclOp::Grant(grant));
        let id = self.commit(me, channel, draft, body, Some(idem), now_ms)?;
        // The grant is already committed. A member admitting its helper may
        // lack authority to send the remaining keys in a separate Rekey.
        let needs_delivery = !later.is_empty()
            && (!may_deliver
                || self
                    .deliver(me, channel, subject, &wrapped_to, later, now_ms)
                    .is_err());
        if needs_delivery && self.locals.contains_key(subject) {
            let _ = self.request_keys(subject, channel, None, now_ms);
        }
        Ok(id)
    }

    /// Removes `subject` and creates a key epoch without it. The subject's
    /// entries held by this node stay valid; later ones that do not
    /// acknowledge the revoke are void.
    pub fn revoke(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let mut dependents = self.dependents(channel, &draft.auth, subject)?;
        let replica = self.replica(channel)?;
        let through_seq = replica.last_seq(subject).map(|(seq, _)| seq);
        let mut members = replica.members_at(&draft.auth);
        if members.get(subject).is_some_and(|m| m.permanent) {
            dependents.clear();
        } else {
            members.remove(subject);
            for dependent in &dependents {
                members.remove(&dependent.identity);
            }
        }
        let keys = self.key_update(
            draft.slot(me, channel),
            KeyUpdateKind::NewEpoch,
            recipients_of(&members),
        )?;
        let op = AclOp::Revoke {
            subject: subject.clone(),
            through_seq,
            dependents,
            keys,
        };
        self.commit(me, channel, draft, Body::Acl(op), Some(idem), now_ms)
    }

    /// Leaves a group channel. An operator or admin creates the next key epoch.
    pub fn leave(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.remove_subs(me, channel, now_ms)?;
        self.author(me, channel, Body::Acl(AclOp::Leave), Some(idem), now_ms)
    }
}
