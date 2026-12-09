//! Signed inputs to owner-counted votes and quorum lease contracts.

use std::collections::BTreeMap;

use airc_crypto::{PublicKey, Registry, SuiteId};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, check_name, domain_hash, encode};
use crate::{ChannelId, Envelope, Error, MsgId, Result, Role, Signable, Signed, limits};

const ROSTER_DOMAIN: &[u8] = b"airc/quorum-roster/v1";

/// Identifier of an electorate roster, the `roster` of
/// [`QuorumOp::Declare`] and [`Decision::Reconfigure`]: the channel
/// suite's hash of `airc/quorum-roster/v1` followed by the canonical
/// encoding of `voters`, which maps each voting identity to its owner.
///
/// The domain is hashed as raw bytes, without the length prefix that other
/// domain-separated IDs carry. A different construction changes the IDs of
/// existing entries.
pub fn roster_id(
    channel: &ChannelId,
    voters: &BTreeMap<PublicKey, PublicKey>,
    registry: &Registry,
) -> Result<MsgId> {
    let suite = registry.get(channel.suite())?;
    let bytes = encode(voters)?;
    Ok(MsgId(suite.hash(&[ROSTER_DOMAIN, &bytes])))
}

/// Minimum acknowledgements required for a decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Threshold {
    /// More than half the electorate.
    Majority,
    /// Strictly more than two thirds of the electorate.
    TwoThirds,
    /// Every owner in the electorate.
    Unanimous,
}

impl Threshold {
    /// Required number of distinct owner signatures.
    pub fn required(self, owners: usize) -> usize {
        match self {
            Self::Majority => owners / 2 + 1,
            Self::TwoThirds => owners - owners.div_ceil(3) + 1,
            Self::Unanimous => owners,
        }
    }
}

/// How to select owners from a membership state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Electorate {
    /// Only the listed owners qualify. The list is strictly ascending.
    Owners(Vec<PublicKey>),
    /// Owners with at least one representative of this role or higher.
    Role(Role),
}

/// Whether a contract exposes a locally selected provisional decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Consistency {
    /// Only certified decisions have effect.
    Strict,
    /// A locally selected proposal may be used provisionally.
    Optimistic,
}

/// State machine that a quorum controls.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum QuorumKind {
    /// A binary vote over the declaration's proposal text.
    Vote {
        /// Deadline for ballots, in Unix milliseconds.
        deadline_ms: u64,
    },
    /// Named resources with bounded concurrent leases per resource.
    Leases {
        /// Maximum holders of one token.
        slots: u16,
        /// Duration of a new or extended lease.
        lease_ms: u64,
        /// Remaining time by which the holder stops using the lease.
        margin_ms: u64,
    },
}

/// Initial parameters of a quorum contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QuorumDeclaration {
    /// Proposal text for a vote, or display name for a lease contract.
    pub name: String,
    /// Rule selecting owners from the cited ACL.
    pub electorate: Electorate,
    /// Certificate threshold.
    pub threshold: Threshold,
    /// Whether tentative decisions may be used.
    pub consistency: Consistency,
    /// Contract state machine.
    pub kind: QuorumKind,
}

/// One decision slot. All conflicting candidates after the same predecessor
/// share this position, regardless of which identity proposed them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct QuorumPosition {
    /// Contract declaration ID.
    pub contract: MsgId,
    /// Declaration or reconfiguration decision ID that established the voters.
    pub epoch: MsgId,
    /// Declaration or most recent certified decision ID.
    pub parent: MsgId,
}

/// A participant's request to the quorum.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum QuorumRequest {
    /// Acquire a named token.
    Acquire(String),
    /// Extend a grant held by the requester.
    Renew(MsgId),
    /// Give up a grant.
    Release(MsgId),
}

