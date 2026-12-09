//! Detached channel cutover statements and signatures from a pinned electorate.

use std::collections::BTreeSet;

use airc_crypto::{Digest, PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::encoding::{Detached, check_max, domain_hash, take, take_seq};
use crate::owner::{OwnerId, OwnerRecordId};
use crate::{
    ChannelId, Envelope, Error, FORWARD_VERSION, MsgId, Result, encode, limits, signing_input,
};

mod abandonment;
mod activation;
mod archive;
mod bootstrap;
mod exchange;
mod history;
mod roster;

pub use abandonment::{AbandonmentSignature, MigrationAbandonment, MigrationUnlock};
pub use activation::SuccessorActivation;
pub use archive::{HistoryArchive, HistoryArchivePart, HistoryManifest, history_archive_version};
pub use bootstrap::{MigrationApproval, MigrationBootstrap};
pub use exchange::MigrationExchange;

pub use history::{MigrationHead, MigrationHistory};
pub use roster::{MigrationRoster, MigrationSeat, MigrationStanding, SuccessorTerms};

const VERSION: u8 = 1;
const CERTIFICATE: Detached = Detached {
    what: "migration certificate",
    version: VERSION,
    max: limits::MAX_MIGRATION_CERTIFICATE_BYTES,
    unsupported: "unsupported migration certificate version",
};
const POLICY_FILE: Detached = Detached {
    what: "migration policy",
    version: VERSION,
    max: limits::MAX_MIGRATION_POLICY_BYTES,
    unsupported: "unsupported migration policy version",
};
const PROPOSAL_FILE: Detached = Detached {
    what: "migration proposal",
    version: VERSION,
    max: limits::MAX_MIGRATION_PROPOSAL_BYTES,
    unsupported: "unsupported migration proposal version",
};
const VOTE_FILE: Detached = Detached {
    what: "migration vote",
    version: VERSION,
    max: limits::MAX_MIGRATION_VOTE_BYTES,
    unsupported: "unsupported migration vote version",
};
const POLICY_DOMAIN: &str = "airc/channel-migration-policy/v1";
const VOTE_DOMAIN: &str = "airc/channel-migration-vote/v1";

/// An owner represented by a pinned enrollment or an authenticated legacy key.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum MigrationOwner {
    /// A legacy owner identified by its original signing key.
    Legacy(PublicKey),
    /// A stable owner identified by its independently verified enrollment.
    Enrolled(OwnerId),
}

impl MigrationOwner {
    /// Checks the legacy key or the enrollment digest against its suite.
    pub(crate) fn validate(&self, registry: &Registry) -> Result<()> {
        match self {
            Self::Legacy(key) => Ok(registry.get(key.suite)?.validate_signing_key(key)?),
            Self::Enrolled(OwnerId(OwnerRecordId(digest))) => validate_digest(digest, registry),
        }
    }
}

/// One owner's authority pinned specifically for certifying channel cutover.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationVoter {
    /// The owner represented by this authority.
    pub owner: MigrationOwner,
    /// The fixed verification key used for migration votes.
    pub authority: PublicKey,
}

/// Commitment to a cutover electorate and fault assumption for a source channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationPolicyId(pub Digest);

impl MigrationPolicyId {
    /// Checks that a policy ID has the source suite and digest size.
    pub fn validate_source(&self, source: &ChannelId, registry: &Registry) -> Result<()> {
        validate_source_digest(
            &self.0,
            source,
            "migration policy ID uses the wrong suite",
            registry,
        )
    }
}

/// A fixed electorate. Authenticate its owner bindings and pin its ID before
/// using it to authorize any cutover.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationPolicy {
    source: ChannelId,
    threshold: u16,
    max_faults: u16,
    voters: Vec<MigrationVoter>,
}

impl MigrationPolicy {
    /// Constructs a candidate policy. Direct cutovers require both owners.
    /// Group thresholds must intersect in more than the declared fault bound.
    pub fn new(
        source: ChannelId,
        threshold: u16,
        max_faults: u16,
        mut voters: Vec<MigrationVoter>,
        registry: &Registry,
    ) -> Result<Self> {
        voters.sort_unstable_by(|a, b| a.owner.cmp(&b.owner));
        let policy = Self {
            source,
            threshold,
            max_faults,
            voters,
        };
        policy.validate(registry)?;
        Ok(policy)
    }

