//! Fixed, locally authenticated policy pins and one-vote reservations.

use std::collections::{BTreeMap, btree_map::Entry};

use airc_crypto::{KemPublicKey, PublicKey, Registry, SecretKey, SuiteId};
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationHistory, MigrationId, MigrationOwner,
    MigrationPolicy, MigrationPolicyId, MigrationProposal, MigrationRoster, MigrationSeat,
    MigrationStanding, MigrationVote, MigrationVoter, SuccessorTerms,
};
use airc_proto::{ChannelId, Error as ProtocolError, HistoryAccess, Role};
use serde::{Deserialize, Serialize};

use super::migration_unlock::{Abandonments, SavedAbandonments};
use super::{Node, Stored};
use crate::OwnerResolution;
use crate::channel::{MigrationStage, SourceSeat};

/// One voter of one source: what a vote lock and an abandonment are kept by.
pub(super) type VoteSlot = (ChannelId, MigrationOwner);
pub(super) type BootstrapLocks = BTreeMap<ChannelId, MigrationPolicyId>;
/// The verified bootstrap a pin was made from, by source, each in
/// [`MigrationBootstrap::to_bytes`] form, as the checkpoint keeps them.
pub(super) type BootstrapEvidence = BTreeMap<ChannelId, Vec<u8>>;

/// The durable policy pins and vote locks, as the checkpoint decodes them.
#[derive(Default, Deserialize, Serialize)]
pub(super) struct SavedMigrations {
    policies: BTreeMap<ChannelId, MigrationPolicy>,
    locks: BTreeMap<VoteSlot, MigrationId>,
}

/// The durable policy pins and vote locks, as the checkpoint encodes them:
/// the same layout as [`SavedMigrations`].
#[derive(Serialize)]
pub(super) struct SavedMigrationsRef<'a> {
    policies: &'a BTreeMap<ChannelId, MigrationPolicy>,
    locks: &'a BTreeMap<VoteSlot, MigrationId>,
}

/// Values reserved ahead of their durable commit. A reservation is made
/// before the record is written and committed when the record is replayed
/// from storage. Once a write has been attempted, the reservation stays even
/// if storage reports a failure: a retry of the same value can make it
/// durable, and no conflicting value can take its place.
struct Reservations<K, V> {
    saved: BTreeMap<K, V>,
    pending: BTreeMap<K, V>,
}

impl<K, V> Default for Reservations<K, V> {
    fn default() -> Self {
        Self {
            saved: BTreeMap::new(),
            pending: BTreeMap::new(),
        }
    }
}

impl<K: Clone + Ord, V: Clone + Eq> Reservations<K, V> {
    fn from_saved(saved: BTreeMap<K, V>) -> Self {
        Self {
            saved,
            pending: BTreeMap::new(),
        }
    }

