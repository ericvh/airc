//! Fixed, locally authenticated policy pins and one-vote reservations.

use std::collections::{BTreeMap, btree_map::Entry};

use airc_crypto::{Registry, SecretKey};
use airc_proto::migration::{
    MigrationCertificate, MigrationHistory, MigrationId, MigrationOwner, MigrationPolicy,
    MigrationPolicyId, MigrationProposal, MigrationVote,
};
use airc_proto::{ChannelId, Error as ProtocolError};
use serde::{Deserialize, Serialize};

use super::{Node, Stored};

type VoteSlot = (ChannelId, MigrationOwner);

#[derive(Default, Deserialize, Serialize)]
pub(super) struct SavedMigrations {
    policies: BTreeMap<ChannelId, MigrationPolicy>,
    locks: BTreeMap<VoteSlot, MigrationId>,
}

#[derive(Default)]
pub(super) struct Migrations {
    saved: SavedMigrations,
    pending: SavedMigrations,
}

impl Migrations {
    pub(super) fn from_saved(saved: SavedMigrations, registry: &Registry) -> crate::Result<Self> {
        for (source, policy) in &saved.policies {
            if source != policy.source() {
                return Err(
                    ProtocolError::Invalid("migration pin belongs to another channel").into(),
                );
            }
            policy.id(registry)?;
        }
        let migrations = Self {
            saved,
            pending: SavedMigrations::default(),
        };
        for (slot, proposal) in &migrations.saved.locks {
            migrations.validate_lock(slot, proposal, registry)?;
        }
        Ok(migrations)
    }

    pub(super) fn snapshot(&self) -> &SavedMigrations {
        &self.saved
    }

    pub(super) fn is_empty(&self) -> bool {
        self.saved.policies.is_empty() && self.pending.policies.is_empty()
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.pending.policies.is_empty() || !self.pending.locks.is_empty()
    }

    fn policy(&self, source: &ChannelId) -> crate::Result<&MigrationPolicy> {
        self.saved.policies.get(source).ok_or_else(|| {
            ProtocolError::Invalid("channel migration policy is not durably pinned").into()
        })
    }

    fn reserve_policy(&mut self, policy: &MigrationPolicy) -> crate::Result<bool> {
        reserve(
            &self.saved.policies,
            &mut self.pending.policies,
            policy.source(),
            policy,
            "conflicting channel migration policy",
        )
    }

    pub(super) fn restore_policy(
        &mut self,
        policy: MigrationPolicy,
        registry: &Registry,
    ) -> crate::Result<()> {
        policy.id(registry)?;
        if self.reserve_policy(&policy)? {
            let source = policy.source().clone();
            self.pending.policies.remove(&source);
            self.saved.policies.insert(source, policy);
        }
        Ok(())
    }

    fn validate_lock(
        &self,
        slot: &VoteSlot,
        proposal: &MigrationId,
        registry: &Registry,
    ) -> crate::Result<()> {
        let (source, owner) = slot;
        if !self.policy(source)?.has_owner(owner) {
            return Err(
                ProtocolError::Invalid("migration voter is outside the pinned electorate").into(),
            );
        }
        proposal.validate_source(source, registry)?;
        Ok(())
    }

    fn reserve_vote(&mut self, slot: &VoteSlot, proposal: &MigrationId) -> crate::Result<bool> {
        reserve(
            &self.saved.locks,
            &mut self.pending.locks,
            slot,
            proposal,
            "owner already locked a different channel migration",
        )
    }

    pub(super) fn restore_vote(
        &mut self,
        source: ChannelId,
        owner: MigrationOwner,
        proposal: MigrationId,
        registry: &Registry,
    ) -> crate::Result<()> {
        let slot = (source, owner);
        self.validate_lock(&slot, &proposal, registry)?;
        if self.reserve_vote(&slot, &proposal)? {
            self.pending.locks.remove(&slot);
            self.saved.locks.insert(slot, proposal);
        }
        Ok(())
    }
}

// Once a write has been attempted, keep its reservation even if storage
// reports a failure. A retry of the same value can make it durable.
fn reserve<K: Clone + Ord, V: Clone + Eq>(
    saved: &BTreeMap<K, V>,
    pending: &mut BTreeMap<K, V>,
    key: &K,
    value: &V,
    conflict: &'static str,
) -> crate::Result<bool> {
    if let Some(known) = saved.get(key) {
        return if known == value {
            Ok(false)
        } else {
            Err(ProtocolError::Invalid(conflict).into())
        };
    }
    match pending.entry(key.clone()) {
        Entry::Occupied(known) if known.get() != value => {
            return Err(ProtocolError::Invalid(conflict).into());
        }
        Entry::Occupied(_) => {}
        Entry::Vacant(entry) => {
            entry.insert(value.clone());
        }
    }
    Ok(true)
}

