//! Owner key histories as a daemon pins them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether a pinned owner's verified paths establish active keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerState {
    /// One path is in effect; its keys are active.
    Active,
    /// The verified paths conflict; neither old nor new keys may sign new
    /// delegations, bindings, or votes.
    Disputed,
}

/// Which signers approved competing successors of a disputed owner.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerConflict {
    /// Operational keys approved competing owner key rotations.
    Rotation,
    /// Recovery signers approved competing owner key recoveries.
    Recovery,
}

/// The kind of a record of an owner key history.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerChangeKind {
    /// The enrollment: the owner ID, its first keys, and recovery policy.
    Enroll,
    /// A planned owner key rotation.
    Rotate,
    /// An owner key recovery signed by the recovery policy.
    Recover,
    /// A recovery policy change, with a rotation of the keys.
    SetRecovery,
}

/// One record of an owner key history.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct OwnerRecord {
    /// The record's ID in hexadecimal.
    pub id: String,
    /// What the record changes.
    pub change: OwnerChangeKind,
    /// The record's position: 0 for the enrollment.
    pub sequence: u64,
    /// The signing key the record establishes.
    pub identity: String,
    /// The keys that endorsed the record.
    pub signers: Vec<String>,
}

/// The keys, and how many of them, that can replace an owner's root key.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecoveryPolicy {
    /// Recovery signers that must endorse.
    pub threshold: u8,
    /// The recovery signers' identity tokens.
    pub signers: Vec<String>,
}

/// An owner key history this daemon pins.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct OwnerHistory {
    /// The owner ID, `owner:…`.
    pub owner: String,
    /// Whether one path is in effect.
    pub state: OwnerState,
    /// For a disputed owner, which signers disagree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<OwnerConflict>,
    /// The active signing key. Absent while disputed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// The recovery policy of the active path. Absent while disputed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<RecoveryPolicy>,
    /// The records of the active path, or of the longest path while
    /// disputed, enrollment first.
    pub records: Vec<OwnerRecord>,
    /// Retired keys: every signing key of a verified path other than the
    /// active one. They stay valid on what they signed before.
    pub retired: Vec<String>,
    /// Verified paths retained, competing tips included.
    pub paths: usize,
    /// Whether this daemon's identity is a key of the history.
    pub mine: bool,
}
