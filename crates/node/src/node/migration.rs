//! Fixed, locally authenticated policy pins and one-vote reservations.

use std::collections::{BTreeMap, btree_map::Entry};

use airc_crypto::{KemPublicKey, PublicKey, Registry, SecretKey};
use airc_proto::migration::{
    MigrationCertificate, MigrationHistory, MigrationId, MigrationOwner, MigrationPolicy,
    MigrationPolicyId, MigrationProposal, MigrationRoster, MigrationStanding, MigrationVote,
};
use airc_proto::{ChannelId, Error as ProtocolError, HistoryAccess, Role};
use serde::{Deserialize, Serialize};

use super::{Node, Stored};
use crate::OwnerResolution;
use crate::channel::SourceSeat;

type VoteSlot = (ChannelId, MigrationOwner);
pub(super) type BootstrapLocks = BTreeMap<ChannelId, MigrationPolicyId>;

#[derive(Default, Deserialize, Serialize)]
pub(super) struct SavedMigrations {
    policies: BTreeMap<ChannelId, MigrationPolicy>,
    locks: BTreeMap<VoteSlot, MigrationId>,
}

#[derive(Default)]
pub(super) struct Migrations {
    saved: SavedMigrations,
    pending: SavedMigrations,
    bootstraps: BootstrapLocks,
    pending_bootstraps: BootstrapLocks,
}

impl Migrations {
    pub(super) fn from_saved(
        saved: SavedMigrations,
        bootstraps: BootstrapLocks,
        registry: &Registry,
    ) -> crate::Result<Self> {
        for (source, policy) in &saved.policies {
            if source != policy.source() {
                return Err(
                    ProtocolError::Invalid("migration pin belongs to another channel").into(),
                );
            }
            policy.id(registry)?;
        }
        let mut migrations = Self {
            saved,
            ..Self::default()
        };
        for (source, policy) in bootstraps {
            migrations.restore_bootstrap(source, policy, registry)?;
        }
        for (slot, proposal) in &migrations.saved.locks {
            migrations.validate_lock(slot, proposal, registry)?;
        }
        Ok(migrations)
    }

    pub(super) fn snapshot(&self) -> &SavedMigrations {
        &self.saved
    }

    pub(super) fn bootstrap_snapshot(&self) -> &BootstrapLocks {
        &self.bootstraps
    }

    pub(super) fn is_empty(&self) -> bool {
        self.saved.policies.is_empty() && self.bootstraps.is_empty() && !self.has_pending()
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.pending.policies.is_empty()
            || !self.pending.locks.is_empty()
            || !self.pending_bootstraps.is_empty()
    }

    fn policy(&self, source: &ChannelId) -> crate::Result<&MigrationPolicy> {
        self.saved.policies.get(source).ok_or_else(|| {
            ProtocolError::Invalid("channel migration policy is not durably pinned").into()
        })
    }

    fn reserve_policy(
        &mut self,
        policy: &MigrationPolicy,
        id: &MigrationPolicyId,
    ) -> crate::Result<bool> {
        if self
            .bootstraps
            .get(policy.source())
            .or_else(|| self.pending_bootstraps.get(policy.source()))
            .is_some_and(|locked| locked != id)
        {
            return Err(ProtocolError::Invalid(
                "migration policy conflicts with the bootstrap lock",
            )
            .into());
        }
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
        let id = policy.id(registry)?;
        if self.reserve_policy(&policy, &id)? {
            let source = policy.source().clone();
            self.pending.policies.remove(&source);
            self.saved.policies.insert(source, policy);
        }
        Ok(())
    }

