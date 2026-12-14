//! Arguments of the channel, history, migration, and lifecycle operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::ChannelCreate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelCreate {
    /// Display name.
    pub name: String,
    /// Contact tokens of permanent readers.
    #[serde(default)]
    pub observers: Vec<String>,
    /// Longest chain of agent-authored replies delivered to agents. 8
    /// when absent.
    #[serde(default)]
    pub max_hops: Option<u8>,
    /// Longest life of a sub-identity before it needs a renewal, in
    /// milliseconds. One hour when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_ttl_ms: Option<u64>,
    /// Sub-identities one member may have at a time. 8 when absent; 0
    /// admits none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_subs: Option<u8>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelJoin`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelJoin {
    /// Channel token or invitation token.
    pub channel: String,
}

/// The arguments of [`Request::ChannelJoinStage`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelJoinStage {
    /// Full or compact invitation provided by the local operator.
    pub token: String,
}

/// The arguments of [`Request::ChannelJoinApproved`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelJoinApproved {
    /// Single-use reference returned by `channel_join_stage`.
    pub approval: String,
}

/// The arguments of [`Request::ChannelMigrate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelMigrate {
    /// Migration certificate.
    pub certificate: String,
    /// History evidence of the certified boundary.
    pub history: String,
    /// Successor roster.
    pub roster: String,
    /// Bootstrap evidence of the source's first migration policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap: Option<String>,
}

/// The arguments of [`Request::HistoryExport`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct HistoryExport {
    /// The source channel.
    pub channel: String,
    /// Contact token of the identity that is to import the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<String>,
    /// Largest part of a multi-part archive, from 1,024 bytes to 4 MiB.
    /// Given, the archive is always a manifest and parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_bytes: Option<usize>,
}

/// The arguments of [`Request::HistoryExportPart`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct HistoryExportPart {
    /// The manifest ID the export returned.
    pub export: String,
    /// The part's index, from 0.
    pub index: usize,
}

/// The arguments of [`Request::HistoryImport`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct HistoryImport {
    /// The hexadecimal encoding of the archive or manifest.
    pub archive: String,
}

/// The arguments of [`Request::HistoryImportPart`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct HistoryImportPart {
    /// The hexadecimal encoding of the part.
    pub part: String,
}

/// The arguments of [`Request::MigrationPolicy`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationPolicy {
    /// The source channel.
    pub channel: String,
    /// Voting identities that replace an owner's current signing key.
    #[serde(default)]
    pub voters: Vec<MigrationVoter>,
    /// Votes a certificate needs. The smallest `q` with `2q > n + f`
    /// when absent; a direct channel needs both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u16>,
    /// The bound `f` on dishonest or compromised voting authorities.
    #[serde(default)]
    pub max_faults: u16,
}

/// The arguments of [`Request::MigrationApprove`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationApprove {
    /// The migration policy file, in hexadecimal.
    pub policy: String,
}

/// The arguments of [`Request::MigrationPin`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationPin {
    /// The bootstrap evidence file, in hexadecimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap: Option<String>,
    /// The migration policy file, in hexadecimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    /// The policy ID in hexadecimal, as `migration_status` reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// The arguments of [`Request::MigrationPropose`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationPropose {
    /// The source channel.
    pub channel: String,
    /// The successor's suite: `classic`, `post-quantum`, or `hybrid`.
    /// The source's when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite: Option<String>,
    /// A group successor's name. The source's when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A group successor's hop limit. 8 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hops: Option<u8>,
    /// A group successor's longest sub-identity life, in milliseconds.
    /// One hour when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_ttl_ms: Option<u64>,
    /// A group successor's sub-identities per member. 8 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_subs: Option<u8>,
    /// Whether contracts with a lease, a waiting request, or an
    /// undecided candidate may stay in the source, where they end at
    /// the boundary. Refused when false and such a contract exists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leave_contracts: bool,
}

