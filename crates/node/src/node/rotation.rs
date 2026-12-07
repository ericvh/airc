//! Consensual replacement of a local member's group identity.

use airc_crypto::PublicKey;
use airc_proto::{AclOp, Body, ChannelId, IdemKey, MsgId, QuorumKind, Rotation, Signed};

use super::epochs::KEYS_PER_ENTRY;
use super::{DraftKind, Error, KeyUpdateKind, Node, Recipient, Reject, recipients_of};

impl Node {
    /// Proof from a local replacement identity. The former member must sign
    /// the membership operation separately.
    pub fn rotation_proof(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        former: &PublicKey,
        now_ms: u64,
    ) -> crate::Result<Signed<Rotation>> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        self.verify_current_delegation(&local.chain, me, Some(channel), now_ms)?;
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
        let principal = self.verify_current_delegation(
            &rotation.replacement_chain,
            &rotation.replacement,
            Some(channel),
            now_ms,
        )?;
        // The rotation carries no cutoffs for the sub-identities it removes.
        self.remove_subs(me, channel, now_ms)?;
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let replica = self.replica(channel)?;
        let mut members = replica.members_at(&draft.auth);
        members.remove(me).ok_or(Reject::NotMember)?;
        if !replica.rotation_key_is_fresh(&draft.auth, &rotation.replacement) {
            return Err(airc_proto::Error::Invalid(
                "the replacement key has belonged to this channel",
            )
            .into());
        }
        if !replica.can_rotate_at(&draft.auth, me, &rotation.replacement, &principal) {
            return Err(Reject::Chain.into());
        }
        let held = replica.held_keys(me);
        if self.contracts(me, channel)?.iter().any(|contract| {
            contract.arbiter_present
                && contract.declaration.arbiter == *me
                && (contract.declared_by == *me
                    || contract
                        .tokens
                        .values()
                        .any(|token| !token.leases.is_empty()))
        }) {
            return Err(airc_proto::Error::Invalid(
                "the member is a named arbiter for a live contract",
            )
            .into());
        }
        for state in self.quorums(me, channel)? {
            if matches!(state.declaration.kind, QuorumKind::Vote { .. }) && state.outcome.is_some()
            {
                continue;
            }
            let electorate = &state.electorates[&state.position.epoch];
            let Some(owner) = electorate.get(me) else {
                continue;
            };
            if (state.author == *me
                || state.ballots.contains_key(owner)
                || !state.leases.is_empty())
                && electorate
                    .keys()
                    .filter(|identity| members.contains_key(*identity))
                    .count()
                    < state.required
            {
                return Err(airc_proto::Error::Invalid(
                    "the current electorate needs this signer to certify its replacement",
                )
                .into());
            }
        }
        let mut deliveries = held.chunks(KEYS_PER_ENTRY);
        let final_history = deliveries.next_back().unwrap_or_default();
        let registry = self.registry.clone();
        let suite = registry.get(channel.suite())?;
        let recipient = |history: &[_]| Recipient {
            earlier: history.to_vec(),
            ..Recipient::new(
                rotation.replacement.clone(),
                rotation.replacement_kem.clone(),
            )
        };
        for history in deliveries {
            let draft = self.draft(me, channel, DraftKind::Next)?;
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
            let keys = self.key_update(
                draft.slot(me, channel),
                KeyUpdateKind::EarlierOnly,
                vec![recipient(history)],
            )?;
            let body = Body::Acl(AclOp::Rotate {
                consent: consent.clone(),
                keys,
            });
            self.commit(me, channel, draft, body, Some(retry), now_ms)?;
        }
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let mut recipients = recipients_of(&members);
        recipients.push(recipient(final_history));
        let keys = self.key_update(draft.slot(me, channel), KeyUpdateKind::NewEpoch, recipients)?;
        let body = Body::Acl(AclOp::Rotate { consent, keys });
        self.commit(me, channel, draft, body, Some(idem), now_ms)
    }
}