impl Node {
    /// Reserves a policy whose pin the trusted caller authenticated separately
    /// from any migration proposal. Append the returned record, then replay it
    /// with [`Node::restore`] once it has reached durable storage.
    pub fn prepare_migration_policy(
        &mut self,
        expected: &MigrationPolicyId,
        policy: &MigrationPolicy,
    ) -> crate::Result<Option<Stored>> {
        if self.mailbox || &policy.id(&self.registry)? != expected {
            return Err(ProtocolError::Invalid("untrusted channel migration policy").into());
        }
        Ok(self
            .migrations
            .reserve_policy(policy)?
            .then(|| Stored::MigrationPolicy {
                policy: policy.clone(),
            }))
    }

    /// Reserves one cutover proposal per source channel and stable voter.
    /// The caller checks history ancestry and successor roster evidence before
    /// reserving. Append the returned record and replay it after durable commit.
    pub fn prepare_migration_vote(
        &mut self,
        proposal: &MigrationProposal,
        secret: &SecretKey,
    ) -> crate::Result<Option<Stored>> {
        let (_, slot, id) = self.migration_vote_context(proposal, secret)?;
        Ok(self
            .migrations
            .reserve_vote(&slot, &id)?
            .then_some(Stored::MigrationVoteLock {
                source: slot.0,
                owner: slot.1,
                proposal: id,
            }))
    }

    /// Signs after the lock for this exact proposal has been restored from
    /// durable storage. The caller holds the voting key and the exclusive
    /// writer lock for its authority store.
    pub fn endorse_migration(
        &self,
        proposal: &MigrationProposal,
        secret: &SecretKey,
    ) -> crate::Result<MigrationVote> {
        let (policy, slot, id) = self.migration_vote_context(proposal, secret)?;
        if self.migrations.saved.locks.get(&slot) != Some(&id) {
            return Err(ProtocolError::Invalid(
                "channel migration vote has no matching durable lock",
            )
            .into());
        }
        Ok(proposal.endorse(&proposal.policy, policy, secret, &self.registry)?)
    }

    /// Checks a certificate against the source's durable policy pin. The
    /// returned ID identifies the signed statement. Activation also requires
    /// authenticating the committed history and roster.
    pub fn verify_migration_certificate(
        &self,
        certificate: &MigrationCertificate,
    ) -> crate::Result<MigrationId> {
        let policy = self.migrations.policy(&certificate.proposal().source)?;
        Ok(certificate.verify(&policy.id(&self.registry)?, policy, &self.registry)?)
    }

    /// Checks the authenticated certificate and its source history against
    /// this replica. Successor roster validation is required before activation.
    pub fn verify_migration_source(
        &self,
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
    ) -> crate::Result<MigrationId> {
        let id = self.verify_migration_certificate(certificate)?;
        self.validate_migration_source(certificate.proposal(), history)?;
        Ok(id)
    }

    /// Checks the source evidence for a candidate proposal before voting.
    /// The caller authenticates the electorate and checks the successor roster
    /// separately. History missing from this replica must be supplied first.
    pub fn validate_migration_source(
        &self,
        proposal: &MigrationProposal,
        history: &MigrationHistory,
    ) -> crate::Result<()> {
        if history.source() != &proposal.source
            || history.commitment(&self.registry)? != proposal.history
        {
            return Err(
                ProtocolError::Invalid("migration history does not match the proposal").into(),
            );
        }
        let replica = self
            .channels
            .get(&proposal.source)
            .ok_or(crate::Error::UnknownChannel)?;
        Ok(replica.verify_migration_cut(history.heads(), &proposal.acl)?)
    }

    fn migration_vote_context(
        &self,
        proposal: &MigrationProposal,
        secret: &SecretKey,
    ) -> crate::Result<(&MigrationPolicy, VoteSlot, MigrationId)> {
        let policy = self.migrations.policy(&proposal.source)?;
        let authority = self.registry.get(secret.suite)?.sig_public(secret)?;
        self.require_current_signer(&authority)?;
        let (owner, id) = proposal.validate_voter(
            &policy.id(&self.registry)?,
            policy,
            &authority,
            &self.registry,
        )?;
        Ok((policy, (proposal.source.clone(), owner.clone()), id))
    }
}
