//! Abandoned migration proposals and the unlock of split votes.
//!
//! A voter's store commits an abandonment before it signs one, and from
//! then on refuses to vote for an abandoned proposal. A node that holds an
//! unlock, an abandonment every voter of the pinned policy signed, frees
//! each vote lock that names an abandoned proposal and refuses every
//! certificate of one. Each signer also declares the proposal its store is
//! locked to, and an unlock in which an abandoned proposal's declared votes
//! and the fault bound reach its threshold is refused: such a proposal may
//! already be certifiable from earlier votes. Given that check, no
//! certificate of an abandoned proposal forms while every honest voter
//! keeps its store: each further vote for it would come from a signer of
//! the abandonment. See `docs/identity-recovery.md`, "Split votes".

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Registry, SecretKey};
use airc_proto::ChannelId;
use airc_proto::Error as ProtocolError;
use airc_proto::migration::{
    AbandonmentSignature, MigrationAbandonment, MigrationId, MigrationOwner, MigrationPolicy,
    MigrationUnlock,
};
use serde::{Deserialize, Serialize};

use super::migration::VoteSlot;
use super::{Node, Stored};

/// What a store abandoned and the unlocks it holds, as the checkpoint
/// keeps them. Unlocks are in [`MigrationUnlock::to_bytes`] form.
#[derive(Default, Deserialize, Serialize)]
pub(super) struct SavedAbandonments {
    abandoned: BTreeMap<VoteSlot, BTreeSet<MigrationId>>,
    unlocks: BTreeMap<ChannelId, Vec<Vec<u8>>>,
}

/// The borrowed form of [`SavedAbandonments`], with the same encoding.
#[derive(Serialize)]
pub(super) struct SavedAbandonmentsRef<'a> {
    abandoned: &'a BTreeMap<VoteSlot, BTreeSet<MigrationId>>,
    unlocks: BTreeMap<&'a ChannelId, Vec<&'a Vec<u8>>>,
}

#[derive(Default)]
pub(super) struct Abandonments {
    /// The proposals each voter of this store abandoned, by source and
    /// owner. The store never votes for them again.
    abandoned: BTreeMap<VoteSlot, BTreeSet<MigrationId>>,
    /// Verified unlocks, by source, each with its encoding.
    unlocks: BTreeMap<ChannelId, Vec<(MigrationUnlock, Vec<u8>)>>,
}