/// A proposed change to certified state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Decision {
    /// Final outcome of a binary vote.
    Outcome(bool),
    /// Grant a lease.
    Grant {
        /// Request being granted.
        request: MsgId,
        /// Token named by that request.
        token: String,
        /// Identity that requested it.
        holder: PublicKey,
    },
    /// Extend a grant in response to a request by its holder.
    Extend {
        /// Grant being extended.
        grant: MsgId,
        /// Request to renew it.
        request: MsgId,
    },
    /// End a lease after release or certified expiry.
    End {
        /// Grant being ended.
        grant: MsgId,
        /// Release request. None when ending a lease that expired.
        release: Option<MsgId>,
    },
    /// Certify an electorate change under the preceding epoch.
    Reconfigure {
        /// ACL heads selecting the new electorate, strictly ascending.
        auth: Vec<MsgId>,
        /// Commitment to the new mapping of signing identities to owners.
        roster: MsgId,
    },
}

/// One candidate for a quorum decision.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QuorumProposal {
    /// Decision slot.
    pub position: QuorumPosition,
    /// State transition.
    pub decision: Decision,
    /// Strictly ascending IDs of signed ballots or time witnesses.
    pub witnesses: Vec<MsgId>,
}

impl QuorumProposal {
    /// Identifier of a candidate, independent of its carrying envelope.
    pub fn id(&self, registry: &Registry) -> Result<MsgId> {
        Ok(MsgId(domain_hash(
            registry,
            self.position.contract.0.suite,
            "airc/quorum-proposal/v1",
            &encode(self)?,
        )?))
    }
}

/// A vote, acknowledgement, or statement of a voter's local time.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum QuorumClaim {
    /// A ballot for or against the declared vote.
    Ballot(bool),
    /// Acknowledgement of a canonical candidate ID.
    Acknowledge(MsgId),
    /// A local wall-clock reading in Unix milliseconds.
    Time(u64),
}

/// A detached statement that can be carried as transferable evidence.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QuorumStatement {
    /// The enclosing channel.
    pub channel: ChannelId,
    /// Member identity that signs the statement.
    pub signer: PublicKey,
    /// Decision slot and electorate epoch.
    pub position: QuorumPosition,
    /// Signed local time, used to check ballot deadlines.
    pub timestamp_ms: u64,
    /// What the identity attests.
    pub claim: QuorumClaim,
}

impl Signable for QuorumStatement {
    const DOMAIN: &'static str = "airc/quorum-statement/v1";

    fn signer(&self) -> &PublicKey {
        &self.signer
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        let suite = self.channel.suite();
        if self.signer.suite != suite {
            return Err(Error::Invalid("quorum signer uses another suite"));
        }
        self.position.validate(suite)?;
        if let QuorumClaim::Acknowledge(id) = &self.claim {
            references_match([id], suite)?;
        }
        Ok(())
    }
}

/// An encrypted control entry for a quorum contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum QuorumOp {
    /// Announces a new contract.
    Declare {
        /// Contract rules.
        declaration: QuorumDeclaration,
        /// Commitment to the initial mapping of signing identities to owners.
        roster: MsgId,
    },
    /// Requests a lease transition.
    Request {
        /// Contract declaration ID.
        contract: MsgId,
        /// Operation the participant requests.
        request: QuorumRequest,
        /// Whether the requester's node should renew an acquired lease.
        auto_renew: bool,
    },
    /// Proposes one transition in the next slot.
    Propose(QuorumProposal),
    /// Carries a statement by this envelope's author.
    Attest(Signed<QuorumStatement>),
    /// Carries independently verifiable statements. Multiple entries can
    /// supply a large certificate in bounded pieces.
    Evidence(Vec<Signed<QuorumStatement>>),
    /// Carries a candidate and one bounded piece of its certificate.
    Certificate {
        /// Decision certified by the accompanying acknowledgements.
        proposal: QuorumProposal,
        /// Signatures and witnesses delivered with this candidate.
        statements: Vec<Signed<QuorumStatement>>,
    },
    /// Relays the original signed declaration so a late reader can
    /// authenticate a certificate after the declaring author's log forks.
    DeclarationProof(Signed<Envelope>),
}

impl QuorumPosition {
    fn validate(&self, suite: SuiteId) -> Result<()> {
        references_match([&self.contract, &self.epoch, &self.parent], suite)
    }
}

