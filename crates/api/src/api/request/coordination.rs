//! Arguments of the task, contract, lease, vote, and quorum operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::TaskRequest`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TaskRequest {
    /// The channel.
    pub channel: String,
    /// What is asked for.
    pub text: String,
    /// Identities to address.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Time after which no result is wanted, Unix milliseconds.
    #[serde(default)]
    pub deadline_ms: Option<u64>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::TaskProgress`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TaskProgress {
    /// The channel.
    pub channel: String,
    /// Message token of the request.
    pub task: String,
    /// The report.
    pub text: String,
    /// Identities to address.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::TaskResult`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TaskResult {
    /// The channel.
    pub channel: String,
    /// Message token of the request.
    pub task: String,
    /// Whether the task was fulfilled.
    pub success: bool,
    /// The report.
    pub text: String,
    /// Identities to address.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::TaskCancel`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TaskCancel {
    /// The channel.
    pub channel: String,
    /// Message token of the request.
    pub task: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::TaskList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TaskList {
    /// The channel.
    pub channel: String,
    /// Only tasks in this state.
    #[serde(default)]
    pub state: Option<TaskState>,
}

/// The arguments of [`Request::ContractDeclare`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContractDeclare {
    /// The channel.
    pub channel: String,
    /// Display name.
    pub name: String,
    /// Identity key of the arbiter.
    pub arbiter: String,
    /// Number of concurrent holders per token.
    pub slots: u16,
    /// Lease duration from the arbiter's last grant or extension.
    pub lease_ms: u64,
    /// Time a holder allows for clock disagreement.
    #[serde(default)]
    pub margin_ms: u64,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ContractList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContractList {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::LeaseRequest`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct LeaseRequest {
    /// The channel.
    pub channel: String,
    /// Message token of the declaration.
    pub contract: String,
    /// Resource name.
    pub token: String,
    /// Renew automatically while the request holds a lease.
    #[serde(default)]
    pub auto_renew: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::LeaseRenew`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct LeaseRenew {
    /// The channel.
    pub channel: String,
    /// Message token of the declaration.
    pub contract: String,
    /// Message token of the lease request.
    pub request: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::LeaseRelease`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct LeaseRelease {
    /// The channel.
    pub channel: String,
    /// Message token of the declaration.
    pub contract: String,
    /// Message token of the lease request.
    pub request: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::VoteDeclare`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct VoteDeclare {
    /// Channel token.
    pub channel: String,
    /// Proposal text.
    pub name: String,
    /// Ballot deadline in Unix milliseconds.
    pub deadline_ms: u64,
    /// Electorate and consistency.
    #[serde(flatten)]
    pub options: QuorumOptions,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::VoteCast`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct VoteCast {
    /// Channel token.
    pub channel: String,
    /// Declaration token.
    pub contract: String,
    /// Whether to approve the proposal.
    pub approve: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::VoteCastInEpoch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct VoteCastInEpoch {
    /// Channel token.
    pub channel: String,
    /// Declaration token.
    pub contract: String,
    /// Electorate epoch reviewed by the signer.
    pub epoch: String,
    /// Whether to approve the proposal.
    pub approve: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumDeclare`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumDeclare {
    /// Channel token.
    pub channel: String,
    /// Contract name.
    pub name: String,
    /// Maximum concurrent holders per token.
    pub slots: u16,
    /// Lease duration in milliseconds.
    pub lease_ms: u64,
    /// Holder drift margin in milliseconds.
    #[serde(default)]
    pub margin_ms: u64,
    /// Electorate and consistency.
    #[serde(flatten)]
    pub options: QuorumOptions,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumList {
    /// Channel token.
    pub channel: String,
}

/// The arguments of [`Request::VoteList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct VoteList {
    /// Channel token.
    pub channel: String,
}

/// The arguments of [`Request::QuorumAcquire`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumAcquire {
    /// Channel token.
    pub channel: String,
    /// Contract declaration token.
    pub contract: String,
    /// Resource name.
    pub token: String,
    /// Renew the acquired lease automatically.
    #[serde(default)]
    pub auto_renew: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumRenew`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumRenew {
    /// Channel token.
    pub channel: String,
    /// Contract declaration token.
    pub contract: String,
    /// Certified grant candidate token.
    pub grant: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumRelease`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumRelease {
    /// Channel token.
    pub channel: String,
    /// Contract declaration token.
    pub contract: String,
    /// Certified grant candidate token.
    pub grant: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumPropose`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumPropose {
    /// Channel token.
    pub channel: String,
    /// Contract declaration token.
    pub contract: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::QuorumAck`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct QuorumAck {
    /// Channel token.
    pub channel: String,
    /// Contract declaration token.
    pub contract: String,
    /// Canonical candidate token, shown by quorum list.
    pub candidate: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}
