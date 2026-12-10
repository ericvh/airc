//! Local membership changes and the key epochs they author.

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::{
    AclOp, Body, ChannelId, Delegation, Dependent, Grant, HistoryAccess, IdemKey, KeyUpdate, MsgId,
    Role, Signed,
};

use super::epochs::{KEYS_PER_ENTRY, KeyUpdateKind, Recipient, recipients_of};
use super::{DraftKind, Error, Node};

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

/// A role change that reuses a recorded membership.
pub struct MemberRoleUpdate<'a> {
    /// Member whose role is changing.
    pub subject: &'a PublicKey,
    /// Desired role.
    pub role: Role,
    /// Kind of role change to author.
    pub change: MemberRoleChange,
}

/// A promotion or an in-place demotion.
pub enum MemberRoleChange {
    /// Raise a current member's role.
    Promote,
    /// Lower a current member's role.
    Demote {
        /// Role the member had when the change was requested.
        previous: Role,
    },
}

impl Node {
    /// Changes a current member's role without changing their admission or
    /// history access. A demotion also lowers any helpers above the new role.
    pub fn change_member_role(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        update: MemberRoleUpdate<'_>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let registry = self.registry.clone();
        let replica = self.replica(channel)?;
        let members = replica.members();
        let member = members
            .get(update.subject)
            .ok_or(Error::MemberRoleChanged)?;
        if let MemberRoleChange::Demote { previous } = update.change {
            if member.role != previous || update.role >= previous {
                return Err(Error::MemberRoleChanged);
            }
            let dependents = members
                .iter()
                .filter(|(_, helper)| helper.issued_by(update.subject) && helper.role > update.role)
                .map(|(identity, _)| Dependent {
                    identity: identity.clone(),
                    through_seq: replica.last_seq(identity).map(|(seq, _)| seq),
                })
                .collect();
            let body = Body::Acl(AclOp::Demote {
                subject: update.subject.clone(),
                admission: member.admitted_by.clone(),
                role: update.role,
                through_seq: replica.last_seq(update.subject).map(|(seq, _)| seq),
                dependents,
            });
            return self.author(me, channel, body, Some(idem), now_ms);
        }
        if update.role <= member.role {
            return Err(Error::MemberRoleChanged);
        }
        let admitted = &replica
            .entry(&member.admitted_by)
            .ok_or(Error::NotSynced)?
            .envelope;
        let chain = match &admitted.body {
            Body::Acl(AclOp::Create(genesis, _)) if genesis.creator == *update.subject => {
                genesis.creator_chain.clone()
            }
            Body::Acl(AclOp::Create(..)) => Vec::new(),
            Body::Acl(AclOp::Grant(admission)) => admission.chain.clone(),
            Body::Acl(AclOp::Rotate { consent, .. }) => {
                consent.open(&registry)?.value.replacement_chain
            }
            _ => return Err(Error::NotSynced),
        };
        self.grant(
            me,
            channel,
            MemberAdmission {
                subject: update.subject,
                kem_key: &member.kem_key,
                chain: &chain,
                role: update.role,
                history: HistoryAccess::FromGrant,
            },
            idem,
            now_ms,
        )
    }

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

    /// The subject's admission and permanence in each group where `me`
    /// holds the creator seat.
    pub fn creator_memberships(
        &mut self,
        me: &PublicKey,
        subject: &PublicKey,
    ) -> Vec<(ChannelId, MsgId, bool)> {
        self.channels
            .iter_mut()
            .filter_map(|(channel, replica)| {
                let (admission, permanent) = replica.creator_membership(me, subject)?;
                Some((channel.clone(), admission, permanent))
            })
            .collect()
    }

    /// Revokes the specified admission if `me` still holds the creator seat.
    pub fn revoke_creator_membership(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        admission: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<Option<MsgId>> {
        let Some((current, permanent)) = self.replica(channel)?.creator_membership(me, subject)
        else {
            return Ok(None);
        };
        if &current != admission || permanent {
            return Ok(None);
        }
        self.revoke(me, channel, subject, idem, now_ms).map(Some)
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