    pub(super) fn reserve_bootstrap(
        &mut self,
        source: &ChannelId,
        id: &MigrationPolicyId,
        registry: &Registry,
    ) -> crate::Result<bool> {
        id.validate_source(source, registry)?;
        if let Some(policy) = self
            .saved
            .policies
            .get(source)
            .or_else(|| self.pending.policies.get(source))
            && policy.id(registry)? != *id
        {
            return Err(
                ProtocolError::Invalid("bootstrap conflicts with the migration policy").into(),
            );
        }
        reserve(
            &self.bootstraps,
            &mut self.pending_bootstraps,
            source,
            id,
            "source already locked a different migration bootstrap",
        )
    }

    pub(super) fn restore_bootstrap(
        &mut self,
        source: ChannelId,
        id: MigrationPolicyId,
        registry: &Registry,
    ) -> crate::Result<()> {
        if self.reserve_bootstrap(&source, &id, registry)? {
            self.pending_bootstraps.remove(&source);
            self.bootstraps.insert(source, id);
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

/// What one owner holds in the source at a cut.
#[derive(Default)]
struct HeldSeat {
    /// The creator, observer, or direct-party standing, if the owner has one.
    permanent: Option<MigrationStanding>,
    /// The highest role and history access among its ordinary members.
    member: Option<(Role, HistoryAccess)>,
    /// The KEM key of the member whose identity is the owner key itself.
    legacy_kem: Option<KemPublicKey>,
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
        if self.migrations.saved.policies.get(policy.source()) == Some(policy) {
            return Ok(None);
        }
        self.require_available_migration_voters(policy)?;
        Ok(self
            .migrations
            .reserve_policy(policy, expected)?
            .then(|| Stored::MigrationPolicy {
                policy: policy.clone(),
            }))
    }

    pub(super) fn require_available_migration_voters(
        &self,
        policy: &MigrationPolicy,
    ) -> crate::Result<()> {
        for voter in policy.voters() {
            self.require_current_signer(&voter.authority)?;
        }
        Ok(())
    }

    /// Reserves one cutover proposal per source channel and stable voter.
    /// The caller checks the source history and successor roster, as with
    /// [`Node::validate_migration_source`] and
    /// [`Node::validate_migration_roster`], before reserving. Append the
    /// returned record and replay it after durable commit.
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
    /// this replica. [`Node::verify_migration`] also checks the roster.
    pub fn verify_migration_source(
        &self,
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
    ) -> crate::Result<MigrationId> {
        let id = self.verify_migration_certificate(certificate)?;
        self.validate_migration_source(certificate.proposal(), history)?;
        Ok(id)
    }

    /// Checks a certificate, its source history, and its successor roster
    /// against this replica, as `me` reads the source. A cutover is applied
    /// only after all three hold.
    pub fn verify_migration(
        &mut self,
        me: &PublicKey,
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
        roster: &MigrationRoster,
    ) -> crate::Result<MigrationId> {
        let id = self.verify_migration_source(certificate, history)?;
        self.validate_migration_roster(me, certificate.proposal(), roster)?;
        Ok(id)
    }

    /// Checks the successor roster of a candidate proposal before voting,
    /// as `me` reads the source. The source must have no contract with a
    /// lease or a waiting request, or whose state `me` cannot complete.
    /// Each permanent seat at the cut must keep its standing under the same
    /// owner, and each other seat must belong to an owner with a seat at the
    /// cut, at no higher role or history access. Every seat is bound to its
    /// owner's active keys: those of an enrolled owner's history, or a
    /// legacy owner's own key and the KEM key the source holds for it.
    pub fn validate_migration_roster(
        &mut self,
        me: &PublicKey,
        proposal: &MigrationProposal,
        roster: &MigrationRoster,
    ) -> crate::Result<()> {
        if roster.successor() != &proposal.successor
            || roster.commitment(&self.registry)? != proposal.roster
        {
            return Err(
                ProtocolError::Invalid("migration roster does not match the proposal").into(),
            );
        }
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(&proposal.source)
            .ok_or(crate::Error::UnknownChannel)?;
        let unsettled = replica.contracts(me, &registry).iter().any(|contract| {
            !contract.complete
                || contract
                    .tokens
                    .values()
                    .any(|token| !token.leases.is_empty() || !token.waiting.is_empty())
        });
        if unsettled {
            return Err(ProtocolError::Invalid(
                "migration source has a contract with a lease or a waiting request",
            )
            .into());
        }
        let seats = replica.migration_seats(&proposal.acl);
        let held = self.source_owners(seats)?;
        for (owner, seat) in &held {
            if let Some(standing) = seat.permanent
                && roster.seat(owner).map(|seat| seat.standing) != Some(standing)
            {
                return Err(ProtocolError::Invalid(
                    "migration roster does not keep a permanent seat",
                )
                .into());
            }
        }
        for seat in roster.seats() {
            let source = held.get(&seat.owner).ok_or(ProtocolError::Invalid(
                "migration roster seats an owner without a source seat",
            ))?;
            match seat.standing {
                MigrationStanding::Member { role, history } => {
                    let within = source.member.is_some_and(|(held_role, held_history)| {
                        role <= held_role && history <= held_history
                    });
                    if source.permanent.is_some() || !within {
                        return Err(ProtocolError::Invalid(
                            "migration roster raises an owner's role or history access",
                        )
                        .into());
                    }
                }
                standing if source.permanent != Some(standing) => {
                    return Err(ProtocolError::Invalid(
                        "migration roster gives a permanent seat to another owner",
                    )
                    .into());
                }
                _ => {}
            }
            let active = match &seat.owner {
                MigrationOwner::Enrolled(owner) => match self.owner_contact(owner) {
                    OwnerResolution::Active(history) => {
                        seat.identity == history.keys().signing
                            && seat.kem_key == history.keys().encapsulation
                    }
                    _ => return Err(crate::Error::UnavailableSigner),
                },
                // A legacy owner has no history to name new keys: it keeps
                // the key it signs with and the KEM key the source holds.
                MigrationOwner::Legacy(key) => {
                    seat.identity == *key && source.legacy_kem.as_ref() == Some(&seat.kem_key)
                }
            };
            if !active {
                return Err(ProtocolError::Invalid(
                    "migration roster keys are not the owner's active keys",
                )
                .into());
            }
            self.require_current_signer(&seat.identity)?;
        }
        Ok(())
    }

    /// The owners of the source seats. A seat whose owner key is retired,
    /// disputed, or on a losing path is left out, unless it is permanent.
    fn source_owners(
        &self,
        seats: Vec<SourceSeat>,
    ) -> crate::Result<BTreeMap<MigrationOwner, HeldSeat>> {
        let mut held: BTreeMap<MigrationOwner, HeldSeat> = BTreeMap::new();
        for seat in seats {
            let permanent = !matches!(seat.standing, MigrationStanding::Member { .. });
            let owner = match self.contacts.migration_owner(&seat.owner) {
                Ok((owner, _)) => owner,
                Err(error) if permanent => return Err(error),
                Err(_) => continue,
            };
            let entry = held.entry(owner).or_default();
            match seat.standing {
                MigrationStanding::Member { role, history } => {
                    entry.member = Some(match entry.member {
                        Some((held_role, held_history)) => {
                            (role.max(held_role), history.max(held_history))
                        }
                        None => (role, history),
                    });
                }
                // The creator's standing takes precedence over an observer
                // seat of the same owner.
                standing => {
                    if entry.permanent != Some(MigrationStanding::Creator) {
                        entry.permanent = Some(standing);
                    }
                }
            }
            if seat.identity == seat.owner
                && let Some(kem_key) = seat.kem_key
            {
                entry.legacy_kem = Some(kem_key);
            }
        }
        Ok(held)
    }
    /// Checks the source evidence for a candidate proposal before voting.
    /// The caller authenticates the electorate; [`Node::verify_migration`]
    /// also checks the successor roster. History missing from this replica
    /// must be supplied first.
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
        Ok(replica.verify_migration_cut(history, &proposal.acl)?)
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
