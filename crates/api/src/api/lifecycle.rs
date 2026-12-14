//! Local preparation, submission, and reporting of channel lifecycle decisions.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An author position range in the archive preview, including both ends.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveRange {
    /// Author identity token.
    pub author: String,
    /// First position in the range.
    pub first: u64,
    /// Last position in the range.
    pub last: u64,
}

/// The last retained position of an author's prefix.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveHead {
    /// Author identity token.
    pub author: String,
    /// Last position included in the prefix.
    pub position: u64,
    /// Message ID at this exact position.
    pub message: String,
}

/// An unsigned lifecycle statement prepared against a known group.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LifecycleStatement {
    /// Exact group channel token, independent of its name.
    pub channel: String,
    /// The name signed in this group's genesis.
    pub name: String,
    /// Canonical public genesis in hexadecimal, including the original authority seats.
    pub genesis: String,
    /// Detached lifecycle statement in hexadecimal.
    pub statement: String,
}

/// The exact archive cut and the history known to this replica outside it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelArchivePreview {
    /// Exact group channel token.
    pub channel: String,
    /// The name signed in this group's genesis.
    pub name: String,
    /// The portable signed-boundary format in hexadecimal.
    pub boundary: String,
    /// Exact author prefixes committed to in this boundary.
    pub heads: Vec<ArchiveHead>,
    /// Known missing positions.
    pub gaps: Vec<ArchiveRange>,
    /// IDs of missing dependencies of held entries outside the boundary.
    pub missing_dependencies: Vec<String>,
    /// Held valid positions outside this boundary.
    pub excluded: Vec<ArchiveRange>,
    /// Number of held valid entries excluded by the cut.
    pub excluded_entries: usize,
    /// Whether this boundary is partial for this replica.
    pub partial: bool,
    /// Statement and genesis to take to the creating owner. A partial cut
    /// requires `accept_partial` before the daemon returns a statement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<LifecycleStatement>,
}

/// Selected state of a group on this replica.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelLifecycleState {
    /// No archive or deletion is selected.
    Open,
    /// History is read-only at the selected signed boundary.
    Archived,
    /// A durable tombstone permanently closes this channel ID.
    Deleted,
}

/// State of deletion reclamation on this daemon.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LifecyclePurge {
    /// The group has no selected deletion.
    None,
    /// Journal or managed state is still being reclaimed locally.
    Pending,
    /// Journal and managed state reclamation have completed locally.
    Complete,
}

/// The selected lifecycle decision and pending work on this daemon.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelLifecycle {
    /// Exact group channel token.
    pub channel: String,
    /// Selected state, independent of any archive still awaiting history.
    pub state: ChannelLifecycleState,
    /// Local deletion reclamation state.
    pub purge: LifecyclePurge,
    /// Digest of the selected proof in hexadecimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// Endpoints reporting the selected proof within the last minute.
    /// These are reports of receipt only. No peer erasure is established.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proof_peers: Vec<String>,
    /// Endpoints with recent signed claims of applying the selected archive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_claim_peers: Vec<String>,
    /// Endpoints with recent signed claims of applying this deletion.
    /// A claim cannot establish erasure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deletion_claim_peers: Vec<String>,
    /// Digest of a separate archive proof waiting for enough history to select it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting_history: Option<String>,
}

/// Result of checking the submitted proof against the local decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleDisposition {
    /// This proof is the selected durable decision.
    Selected,
    /// This valid archive proof still needs local history to be checked.
    AwaitingHistory,
    /// A valid proof was submitted and a different decision took precedence.
    Superseded,
}

/// Progress of submitting a signed proof to the daemon.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LifecycleSubmission {
    /// Number of consecutive proof bytes accepted, which is the next offset.
    pub received: u32,
    /// Local status once the complete proof has been checked against the durable decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ChannelLifecycle>,
    /// How the completed proof relates to the selected or pending one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<LifecycleDisposition>,
}