    /// Source channel whose electorate is fixed by this policy.
    pub fn source(&self) -> &ChannelId {
        &self.source
    }

    /// The fixed electorate in canonical owner order.
    pub fn voters(&self) -> &[MigrationVoter] {
        &self.voters
    }

    /// Votes a certificate needs.
    pub fn threshold(&self) -> u16 {
        self.threshold
    }

    /// The bound on dishonest or compromised voting authorities.
    pub fn max_faults(&self) -> u16 {
        self.max_faults
    }

    /// Encodes the policy in its versioned file format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check_shape()?;
        POLICY_FILE.encode(self)
    }

    /// Decodes a bounded, canonical policy file and checks its quorum and
    /// keys. The policy still needs authentication before it is pinned.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = POLICY_FILE.payload(bytes)?;
        let (policy, rest) = take_policy(payload, |_, voters| {
            check_max("migration voters", limits::MAX_MIGRATION_VOTERS, voters)
        })?;
        POLICY_FILE.finish(&policy, rest, bytes)?;
        policy.validate(registry)?;
        Ok(policy)
    }

    /// Whether the policy includes the given stable owner.
    pub fn has_owner(&self, owner: &MigrationOwner) -> bool {
        self.voters
            .binary_search_by(|voter| voter.owner.cmp(owner))
            .is_ok()
    }

    /// Returns the ID to authenticate independently of the proposed cutover.
    pub fn id(&self, registry: &Registry) -> Result<MigrationPolicyId> {
        self.validate(registry)?;
        Ok(MigrationPolicyId(domain_hash(
            registry,
            self.source.suite(),
            POLICY_DOMAIN,
            &encode(self)?,
        )?))
    }

    fn check_shape(&self) -> Result<()> {
        let n = self.voters.len();
        let q = usize::from(self.threshold);
        let f = usize::from(self.max_faults);
        if n > limits::MAX_MIGRATION_VOTERS
            || q > n
            || 2 * q <= n + f
            || (self.source.is_direct() && (n != 2 || q != 2))
        {
            return Err(Error::Invalid("invalid channel migration quorum"));
        }
        if !self
            .voters
            .windows(2)
            .all(|pair| pair[0].owner < pair[1].owner)
        {
            return Err(Error::Invalid("duplicate or unsorted migration owners"));
        }
        let mut authorities = BTreeSet::new();
        if self
            .voters
            .iter()
            .any(|voter| !authorities.insert(&voter.authority))
        {
            return Err(Error::Invalid("duplicate migration authority"));
        }
        Ok(())
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        validate_digest(self.source.digest(), registry)?;
        self.check_shape()?;
        for voter in &self.voters {
            voter.owner.validate(registry)?;
            registry
                .get(voter.authority.suite)?
                .validate_signing_key(&voter.authority)?;
        }
        Ok(())
    }
}

/// Commitment to the cutover statement, independent of its proof subset.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct MigrationId(pub Digest);

impl MigrationId {
    /// Checks that the identifier has the source channel's digest suite and size.
    pub fn validate_source(&self, source: &ChannelId, registry: &Registry) -> Result<()> {
        validate_source_digest(
            &self.0,
            source,
            "migration ID uses the wrong suite",
            registry,
        )
    }
}

/// The signed description of one channel cutover.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationProposal {
    /// Channel to close to new entries.
    pub source: ChannelId,
    /// Previously authenticated, fixed electorate for the source.
    pub policy: MigrationPolicyId,
    /// Certificate that created the source, if it is itself a successor.
    pub previous: Option<MigrationId>,
    /// Strictly ascending source ACL heads. Empty for direct channels.
    pub acl: Vec<MsgId>,
    /// Source-suite commitment to the accepted author-log heads.
    pub history: Digest,
    /// Group genesis ID or direct ID of the replacement channel.
    pub successor: ChannelId,
    /// Envelope version used by the replacement's bootstrap.
    pub successor_version: u8,
    /// Successor-suite commitment to its roles, keys, and history policy.
    pub roster: Digest,
}

impl MigrationProposal {
    /// Returns the cutover's ID for use in a durable one-vote lock.
    pub fn id(&self, registry: &Registry) -> Result<MigrationId> {
        self.id_of(&self.signing_input(registry)?, registry)
    }

    /// The ID of a signing input of this proposal: its source-suite hash.
    fn id_of(&self, input: &[u8], registry: &Registry) -> Result<MigrationId> {
        Ok(MigrationId(
            registry.get(self.source.suite())?.hash(&[input]),
        ))
    }