impl Abandonments {
    /// Restores saved abandonments; each unlock is verified against the
    /// policy `pinned` returns for its source.
    pub(super) fn from_saved<'a>(
        saved: SavedAbandonments,
        pinned: impl Fn(&ChannelId) -> Option<&'a MigrationPolicy>,
        registry: &Registry,
    ) -> crate::Result<Self> {
        let mut abandonments = Self {
            abandoned: saved.abandoned,
            unlocks: BTreeMap::new(),
        };
        for (source, unlocks) in saved.unlocks {
            let policy = pinned(&source).ok_or(ProtocolError::Invalid(
                "a migration unlock needs the pinned policy of its source",
            ))?;
            for bytes in unlocks {
                abandonments.restore_unlock(bytes, policy, registry)?;
            }
        }
        Ok(abandonments)
    }

    pub(super) fn snapshot(&self) -> SavedAbandonmentsRef<'_> {
        SavedAbandonmentsRef {
            abandoned: &self.abandoned,
            unlocks: self
                .unlocks
                .iter()
                .map(|(source, unlocks)| (source, unlocks.iter().map(|(_, bytes)| bytes).collect()))
                .collect(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.abandoned.is_empty() && self.unlocks.is_empty()
    }

    /// Whether an unlock this node holds abandons `id` of `source`.
    pub(super) fn released(&self, source: &ChannelId, id: &MigrationId) -> bool {
        self.unlocks.get(source).is_some_and(|unlocks| {
            unlocks
                .iter()
                .any(|(unlock, _)| unlock.abandonment().abandoned().contains(id))
        })
    }

    /// Whether the voter of `slot` may not vote for `id`: it abandoned the
    /// proposal, or an unlock did.
    pub(super) fn barred(&self, slot: &VoteSlot, id: &MigrationId) -> bool {
        self.abandoned
            .get(slot)
            .is_some_and(|abandoned| abandoned.contains(id))
            || self.released(&slot.0, id)
    }

    /// Every proposal of `source` an unlock this node holds abandons.
    pub(super) fn released_of(&self, source: &ChannelId) -> BTreeSet<&MigrationId> {
        self.unlocks
            .get(source)
            .into_iter()
            .flatten()
            .flat_map(|(unlock, _)| unlock.abandonment().abandoned())
            .collect()
    }

    fn covers(&self, slot: &VoteSlot, abandonment: &MigrationAbandonment) -> bool {
        self.abandoned.get(slot).is_some_and(|abandoned| {
            abandonment
                .abandoned()
                .iter()
                .all(|id| abandoned.contains(id))
        })
    }

    fn restore_abandonment(&mut self, slot: VoteSlot, abandoned: Vec<MigrationId>) {
        self.abandoned.entry(slot).or_default().extend(abandoned);
    }

    fn holds_unlock(&self, source: &ChannelId, bytes: &[u8]) -> bool {
        self.unlocks
            .get(source)
            .is_some_and(|unlocks| unlocks.iter().any(|(_, held)| held == bytes))
    }

    fn restore_unlock(
        &mut self,
        bytes: Vec<u8>,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> crate::Result<()> {
        let unlock = MigrationUnlock::from_bytes(&bytes)?;
        unlock.verify(&policy.id(registry)?, policy, registry)?;
        let source = unlock.abandonment().source().clone();
        if !self.holds_unlock(&source, &bytes) {
            self.unlocks
                .entry(source)
                .or_default()
                .push((unlock, bytes));
        }
        Ok(())
    }
}

impl Node {
    /// Prepares the abandonment of proposals by the voting key `secret`:
    /// the record that commits it to this store, unless it is committed.
    /// Append the record and replay it before
    /// [`Node::endorse_migration_abandonment`] signs. From then on this
    /// store votes for none of the abandoned proposals. Signing an
    /// abandonment needs no lock and is allowed during a signing hold:
    /// it only bars votes.
    pub fn prepare_migration_abandonment(
        &mut self,
        abandonment: &MigrationAbandonment,
        secret: &SecretKey,
    ) -> crate::Result<Option<Stored>> {
        let slot = self.abandonment_context(abandonment, secret)?.1;
        if self.migrations.abandonments.covers(&slot, abandonment) {
            return Ok(None);
        }
        Ok(Some(Stored::MigrationAbandonment {
            source: slot.0,
            owner: slot.1,
            abandoned: abandonment.abandoned().to_vec(),
        }))
    }

    /// Signs an abandonment this store committed.
    pub fn endorse_migration_abandonment(
        &self,
        abandonment: &MigrationAbandonment,
        secret: &SecretKey,
    ) -> crate::Result<AbandonmentSignature> {
        let (policy, slot) = self.abandonment_context(abandonment, secret)?;
        if !self.migrations.abandonments.covers(&slot, abandonment) {
            return Err(ProtocolError::Invalid(
                "the migration abandonment is not committed to this store",
            )
            .into());
        }
        // The signature declares the proposal this store is locked to, so
        // that an unlock can refuse to abandon one that may be certified.
        let locked = self.migrations.durable_lock(&slot).cloned();
        Ok(abandonment.endorse(abandonment.policy(), policy, locked, secret, &self.registry)?)
    }

    /// Verifies an unlock against the source's pinned policy and returns
    /// the record that keeps it, unless it is kept. Refused when this node
    /// applied a cutover of an abandoned proposal: that certificate formed
    /// before the unlock. Append the record and replay it.
    pub fn prepare_migration_unlock(
        &mut self,
        unlock: &MigrationUnlock,
    ) -> crate::Result<Option<Stored>> {
        self.require_migration_authority()?;
        let abandonment = unlock.abandonment();
        let source = abandonment.source();
        let policy = self.migrations.policy(source)?;
        unlock.verify(&policy.id(&self.registry)?, policy, &self.registry)?;
        if self
            .cutovers
            .known(source)
            .any(|id| abandonment.abandoned().contains(id))
        {
            return Err(ProtocolError::Invalid(
                "a cutover of an abandoned migration proposal is applied",
            )
            .into());
        }
        let bytes = unlock.to_bytes()?;
        if self.migrations.abandonments.holds_unlock(source, &bytes) {
            return Ok(None);
        }
        Ok(Some(Stored::MigrationUnlock { unlock: bytes }))
    }

    /// The proposals of `source` that unlocks this node holds abandon.
    pub fn abandoned_migrations(&self, source: &ChannelId) -> Vec<MigrationId> {
        self.migrations
            .abandonments
            .released_of(source)
            .into_iter()
            .cloned()
            .collect()
    }

    pub(super) fn restore_abandonment(
        &mut self,
        source: ChannelId,
        owner: MigrationOwner,
        abandoned: Vec<MigrationId>,
    ) -> crate::Result<()> {
        let policy = self.migrations.policy(&source)?;
        if !policy.has_owner(&owner) {
            return Err(
                ProtocolError::Invalid("migration voter is outside the pinned electorate").into(),
            );
        }
        for id in &abandoned {
            id.validate_source(&source, &self.registry)?;
        }
        self.migrations
            .abandonments
            .restore_abandonment((source, owner), abandoned);
        Ok(())
    }

    pub(super) fn restore_unlock(&mut self, bytes: Vec<u8>) -> crate::Result<()> {
        let unlock = MigrationUnlock::from_bytes(&bytes)?;
        let policy = self
            .migrations
            .policy(unlock.abandonment().source())?
            .clone();
        self.migrations
            .abandonments
            .restore_unlock(bytes, &policy, &self.registry)
    }

    fn abandonment_context(
        &self,
        abandonment: &MigrationAbandonment,
        secret: &SecretKey,
    ) -> crate::Result<(&MigrationPolicy, VoteSlot)> {
        self.require_migration_authority()?;
        let policy = self.migrations.policy(abandonment.source())?;
        let authority = self.registry.get(secret.suite)?.sig_public(secret)?;
        self.require_current_signer(&authority)?;
        let owner = abandonment.validate_voter(
            &policy.id(&self.registry)?,
            policy,
            &authority,
            &self.registry,
        )?;
        Ok((policy, (abandonment.source().clone(), owner.clone())))
    }
}
