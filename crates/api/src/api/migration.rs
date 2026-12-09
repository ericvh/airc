//! Migration policies, proposals, votes, and certificates as files and
//! as a daemon reports them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{History, Role};

/// One owner's voting authority in a migration policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationVoter {
    /// The owner: `owner:…` for an enrolled owner, the identity token of a
    /// legacy owner's key.
    pub owner: String,
    /// The identity that votes for the owner.
    pub authority: String,
}

/// A migration policy and its ID.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationPolicy {
    /// The source channel.
    pub channel: String,
    /// The policy ID in hexadecimal: what original anchors approve.
    pub id: String,
    /// Votes a certificate needs.
    pub threshold: u16,
    /// The bound on dishonest or compromised voting authorities.
    pub max_faults: u16,
    /// The electorate, in owner order.
    pub voters: Vec<MigrationVoter>,
    /// The policy file, in hexadecimal.
    pub policy: String,
}

/// Bootstrap approvals of the daemon's identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationApprovals {
    /// The source channel.
    pub channel: String,
    /// The approved policy ID in hexadecimal.
    pub id: String,
    /// The original anchors approved for.
    pub anchors: Vec<String>,
    /// The approvals file, in hexadecimal.
    pub approvals: String,
}

/// The place of a successor seat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MigrationStanding {
    /// The successor group's creator.
    Creator,
    /// A permanent observer of the successor group.
    Observer,
    /// An ordinary member.
    Member,
    /// A party of a successor direct channel.
    Party,
}

/// One seat of a successor roster.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationSeat {
    /// The owner, as in [`MigrationVoter::owner`].
    pub owner: String,
    /// The seat's identity in the successor.
    pub identity: String,
    /// The seat's place.
    pub standing: MigrationStanding,
    /// A member's role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// A member's history access.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<History>,
}

/// A checked proposal of a successor.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationProposal {
    /// The source channel.
    pub channel: String,
    /// The successor channel.
    pub successor: String,
    /// The migration ID in hexadecimal: what voters sign.
    pub migration: String,
    /// Author logs the boundary covers.
    pub authors: usize,
    /// The successor roster's seats.
    pub seats: Vec<MigrationSeat>,
    /// The proposal file, in hexadecimal. Absent from a check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<String>,
    /// The history evidence file, in hexadecimal. Absent from a check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<String>,
    /// The roster file, in hexadecimal. Absent from a check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roster: Option<String>,
}

/// A verified migration certificate.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationCertificate {
    /// The source channel.
    pub channel: String,
    /// The successor channel.
    pub successor: String,
    /// The migration ID in hexadecimal.
    pub migration: String,
    /// Votes the certificate carries.
    pub votes: usize,
    /// The certificate file, in hexadecimal.
    pub certificate: String,
}

/// The genesis and first grants of a group successor, written by its
/// creator seat ahead of the cutover.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationActivation {
    /// The source channel.
    pub channel: String,
    /// The successor channel.
    pub successor: String,
    /// The migration ID in hexadecimal.
    pub migration: String,
    /// Entries the activation carries: the genesis and one grant per member
    /// seat.
    pub entries: usize,
    /// The activation file, in hexadecimal.
    pub activation: String,
}

/// A channel's migration state on this daemon.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MigrationStatus {
    /// The channel.
    pub channel: String,
    /// The pinned migration policy. Absent when none is pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<MigrationPolicy>,
    /// The applied cutover's migration ID in hexadecimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration: Option<String>,
    /// The successor of an undisputed applied cutover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor: Option<String>,
    /// Whether another certified cutover disputes the applied one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub succession_disputed: bool,
    /// The channel this one succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<String>,
    /// Epochs of the predecessor this identity is entitled to and does not
    /// hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_history: Option<usize>,
    /// Entries of this identity held outside the boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_resends: Option<usize>,
    /// Migration IDs, in hexadecimal, of the proposals that unlocks this
    /// daemon holds abandon: no certificate of them is accepted, and no
    /// vote lock holds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub abandoned: Vec<String>,
}