    /// Encodes the proposal in its versioned file format.
    pub fn to_bytes(&self, registry: &Registry) -> Result<Vec<u8>> {
        self.signing_input(registry)?;
        PROPOSAL_FILE.encode(self)
    }

    /// Decodes a bounded, canonical proposal file and checks its shape and
    /// commitments' suites.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let proposal: Self = PROPOSAL_FILE.decode(bytes)?;
        proposal.signing_input(registry)?;
        Ok(proposal)
    }

    /// Resolves the stable owner and statement ID for a local vote. Callers
    /// can use them to record a durable lock before producing the signature.
    pub fn validate_voter<'a>(
        &self,
        pin: &MigrationPolicyId,
        policy: &'a MigrationPolicy,
        authority: &PublicKey,
        registry: &Registry,
    ) -> Result<(&'a MigrationOwner, MigrationId)> {
        let (position, input) = self.vote_input(pin, policy, authority, registry)?;
        let id = self.id_of(&input, registry)?;
        Ok((&policy.voters[position].owner, id))
    }

    /// Signs using a pinned voting key. Callers must durably lock the source
    /// and owner to this proposal's ID before releasing a vote.
    pub fn endorse(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<MigrationVote> {
        let suite = registry.get(secret.suite)?;
        let signer = suite.sig_public(secret)?;
        let (position, input) = self.vote_input(pin, policy, &signer, registry)?;
        Ok(MigrationVote {
            position: u16::try_from(position).expect("bounded voter count"),
            signature: suite.sign(secret, &input)?,
        })
    }

    fn vote_input(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        authority: &PublicKey,
        registry: &Registry,
    ) -> Result<(usize, Vec<u8>)> {
        self.check_policy(pin, policy, registry)?;
        if !Envelope::supports_version(self.successor_version) {
            return Err(Error::Invalid("unsupported successor envelope version"));
        }
        registry.get(self.successor.suite())?;
        let position = policy
            .voters
            .iter()
            .position(|voter| &voter.authority == authority)
            .ok_or(Error::SignerMismatch)?;
        Ok((position, self.signing_input(registry)?))
    }

    fn check_policy(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<()> {
        if &self.policy != pin {
            return Err(Error::Invalid("untrusted channel migration policy"));
        }
        if self.source != policy.source || self.policy != policy.id(registry)? {
            return Err(Error::Invalid("channel migration policy mismatch"));
        }
        Ok(())
    }

    fn signing_input(&self, registry: &Registry) -> Result<Vec<u8>> {
        if self.source == self.successor
            || self.source.is_direct() != self.successor.is_direct()
            || matches!(self.successor_version, 0 | FORWARD_VERSION)
        {
            return Err(Error::Invalid("invalid successor channel"));
        }
        if self.acl.is_empty() != self.source.is_direct()
            || !self.acl.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(Error::Invalid("invalid cutover ACL frontier"));
        }
        check_max(
            "cutover ACL heads",
            limits::MAX_MIGRATION_ACL_HEADS,
            self.acl.len(),
        )?;
        let source_suite = self.source.suite();
        let successor_suite = self.successor.suite();
        if self.policy.0.suite != source_suite
            || self.history.suite != source_suite
            || self.roster.suite != successor_suite
            || self.acl.iter().any(|id| id.0.suite != source_suite)
        {
            return Err(Error::Invalid("cutover commitment uses the wrong suite"));
        }
        for digest in [self.source.digest(), &self.policy.0, &self.history]
            .into_iter()
            .chain(self.acl.iter().map(|id| &id.0))
        {
            validate_digest(digest, registry)?;
        }
        // A peer can authenticate the cutoff even if a linked channel
        // uses a suite it cannot open.
        for digest in [self.successor.digest(), &self.roster]
            .into_iter()
            .chain(self.previous.iter().map(|id| &id.0))
        {
            validate_linked_commitment(digest, registry)?;
        }
        Ok(signing_input(VOTE_DOMAIN, &encode(self)?))
    }
}

/// One signature over a cutover statement, indexed by its policy's voter order.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationVote {
    position: u16,
    signature: Signature,
}

impl MigrationVote {
    /// The voter's index in the policy's owner-sorted electorate.
    pub fn position(&self) -> u16 {
        self.position
    }