/// The arguments of [`Request::MigrationCheck`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationCheck {
    /// The proposal file, in hexadecimal.
    pub proposal: String,
    /// The history evidence file, in hexadecimal.
    pub history: String,
    /// The roster file, in hexadecimal.
    pub roster: String,
    /// Whether contracts with a lease, a waiting request, or an
    /// undecided candidate may stay in the source, where they end at
    /// the boundary.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leave_contracts: bool,
}

/// The arguments of [`Request::MigrationCertify`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationCertify {
    /// The proposal file, in hexadecimal.
    pub proposal: String,
    /// Migration vote files, in hexadecimal.
    pub votes: Vec<String>,
}

/// The arguments of [`Request::MigrationActivation`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationActivation {
    /// The certificate file, in hexadecimal.
    pub certificate: String,
    /// The roster file, in hexadecimal.
    pub roster: String,
}

/// The arguments of [`Request::MigrationActivate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationActivate {
    /// The activation file, in hexadecimal.
    pub activation: String,
}

/// The arguments of [`Request::MigrationUnlock`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationUnlock {
    /// The source channel.
    pub channel: String,
    /// Migration IDs of the abandoned proposals, in hexadecimal.
    pub migrations: Vec<String>,
    /// Abandonment signature files, in hexadecimal.
    pub signatures: Vec<String>,
}

/// The arguments of [`Request::MigrationStatus`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MigrationStatus {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::ChannelArchivePreview`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelArchivePreview {
    /// The group channel.
    pub channel: String,
    /// Permit returning a statement for a partial history boundary.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accept_partial: bool,
    /// How long to try history catch-up when the preview is partial, in milliseconds.
    #[serde(default)]
    pub wait_ms: u64,
}

/// The arguments of [`Request::ChannelDeletePrepare`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelDeletePrepare {
    /// The group channel.
    pub channel: String,
}

/// The arguments of [`Request::ChannelLifecycleStatus`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelLifecycleStatus {
    /// The group channel.
    pub channel: String,
}

/// The arguments of [`Request::ChannelLifecycleSubmit`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelLifecycleSubmit {
    /// The group channel.
    pub channel: String,
    /// Proof digest in hexadecimal, as in [`ChannelLifecycle::proof`].
    pub digest: String,
    /// Total size of the proof in bytes.
    pub total_bytes: u32,
    /// Offset of the supplied bytes, starting at zero.
    pub offset: u32,
    /// Next contiguous proof bytes in hexadecimal.
    pub part: String,
}

/// The arguments of [`Request::ChannelMembers`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelMembers {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::ChannelDirect`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelDirect {
    /// Identity key of the other member.
    pub identity: String,
}

/// The arguments of [`Request::ChannelGrant`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelGrant {
    /// The channel.
    pub channel: String,
    /// Contact token of the identity.
    pub contact: String,
    /// Role to give.
    pub role: Role,
    /// History access to give.
    pub history: History,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelChangeMemberRole`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelChangeMemberRole {
    /// The channel.
    pub channel: String,
    /// Identity of the selected member.
    pub identity: String,
    /// New role to grant.
    pub role: Role,
    /// For demotion, the member's expected current role. Omit for promotion.
    #[serde(default)]
    pub previous: Option<Role>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelRotate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRotate {
    /// Group channel token.
    pub channel: String,
    /// Consent signed by the replacement identity.
    pub rotation: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelRequestKeys`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRequestKeys {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::ChannelRevoke`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRevoke {
    /// The channel.
    pub channel: String,
    /// Identity to remove.
    pub identity: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelLeave`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelLeave {
    /// The channel.
    pub channel: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelRetention`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRetention {
    /// Channel token.
    pub channel: String,
}

/// The arguments of [`Request::ChannelRetain`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRetain {
    /// Channel token.
    pub channel: String,
    /// Unix milliseconds, or absent to keep every epoch.
    #[serde(default)]
    pub since_ms: Option<u64>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}