    /// Reserves `value` for `key`. True when a record must be written;
    /// false when the same value is already durable.
    fn reserve(&mut self, key: &K, value: &V, conflict: &'static str) -> crate::Result<bool> {
        if let Some(known) = self.saved.get(key) {
            return if known == value {
                Ok(false)
            } else {
                Err(ProtocolError::Invalid(conflict).into())
            };
        }
        match self.pending.entry(key.clone()) {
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

    /// Commits a value replayed from durable storage.
    fn restore(&mut self, key: K, value: V, conflict: &'static str) -> crate::Result<()> {
        if self.reserve(&key, &value, conflict)? {
            self.pending.remove(&key);
            self.saved.insert(key, value);
        }
        Ok(())
    }

    /// The durable value of `key`.
    fn durable(&self, key: &K) -> Option<&V> {
        self.saved.get(key)
    }

    /// The durable or reserved value of `key`.
    fn any(&self, key: &K) -> Option<&V> {
        self.saved.get(key).or_else(|| self.pending.get(key))
    }

    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Migrations {
    policies: Reservations<ChannelId, MigrationPolicy>,
    locks: Reservations<VoteSlot, MigrationId>,
    bootstraps: Reservations<ChannelId, MigrationPolicyId>,
    /// The bootstrap each durable pin was verified from, where it was.
    /// Kept with the pin and attached to the evidence of a cutover, so a
    /// replica without the pin can authenticate the electorate.
    evidence: BTreeMap<ChannelId, (MigrationBootstrap, Vec<u8>)>,
    /// Proposals this store abandoned and the unlocks this node holds.
    pub(super) abandonments: Abandonments,
}

const POLICY_CONFLICT: &str = "conflicting channel migration policy";
const VOTE_CONFLICT: &str = "owner already locked a different channel migration";
const BOOTSTRAP_CONFLICT: &str = "source already locked a different migration bootstrap";

impl Migrations {
    pub(super) fn from_saved(
        saved: SavedMigrations,
        bootstraps: BootstrapLocks,
        evidence: BootstrapEvidence,
        abandonments: SavedAbandonments,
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
            policies: Reservations::from_saved(saved.policies),
            locks: Reservations::from_saved(saved.locks),
            bootstraps: Reservations::default(),
            evidence: BTreeMap::new(),
            abandonments: Abandonments::default(),
        };
        for (source, policy) in bootstraps {
            migrations.restore_bootstrap(source, policy, registry)?;
        }
        for (source, bytes) in evidence {
            let bootstrap = MigrationBootstrap::from_bytes(&bytes)?;
            if bootstrap.policy().source() != &source
                || migrations.policies.durable(&source) != Some(bootstrap.policy())
            {
                return Err(ProtocolError::Invalid(
                    "migration bootstrap evidence does not match the pin",
                )
                .into());
            }
            migrations.evidence.insert(source, (bootstrap, bytes));
        }
        for (slot, proposal) in &migrations.locks.saved {
            migrations.validate_lock(slot, proposal, registry)?;
        }
        migrations.abandonments = Abandonments::from_saved(
            abandonments,
            |source| migrations.policies.durable(source),
            registry,
        )?;
        Ok(migrations)
    }

    pub(super) fn snapshot(&self) -> SavedMigrationsRef<'_> {
        SavedMigrationsRef {
            policies: &self.policies.saved,
            locks: &self.locks.saved,
        }
    }

    pub(super) fn bootstrap_snapshot(&self) -> &BootstrapLocks {
        &self.bootstraps.saved
    }

    pub(super) fn evidence_snapshot(&self) -> BTreeMap<&ChannelId, &Vec<u8>> {
        self.evidence
            .iter()
            .map(|(source, (_, bytes))| (source, bytes))
            .collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.policies.saved.is_empty()
            && self.bootstraps.saved.is_empty()
            && self.evidence.is_empty()
            && self.abandonments.is_empty()
            && !self.has_pending()
    }

    /// The verified bootstrap the source's durable pin was made from.
    pub(super) fn evidence(&self, source: &ChannelId) -> Option<&MigrationBootstrap> {
        self.evidence.get(source).map(|(bootstrap, _)| bootstrap)
    }

    /// Commits a pin and the bootstrap it was verified from, replayed from
    /// durable storage. The first bootstrap kept for a source stays.
    pub(super) fn restore_bootstrap_pin(
        &mut self,
        bytes: Vec<u8>,
        registry: &Registry,
    ) -> crate::Result<()> {
        let bootstrap = MigrationBootstrap::from_bytes(&bytes)?;
        self.restore_policy(bootstrap.policy().clone(), registry)?;
        self.evidence
            .entry(bootstrap.policy().source().clone())
            .or_insert((bootstrap, bytes));
        Ok(())
    }

    pub(super) fn has_pending(&self) -> bool {
        self.policies.has_pending() || self.locks.has_pending() || self.bootstraps.has_pending()
    }

    pub(super) fn policy(&self, source: &ChannelId) -> crate::Result<&MigrationPolicy> {
        self.policies.durable(source).ok_or_else(|| {
            ProtocolError::Invalid("channel migration policy is not durably pinned").into()
        })
    }

    /// Refuses a policy for a source whose bootstrap lock names another.
    fn check_bootstrap_lock(
        &self,
        policy: &MigrationPolicy,
        id: &MigrationPolicyId,
    ) -> crate::Result<()> {
        if self
            .bootstraps
            .any(policy.source())
            .is_some_and(|locked| locked != id)
        {
            return Err(ProtocolError::Invalid(
                "migration policy conflicts with the bootstrap lock",
            )
            .into());
        }
        Ok(())
    }

    fn reserve_policy(
        &mut self,
        policy: &MigrationPolicy,
        id: &MigrationPolicyId,
    ) -> crate::Result<bool> {
        self.check_bootstrap_lock(policy, id)?;
        self.policies
            .reserve(policy.source(), policy, POLICY_CONFLICT)
    }

    pub(super) fn restore_policy(
        &mut self,
        policy: MigrationPolicy,
        registry: &Registry,
    ) -> crate::Result<()> {
        self.check_bootstrap_lock(&policy, &policy.id(registry)?)?;
        self.policies
            .restore(policy.source().clone(), policy, POLICY_CONFLICT)
    }

    /// Refuses a bootstrap lock for a source whose policy has another ID.
    fn check_policy_lock(
        &self,
        source: &ChannelId,
        id: &MigrationPolicyId,
        registry: &Registry,
    ) -> crate::Result<()> {
        id.validate_source(source, registry)?;
        if let Some(policy) = self.policies.any(source)
            && policy.id(registry)? != *id
        {
            return Err(
                ProtocolError::Invalid("bootstrap conflicts with the migration policy").into(),
            );
        }
        Ok(())
    }

    pub(super) fn reserve_bootstrap(
        &mut self,
        source: &ChannelId,
        id: &MigrationPolicyId,
        registry: &Registry,
    ) -> crate::Result<bool> {
        self.check_policy_lock(source, id, registry)?;
        self.bootstraps.reserve(source, id, BOOTSTRAP_CONFLICT)
    }

    pub(super) fn restore_bootstrap(
        &mut self,
        source: ChannelId,
        id: MigrationPolicyId,
        registry: &Registry,
    ) -> crate::Result<()> {
        self.check_policy_lock(&source, &id, registry)?;
        self.bootstraps.restore(source, id, BOOTSTRAP_CONFLICT)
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

    /// The proposal the voter of `slot` is durably locked to.
    pub(super) fn durable_lock(&self, slot: &VoteSlot) -> Option<&MigrationId> {
        self.locks.durable(slot)
    }

    /// Refuses a vote for an abandoned proposal.
    fn check_not_abandoned(&self, slot: &VoteSlot, proposal: &MigrationId) -> crate::Result<()> {
        if self.abandonments.barred(slot, proposal) {
            return Err(ProtocolError::Invalid("the migration proposal was abandoned").into());
        }
        Ok(())
    }

    /// Whether the durable lock of `slot` names a proposal other than
    /// `proposal` that an unlock released, so that `proposal` may take its
    /// place.
    fn released_lock(&self, slot: &VoteSlot, proposal: &MigrationId) -> bool {
        self.locks
            .durable(slot)
            .is_some_and(|locked| locked != proposal && self.abandonments.released(&slot.0, locked))
    }

    fn reserve_vote(&mut self, slot: &VoteSlot, proposal: &MigrationId) -> crate::Result<bool> {
        self.check_not_abandoned(slot, proposal)?;
        if self.released_lock(slot, proposal) {
            return match self.locks.pending.entry(slot.clone()) {
                Entry::Occupied(known) if known.get() != proposal => {
                    Err(ProtocolError::Invalid(VOTE_CONFLICT).into())
                }
                Entry::Occupied(_) => Ok(true),
                Entry::Vacant(entry) => {
                    entry.insert(proposal.clone());
                    Ok(true)
                }
            };
        }
        self.locks.reserve(slot, proposal, VOTE_CONFLICT)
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
        self.check_not_abandoned(&slot, &proposal)?;
        if self.released_lock(&slot, &proposal) {
            self.locks.pending.remove(&slot);
            self.locks.saved.insert(slot, proposal);
            return Ok(());
        }
        self.locks.restore(slot, proposal, VOTE_CONFLICT)
    }
}

/// What the roster check of a proposal requires of the source's contracts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ContractPrecondition {
    /// No contract the checking identity reads is unsettled: no arbiter
    /// contract has a lease, a waiting request, or a state the identity
    /// cannot complete, and no quorum contract has a lease, a request
    /// waiting for one, a candidate not yet certified, or conflicting
    /// certificates.
    #[default]
    Settled,
    /// The voter accepts that the contracts stay in the source and end at
    /// the boundary: no grant, extension, or decision outside it is valid,
    /// leases run to their deadlines, and waiting requests and candidates
    /// lapse. Contracts are not transferred to the successor.
    LeftInSource,
}

/// The successor a proposal names, beyond what the source fixes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SuccessorDraft {
    /// The successor's suite.
    pub suite: SuiteId,
    /// Display name of a group successor.
    pub name: String,
    /// Terms of a group successor's genesis.
    pub terms: super::ChannelTerms,
}

