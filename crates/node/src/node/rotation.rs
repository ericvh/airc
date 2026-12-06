//! Consensual replacement of a local member's group identity.

use airc_crypto::PublicKey;
use airc_proto::{AclOp, Body, ChannelId, IdemKey, MsgId, Rotation, Signed, verify_chain};

use super::{Error, KEYS_PER_ENTRY, Node, Reject, recipients_of};

impl Node {
    /// Proof from a local replacement identity. The former member must sign
    /// the membership operation separately.
    pub fn rotation_proof(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        former: &PublicKey,
    ) -> crate::Result<Signed<Rotation>> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let consent = Rotation {
            channel: channel.clone(),
            former: former.clone(),
            replacement: me.clone(),
            replacement_kem: self.kem_key(me)?,
            replacement_chain: local.chain.clone(),
        };
        Ok(Signed::seal(&consent, &local.secret, &self.registry)?)
    }

    /// Transfers the caller's group membership to a consenting new key.
    /// The replacement inherits the caller's role and the epoch keys it held.
    pub fn rotate_identity(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        consent: Signed<Rotation>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let rotation = consent.open(&self.registry)?.value;
        if rotation.channel != *channel || rotation.former != *me {
            return Err(airc_proto::Error::Invalid("rotation does not name this member").into());
        }
        let principal = verify_chain(
            &rotation.replacement_chain,
            &rotation.replacement,
            Some(channel),
            now_ms,
            &self.registry,
        )?;
        let draft = self.draft(me, channel, false)?;
        let replica = self.replica(channel)?;
        let mut members = replica.members_at(&draft.auth);
        let old = members.remove(me).ok_or(Reject::NotMember)?;
        if !old.can_rotate_to(me, &rotation.replacement, &principal.owner, principal.kind) {
            return Err(Reject::Chain.into());
        }
        if members.contains_key(&rotation.replacement) {
            return Err(airc_proto::Error::Invalid(
                "the replacement already belongs to the channel",
            )
            .into());
        }
        let held = replica.held_keys(me);
        let mut deliveries = held.chunks(KEYS_PER_ENTRY);
        let final_history = deliveries.next_back().unwrap_or_default();
        let registry = self.registry.clone();
        let suite = registry.get(channel.suite())?;
        let recipient = |history: &[_]| {
            (
                rotation.replacement.clone(),
                rotation.replacement_kem.clone(),
                history.to_vec(),
            )
        };
        for history in deliveries {
            let draft = self.draft(me, channel, false)?;
            let covered: Vec<_> = history.iter().map(|(id, _)| id).collect();
            let material = airc_proto::encode(&(&rotation.replacement, idem, covered))?;
            let digest = suite.hash(&[b"airc/rotation-history-retry/v1", &material]);
            let retry = digest
                .bytes
                .first_chunk::<16>()
                .ok_or(airc_proto::Error::Invalid(
                    "suite hash is too short for rotation retry keys",
                ))?;
            let retry = IdemKey(*retry);
            if self.existing(me, channel, Some(retry))?.is_some() {
                continue;
            }
            let keys = self.key_update(me, channel, draft.seq, false, vec![recipient(history)])?;
            let body = Body::Acl(AclOp::Rotate {
                consent: consent.clone(),
                keys,
            });
            self.commit(me, channel, draft, body, Some(retry), now_ms)?;
        }
        let draft = self.draft(me, channel, false)?;
        let mut recipients = recipients_of(&members);
        recipients.push(recipient(final_history));
        let keys = self.key_update(me, channel, draft.seq, true, recipients)?;
        let body = Body::Acl(AclOp::Rotate { consent, keys });
        self.commit(me, channel, draft, body, Some(idem), now_ms)
    }
}