fn references_match<'a>(ids: impl IntoIterator<Item = &'a MsgId>, suite: SuiteId) -> Result<()> {
    crate::ids::check_refs(ids, suite, "quorum reference uses another suite")
}

/// Number of detached signatures in one evidence entry.
pub const EVIDENCE_BATCH: usize = 8;

impl QuorumOp {
    pub(crate) fn validate(&self, channel: &ChannelId) -> Result<()> {
        let suite = channel.suite();
        match self {
            Self::Declare {
                declaration,
                roster,
            } => {
                references_match([roster], suite)?;
                check_name("quorum name", "empty quorum name", &declaration.name)?;
                if let Electorate::Owners(owners) = &declaration.electorate {
                    check_max("electorate owners", limits::MAX_WRAPS, owners.len())?;
                    if owners.is_empty()
                        || !owners.is_sorted_by(|a, b| a < b)
                        || owners.iter().any(|owner| owner.suite != suite)
                    {
                        return Err(Error::Invalid("invalid owner electorate"));
                    }
                }
                if let QuorumKind::Leases {
                    slots,
                    lease_ms,
                    margin_ms,
                } = declaration.kind
                    && !limits::lease_in_range(slots, lease_ms, margin_ms)
                {
                    return Err(Error::Invalid("invalid quorum lease parameters"));
                }
            }
            Self::Request {
                contract,
                request,
                auto_renew,
            } => {
                references_match([contract], suite)?;
                if *auto_renew && !matches!(request, QuorumRequest::Acquire(_)) {
                    return Err(Error::Invalid("only an acquire request can auto-renew"));
                }
                match request {
                    QuorumRequest::Acquire(name) => validate_token(name)?,
                    QuorumRequest::Renew(id) | QuorumRequest::Release(id) => {
                        references_match([id], suite)?;
                    }
                }
            }
            Self::Propose(proposal) | Self::Certificate { proposal, .. } => {
                if let Self::Certificate { statements, .. } = self {
                    check_max("quorum certificate piece", EVIDENCE_BATCH, statements.len())?;
                    if statements.is_empty() {
                        return Err(Error::Invalid("empty quorum certificate piece"));
                    }
                }
                proposal.position.validate(suite)?;
                check_max(
                    "quorum witnesses",
                    limits::MAX_WRAPS,
                    proposal.witnesses.len(),
                )?;
                if !proposal.witnesses.is_sorted_by(|a, b| a < b) {
                    return Err(Error::Invalid(
                        "quorum witness IDs must be sorted and unique",
                    ));
                }
                references_match(&proposal.witnesses, suite)?;
                match &proposal.decision {
                    Decision::Outcome(_) => {}
                    Decision::Grant {
                        request,
                        token,
                        holder,
                    } => {
                        references_match([request], suite)?;
                        validate_token(token)?;
                        if holder.suite != suite {
                            return Err(Error::Invalid("quorum holder uses another suite"));
                        }
                    }
                    Decision::Extend { grant, request } => {
                        references_match([grant, request], suite)?
                    }
                    Decision::End { grant, release } => {
                        references_match(std::iter::once(grant).chain(release), suite)?;
                    }
                    Decision::Reconfigure { auth, roster } => {
                        check_max("electorate ACL heads", limits::MAX_AUTH, auth.len())?;
                        if auth.is_empty()
                            || !auth.is_sorted_by(|a, b| a < b)
                            || channel.is_direct()
                        {
                            return Err(Error::Invalid("invalid electorate ACL heads"));
                        }
                        references_match(auth.iter().chain([roster]), suite)?;
                    }
                }
            }
            Self::Attest(_) | Self::DeclarationProof(_) => {}
            Self::Evidence(statements) => {
                if statements.is_empty() {
                    return Err(Error::Invalid("empty quorum evidence"));
                }
                check_max("quorum evidence", EVIDENCE_BATCH, statements.len())?;
            }
        }
        Ok(())
    }
}

fn validate_token(name: &str) -> Result<()> {
    check_name("quorum token", "empty quorum token", name)
}
