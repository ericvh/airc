//! Result and option types for arbiter contracts, votes, and quorum leases.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Role;

/// Required agreement for a quorum certificate.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Threshold {
    /// More than half of the owners.
    Majority,
    /// Strictly more than two thirds of the owners.
    #[default]
    TwoThirds,
    /// Every owner.
    Unanimous,
}

mirror!(Threshold <=> airc_proto::Threshold {
    Majority <=> Majority,
    TwoThirds <=> TwoThirds,
    Unanimous <=> Unanimous,
});

/// Shared parameters for owner-counted decisions.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumOptions {
    /// Owner keys to select explicitly.
    #[serde(default)]
    pub owners: Vec<String>,
    /// Minimum role. Defaults to writer if `owners` is empty.
    #[serde(default)]
    pub role: Option<Role>,
    /// Owner threshold for finality.
    #[serde(default)]
    pub threshold: Threshold,
    /// Expose a tentative decision before it is certified.
    #[serde(default)]
    pub optimistic: bool,
}

/// Derived state of an arbiter-mode lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Contract {
    /// Message token of its declaration.
    pub id: String,
    /// Identity that declared the contract.
    pub declared_by: String,
    /// Owner accountable for the declarer.
    pub declared_owner: String,
    /// Kind asserted by the declarer's owner, if recorded.
    pub declared_kind: Option<super::AssertedKind>,
    /// Display name.
    pub name: String,
    /// Identity whose log decides leases.
    pub arbiter: String,
    /// Concurrent leases per token.
    pub slots: u16,
    /// Lease duration in milliseconds.
    pub lease_ms: u64,
    /// Time to allow for clock disagreement in milliseconds.
    pub margin_ms: u64,
    /// Whether all known arbiter positions could be evaluated.
    pub complete: bool,
    /// Whether the arbiter is still a member.
    pub arbiter_present: bool,
    /// Per-resource state keyed by token name.
    pub tokens: std::collections::BTreeMap<String, LeaseToken>,
}

/// The state of one resource in a lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LeaseToken {
    /// Fencing counter of the latest valid grant for this token.
    pub counter: u64,
    /// Grants still active in the part of the arbiter's log held here.
    pub leases: Vec<Lease>,
    /// Ungranted requests, by message token.
    pub waiting: Vec<LeaseRequest>,
}

/// A grant still active in the arbiter's log.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Lease {
    /// Message token of the grant.
    pub grant: String,
    /// Message token of the request it grants.
    pub request: String,
    /// Identity holding the lease.
    pub holder: String,
    /// Fencing counter for this grant of the token.
    pub counter: u64,
    /// When the lease ends by the arbiter's clock unless extended.
    pub deadline_ms: u64,
    /// Number of extensions granted.
    pub extensions: u32,
    /// Message token of an unanswered renewal request, if any.
    pub renewal: Option<String>,
    /// Whether a holder or an admin released it before the arbiter ended it.
    pub released: Option<ReleaseReason>,
}

/// Release of a lease awaiting an end from its arbiter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseReason {
    /// The holder released it.
    Released,
    /// An admin released it.
    Forced,
}

/// A request waiting for a grant.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LeaseRequest {
    /// Message token of the request.
    pub request: String,
    /// Identity that asked for a lease.
    pub identity: String,
}

/// Whether a quorum is a vote or a lease contract. A client reads a kind a
/// newer daemon adds as [`QuorumKind::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuorumKind {
    /// A vote.
    Vote,
    /// A quorum lease contract.
    Leases,
    /// A kind this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// Resolved state of an owner-counted vote or quorum lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Quorum {
    /// Declaration token.
    pub id: String,
    /// Declaring identity.
    pub author: String,
    /// Accountable owner.
    pub author_owner: String,
    /// Kind asserted by the owner.
    pub author_kind: Option<super::AssertedKind>,
    /// Vote text or contract name.
    pub name: String,
    /// `vote` or `leases`.
    pub kind: QuorumKind,
    /// The declared deadline for a vote. Absent for lease contracts and
    /// from daemons that do not report this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vote_deadline_ms: Option<u64>,
    /// Electorate epoch to submit with a ballot from a review. Present for
    /// votes when the daemon can enforce this precondition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vote_review_epoch: Option<String>,
    /// Latest electorate epoch token.
    pub epoch: String,
    /// Most recent certified decision or initial declaration token.
    pub parent: String,
    /// Owner keys in the electorate.
    pub owners: Vec<String>,
    /// Required fraction of owner signatures, applied separately in each epoch.
    pub threshold: Threshold,
    /// Electorate by epoch, mapping each signing identity to its owner.
    pub electorates: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Required owner signatures.
    pub required: usize,
    /// Ballots keyed by owner.
    pub ballots: std::collections::BTreeMap<String, bool>,
    /// Certified vote outcome.
    pub outcome: Option<bool>,
    /// Active leases.
    pub leases: Vec<QuorumLease>,
    /// Candidates eligible for acknowledgement.
    pub pending: Vec<QuorumCandidate>,
    /// Tentative candidate selected under optimistic consistency.
    pub tentative: Option<String>,
    /// Certified transitions.
    pub decisions: Vec<QuorumCandidate>,
    /// Directly conflicting certificates, when fault tolerance was exceeded.
    pub conflicting: Vec<QuorumCandidate>,
    /// Transferable proofs of owner equivocation.
    pub equivocations: Vec<QuorumProof>,
    /// Whether a different electorate would follow current membership.
    pub reconfiguring: bool,
}

/// A quorum lease in certified state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumLease {
    /// Grant candidate token.
    pub grant: String,
    /// Original request token.
    pub request: String,
    /// Named resource.
    pub token: String,
    /// Holding identity.
    pub holder: String,
    /// Fencing counter.
    pub fence: u64,
    /// Deadline established by the certificate.
    pub deadline_ms: u64,
}

/// A candidate or certified transition of a quorum contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumCandidate {
    /// Canonical candidate token.
    pub id: String,
    /// Canonical proposal token, including the epoch, predecessor, and witnesses.
    pub proposal: String,
    /// Candidate action.
    pub action: String,
    /// Certified outcome for a binary decision.
    pub approved: Option<bool>,
    /// Request or grant that the action addresses.
    pub subject: Option<String>,
    /// Resource named by a grant proposal.
    pub token: Option<String>,
    /// Prospective holder named by a grant proposal.
    pub holder: Option<String>,
    /// Signed statements when certified.
    pub evidence: Vec<String>,
}

/// Two contradictory signatures from one owner.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumProof {
    /// Accountable owner.
    pub owner: String,
    /// First signed statement token.
    pub first: String,
    /// Conflicting signed statement token.
    pub second: String,
}