/// A proposal with the evidence its commitments name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MigrationDraft {
    /// The proposal voters sign.
    pub proposal: MigrationProposal,
    /// The source history the proposal commits to.
    pub history: MigrationHistory,
    /// The successor roster the proposal commits to.
    pub roster: MigrationRoster,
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
        self.reserve_pin(expected, policy, None, MigrationStage::Voting)
    }

    /// Reserves a pin of `policy`, and keeps `bootstrap`, the evidence it
    /// was verified from, when the source holds none. Returns the record to
    /// journal, or nothing when both are already durable.
    pub(super) fn reserve_pin(
        &mut self,
        expected: &MigrationPolicyId,
        policy: &MigrationPolicy,
        bootstrap: Option<&MigrationBootstrap>,
        stage: MigrationStage,
    ) -> crate::Result<Option<Stored>> {
        self.require_migration_authority()?;
        if matches!(stage, MigrationStage::Voting) {
            self.require_lifecycle_writable(policy.source())?;
        }
        if &policy.id(&self.registry)? != expected {
            return Err(ProtocolError::Invalid("untrusted channel migration policy").into());
        }
        let pinned = self.migrations.policies.durable(policy.source()) == Some(policy);
        let evidence = bootstrap.filter(|_| self.migrations.evidence(policy.source()).is_none());
        if pinned && evidence.is_none() {
            return Ok(None);
        }
        if !pinned {
            self.require_available_migration_voters(policy, stage)?;
            self.migrations.reserve_policy(policy, expected)?;
        }
        Ok(Some(match evidence {
            Some(bootstrap) => Stored::MigrationBootstrapPin {
                bootstrap: bootstrap.to_bytes()?,
            },
            None => Stored::MigrationPolicy {
                policy: policy.clone(),
            },
        }))
    }

    /// The source's durably pinned migration policy.
    pub fn migration_policy(&self, source: &ChannelId) -> Option<&MigrationPolicy> {
        self.migrations.policies.durable(source)
    }

    /// A first migration policy for `source`: one voter per owner of its
    /// original anchors, voting with the owner's current signing key unless
    /// `authorities` names another. Without `threshold`, a direct channel
    /// needs both votes and a group the smallest `q` with `2q > n + f`.
    pub fn draft_migration_policy(
        &self,
        source: &ChannelId,
        authorities: &BTreeMap<MigrationOwner, PublicKey>,
        threshold: Option<u16>,
        max_faults: u16,
    ) -> crate::Result<MigrationPolicy> {
        self.require_migration_authority()?;
        self.require_lifecycle_writable(source)?;
        let replica = self
            .channels
            .get(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let mut electorate = BTreeMap::new();
        for anchor in replica.migration_anchors(&self.registry)? {
            let (owner, signer) = self.contacts.migration_owner(anchor)?;
            electorate.entry(owner).or_insert_with(|| signer.clone());
        }
        for (owner, authority) in authorities {
            let Some(voter) = electorate.get_mut(owner) else {
                return Err(ProtocolError::Invalid(
                    "a designated voter is no owner of an original anchor",
                )
                .into());
            };
            *voter = authority.clone();
        }
        let n = u16::try_from(electorate.len())
            .map_err(|_| ProtocolError::Invalid("too many migration owners for one policy"))?;
        let threshold = threshold.unwrap_or(if source.is_direct() {
            2
        } else {
            u16::midpoint(n, max_faults) + 1
        });
        let voters = electorate
            .into_iter()
            .map(|(owner, authority)| MigrationVoter { owner, authority })
            .collect();
        let policy = MigrationPolicy::new(
            source.clone(),
            threshold,
            max_faults,
            voters,
            &self.registry,
        )?;
        self.require_available_migration_voters(&policy, MigrationStage::Voting)?;
        Ok(policy)
    }

    /// Proposes a successor of `source` at what this replica holds now, as
    /// `me` reads it: the cut of [`Node::validate_migration_source`], and
    /// the roster that seats each owner of a seat at the cut's ACL frontier
    /// as the roster rules allow, with its active keys in the successor
    /// suite. An owner whose keys are unavailable or in another suite, or a
    /// legacy owner without a KEM key at the cut, is left out; a permanent
    /// seat that cannot be filled stops the proposal. The source must have a
    /// durably pinned policy, and the draft passes the checks a voter's
    /// replica applies.
    pub fn propose_migration(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        draft: &SuccessorDraft,
    ) -> crate::Result<MigrationDraft> {
        self.propose_migration_under(me, source, draft, ContractPrecondition::Settled)
    }

    /// As [`Node::propose_migration`], with the roster check's contract
    /// rule `contracts`.
    pub fn propose_migration_under(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        draft: &SuccessorDraft,
        contracts: ContractPrecondition,
    ) -> crate::Result<MigrationDraft> {
        self.require_migration_authority()?;
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        self.require_lifecycle_writable(source)?;
        if self.cutovers.succession(source).is_some() {
            return Err(self.closed_channel(source));
        }
        let policy = self.migrations.policy(source)?.id(&self.registry)?;
        let replica = self
            .channels
            .get_mut(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let (heads, acl) = replica.current_cut()?;
        let history = MigrationHistory::new(source.clone(), heads, &self.registry)?;
        let seats = replica.migration_seats(&acl);
        let held = self.source_owners(seats)?;
        let mut seats = Vec::new();
        for (owner, seat) in held {
            let permanent = seat.permanent.is_some();
            let Some(standing) = seat.permanent.or(seat
                .member
                .map(|(role, history)| MigrationStanding::Member { role, history }))
            else {
                continue;
            };
            let keys = match &owner {
                MigrationOwner::Enrolled(id) => match self.owner_contact(id) {
                    OwnerResolution::Active(history) => Some((
                        history.keys().signing.clone(),
                        history.keys().encapsulation.clone(),
                    )),
                    _ => None,
                },
                MigrationOwner::Legacy(key) => seat.legacy_kem.map(|kem| (key.clone(), kem)),
            }
            .filter(|(identity, kem)| {
                identity.suite == draft.suite
                    && kem.suite == draft.suite
                    && self.contacts.accepts_signing_key(identity)
            });
            match keys {
                Some((identity, kem_key)) => seats.push(MigrationSeat {
                    owner,
                    identity,
                    kem_key,
                    standing,
                }),
                None if permanent => {
                    return Err(ProtocolError::Invalid(
                        "a permanent seat's owner has no active keys in the successor suite",
                    )
                    .into());
                }
                None => {}
            }
        }
        let roster = if source.is_direct() {
            MigrationRoster::direct(seats, &self.registry)?
        } else {
            let mut nonce = [0; 16];
            self.entropy.fill(&mut nonce)?;
            let terms = SuccessorTerms {
                name: draft.name.clone(),
                nonce,
                max_hops: draft.terms.max_hops,
                sub_lifetime_ms: draft.terms.sub_lifetime_ms,
                max_subs: draft.terms.max_subs,
            };
            MigrationRoster::group(terms, seats, &self.registry)?
        };
        let previous = self
            .cutovers
            .predecessor(source)
            .and_then(|predecessor| self.cutovers.succession(predecessor))
            .map(|succession| succession.migration);
        let proposal = MigrationProposal {
            source: source.clone(),
            policy,
            previous,
            acl,
            history: history.commitment(&self.registry)?,
            successor: roster.successor().clone(),
            successor_version: airc_proto::MAX_ENVELOPE_VERSION,
            roster: roster.commitment(&self.registry)?,
        };
        self.validate_migration_source(&proposal, &history)?;
        self.validate_migration_roster_under(me, &proposal, &roster, contracts)?;
        Ok(MigrationDraft {
            proposal,
            history,
            roster,
        })
    }

    /// Refuses migration pins, approvals, and votes on a mailbox, which
    /// holds no channel and speaks for no owner.
    pub(super) fn require_migration_authority(&self) -> crate::Result<()> {
        if self.mailbox {
            return Err(
                ProtocolError::Invalid("a mailbox holds no channel migration authority").into(),
            );
        }
        Ok(())
    }

    /// Refuses a policy whose voting keys are not current signers. When
    /// applying a certified cutover, an enrolled voter's authority may be
    /// any key its owner's verified history held.
    pub(super) fn require_available_migration_voters(
        &self,
        policy: &MigrationPolicy,
        stage: MigrationStage,
    ) -> crate::Result<()> {
        for voter in policy.voters() {
            if stage == MigrationStage::Voting
                || !self.owner_held_key(&voter.owner, &voter.authority)
            {
                self.require_current_signer(&voter.authority)?;
            }
        }
        Ok(())
    }

    /// Whether `key` is a signing key on the trusted active history of the
    /// enrolled `owner`.
    pub(super) fn owner_held_key(&self, owner: &MigrationOwner, key: &PublicKey) -> bool {
        let MigrationOwner::Enrolled(owner) = owner else {
            return false;
        };
        matches!(
            self.owner_contact(owner),
            OwnerResolution::Active(history) if history.signing_keys().any(|held| held == key)
        )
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
        // A restored lock store may lack a lock this authority wrote later.
        // A lock that replaces one an unlock released is new as well.
        if self.migrations.locks.durable(&slot) != Some(&id) {
            self.check_vote_hold()?;
        }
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
        self.migrations.check_not_abandoned(&slot, &id)?;
        if self.migrations.locks.durable(&slot) != Some(&id) {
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
        self.verify_certificate_under(certificate, policy)
    }

    /// Checks a certificate against `policy`, the source's electorate.
    pub(super) fn verify_certificate_under(
        &self,
        certificate: &MigrationCertificate,
        policy: &MigrationPolicy,
    ) -> crate::Result<MigrationId> {
        let id = certificate.verify(&policy.id(&self.registry)?, policy, &self.registry)?;
        // Every vote of such a certificate is covered by an abandonment
        // its voter signed.
        if self
            .migrations
            .abandonments
            .released(&certificate.proposal().source, &id)
        {
            return Err(ProtocolError::Invalid(
                "the certificate names an abandoned migration proposal",
            )
            .into());
        }
        Ok(id)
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
    /// against this replica, as `me` reads the source, with the contract
    /// precondition of voting. [`Node::apply_migration`] applies a cutover
    /// with the same certificate, history, and roster checks and no
    /// contract check.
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
        self.validate_migration_roster_under(me, proposal, roster, ContractPrecondition::Settled)
    }

    /// As [`Node::validate_migration_roster`], with the contract rule
    /// `contracts`: [`ContractPrecondition::LeftInSource`] skips the
    /// contract check, for a voter that accepts the source's contracts
    /// ending at the boundary.
    pub fn validate_migration_roster_under(
        &mut self,
        me: &PublicKey,
        proposal: &MigrationProposal,
        roster: &MigrationRoster,
        contracts: ContractPrecondition,
    ) -> crate::Result<()> {
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(&proposal.source)
            .ok_or(crate::Error::UnknownChannel)?;
        if contracts == ContractPrecondition::Settled
            && replica.has_unsettled_contracts(me, &registry)
        {
            return Err(ProtocolError::Invalid(
                "migration source has a contract with a lease or a waiting request",
            )
            .into());
        }
        self.check_roster(proposal, roster, MigrationStage::Voting)
    }

    /// The roster checks of [`Node::validate_migration_roster`] other than
    /// the contract precondition, which holds when votes are cast: entries
    /// written after the cut cannot undo a certified cutover. When
    /// applying, a seat's keys may be any pair its owner's verified history
    /// held: an owner that rotated after the votes keeps the seat they
    /// certified, as on the replicas that applied before the rotation.
    pub(super) fn check_roster(
        &mut self,
        proposal: &MigrationProposal,
        roster: &MigrationRoster,
        stage: MigrationStage,
    ) -> crate::Result<()> {
        if roster.successor() != &proposal.successor
            || roster.commitment(&self.registry)? != proposal.roster
        {
            return Err(
                ProtocolError::Invalid("migration roster does not match the proposal").into(),
            );
        }
        let replica = self
            .channels
            .get_mut(&proposal.source)
            .ok_or(crate::Error::UnknownChannel)?;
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
                    OwnerResolution::Active(history) => match stage {
                        MigrationStage::Voting => {
                            seat.identity == history.keys().signing
                                && seat.kem_key == history.keys().encapsulation
                        }
                        MigrationStage::Applying => history.key_pairs().iter().any(|pair| {
                            seat.identity == pair.signing && seat.kem_key == pair.encapsulation
                        }),
                    },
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
            if stage == MigrationStage::Voting {
                self.require_current_signer(&seat.identity)?;
            }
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
        self.check_migration_source(proposal, history, MigrationStage::Voting)
    }

    /// The checks of [`Node::validate_migration_source`] for `stage`. A
    /// proposal for the successor of a cutover this replica applied must
    /// name that cutover as its previous one.
    pub(super) fn check_migration_source(
        &self,
        proposal: &MigrationProposal,
        history: &MigrationHistory,
        stage: MigrationStage,
    ) -> crate::Result<()> {
        self.require_not_deleted(&proposal.source)?;
        let previous = self
            .cutovers
            .predecessor(&proposal.source)
            .and_then(|predecessor| self.cutovers.succession(predecessor))
            .map(|succession| succession.migration);
        if previous.is_some() && proposal.previous != previous {
            return Err(ProtocolError::Invalid(
                "migration proposal does not name the cutover that started its source",
            )
            .into());
        }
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
        Ok(replica.verify_migration_cut(history, &proposal.acl, stage)?)
    }

    fn migration_vote_context(
        &self,
        proposal: &MigrationProposal,
        secret: &SecretKey,
    ) -> crate::Result<(&MigrationPolicy, VoteSlot, MigrationId)> {
        self.require_lifecycle_writable(&proposal.source)?;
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
