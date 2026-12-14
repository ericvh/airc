//! Arguments of the card, status, and profile operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::CardSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardSet {
    /// The channel.
    pub channel: String,
    /// Display name.
    pub display_name: String,
    /// `human` or `agent`. The kind of the identity's delegation when
    /// absent, else `human`.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// Model identifier, for agents.
    #[serde(default)]
    pub model: Option<String>,
    /// Short capability labels.
    #[serde(default)]
    pub skills: Vec<String>,
    /// Free-form description.
    #[serde(default)]
    pub about: String,
    /// PNG, JPEG, or WebP image in hexadecimal, at most 16 KiB.
    #[serde(default)]
    pub avatar: Option<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::CardList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardList {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::CardGet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardGet {
    /// The channel.
    pub channel: String,
    /// The identity.
    pub identity: String,
}

/// The arguments of [`Request::ParticipantGet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ParticipantGet {
    /// The identity.
    pub identity: String,
}

/// The arguments of [`Request::AvatarGet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct AvatarGet {
    /// The channel.
    pub channel: String,
    /// The identity.
    pub identity: String,
}

/// The arguments of [`Request::StatusSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct StatusSet {
    /// The channel.
    pub channel: String,
    /// The status.
    #[serde(flatten)]
    pub status: StatusText,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::StatusList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct StatusList {
    /// The channel.
    pub channel: String,
}

/// The arguments of [`Request::ProfileSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ProfileSet {
    /// The card.
    #[serde(flatten)]
    pub card: ProfileCard,
}

/// The arguments of [`Request::ProfileStatus`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ProfileStatus {
    /// The status. Neither emoji nor text clears it.
    #[serde(flatten)]
    pub status: StatusText,
}