    /// Encodes the vote in its versioned file format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        VOTE_FILE.encode(self)
    }

    /// Decodes a bounded, canonical vote. A certificate verifies it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        VOTE_FILE.decode(bytes)
    }
}

/// Bounded detached certificate. Verification requires an independently
/// authenticated policy pin and a matching policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationCertificate {
    proposal: MigrationProposal,
    votes: Vec<MigrationVote>,
}

impl MigrationCertificate {
    /// Collects votes in canonical order. Call verify before accepting them.
    pub fn new(proposal: MigrationProposal, mut votes: Vec<MigrationVote>) -> Result<Self> {
        votes.sort_unstable_by_key(|vote| vote.position);
        let certificate = Self { proposal, votes };
        certificate.check_votes()?;
        certificate.check_size()?;
        Ok(certificate)
    }

    /// Returns the signed proposal. Its ACL, history, and roster still require
    /// verification against actual channel state before applying a cutoff.
    pub fn proposal(&self) -> &MigrationProposal {
        &self.proposal
    }

    /// Encodes the certificate in its versioned detached format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check_votes()?;
        CERTIFICATE.encode(self)
    }

    /// Decodes a bounded, canonical certificate without verifying its signatures.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let certificate: Self = CERTIFICATE.decode(bytes)?;
        certificate.check_votes()?;
        Ok(certificate)
    }

    /// Checks every vote against the independently pinned policy. The returned
    /// ID is identical for any valid proof subset over the same cutover.
    pub fn verify(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<MigrationId> {
        self.check_votes()?;
        self.check_size()?;
        self.proposal.check_policy(pin, policy, registry)?;
        if self.votes.len() < usize::from(policy.threshold) {
            return Err(Error::Invalid("missing channel migration quorum"));
        }
        let input = self.proposal.signing_input(registry)?;
        for vote in &self.votes {
            let voter = policy
                .voters
                .get(usize::from(vote.position))
                .ok_or(Error::Invalid("unknown migration voter"))?;
            registry.get(voter.authority.suite)?.verify(
                &voter.authority,
                &input,
                &vote.signature,
            )?;
        }
        self.proposal.id_of(&input, registry)
    }

    fn check_size(&self) -> Result<()> {
        CERTIFICATE.check_size(self)
    }

    fn check_votes(&self) -> Result<()> {
        check_max(
            "migration votes",
            limits::MAX_MIGRATION_VOTERS,
            self.votes.len(),
        )?;
        if !self
            .votes
            .windows(2)
            .all(|pair| pair[0].position < pair[1].position)
        {
            return Err(Error::Invalid("duplicate or unsorted migration votes"));
        }
        Ok(())
    }
}

/// Decodes a policy from the front of `bytes`, bounding its voter count
/// with `check_voters` before reading the voters. Keeps the knowledge of
/// the policy's field order beside its definition.
fn take_policy(
    bytes: &[u8],
    check_voters: impl Fn(&ChannelId, usize) -> Result<()>,
) -> Result<(MigrationPolicy, &[u8])> {
    let ((source, threshold, max_faults, count), rest): ((ChannelId, u16, u16, usize), _) =
        take(bytes)?;
    check_voters(&source, count)?;
    let (voters, rest) = take_seq(rest, count)?;
    Ok((
        MigrationPolicy {
            source,
            threshold,
            max_faults,
            voters,
        },
        rest,
    ))
}

fn validate_source_digest(
    digest: &Digest,
    source: &ChannelId,
    wrong_suite: &'static str,
    registry: &Registry,
) -> Result<()> {
    if digest.suite != source.suite() {
        return Err(Error::Invalid(wrong_suite));
    }
    validate_digest(digest, registry)
}

fn validate_digest(digest: &Digest, registry: &Registry) -> Result<()> {
    let len = registry.get(digest.suite)?.hash(&[]).bytes.len();
    if digest.bytes.len() != len {
        return Err(Error::Invalid("invalid migration digest length"));
    }
    Ok(())
}

fn validate_linked_commitment(digest: &Digest, registry: &Registry) -> Result<()> {
    let len = digest.bytes.len();
    if len == 0 || len > limits::MAX_DIGEST_BYTES {
        return Err(Error::Invalid("invalid cutover link commitment length"));
    }
    if registry.get(digest.suite).is_ok() {
        validate_digest(digest, registry)?;
    }
    Ok(())
}
