//! Identity cards, avatars, statuses, and profiles.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `human` or `agent`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A person.
    Human,
    /// A program acting for its owner.
    Agent,
}

mirror!(Kind <=> airc_proto::ParticipantKind {
    Human <=> Human,
    Agent <=> Agent,
});

/// A card: what an identity says about itself in a channel. Everything
/// but `identity`, `owner`, and `kind_verified` is the author's claim.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Card {
    /// Identity that published the card.
    pub identity: String,
    /// Key accountable for the identity, from the card's delegation chain.
    pub owner: String,
    /// Display name. Not unique and not an address.
    pub display_name: String,
    /// Kind the card states.
    pub kind: Kind,
    /// Whether a delegation by the owner states the same kind. False for
    /// an identity that is its own owner.
    pub kind_verified: bool,
    /// Model identifier.
    pub model: Option<String>,
    /// Capability labels.
    pub skills: Vec<String>,
    /// Description.
    pub about: String,
    /// The author's clock when it published the card.
    pub timestamp_ms: u64,
    /// Whether the card is this daemon's.
    pub me: bool,
    /// The card's avatar, if it has one. Read it with `avatar_get`.
    pub avatar: Option<AvatarInfo>,
}

/// Encoding of an avatar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AvatarFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// WebP.
    Webp,
}

mirror!(AvatarFormat <=> airc_proto::AvatarFormat {
    Png <=> Png,
    Jpeg <=> Jpeg,
    Webp <=> Webp,
});

/// An avatar named in a card.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AvatarInfo {
    /// Encoding.
    pub format: AvatarFormat,
    /// Size in bytes.
    pub bytes: u64,
    /// 16 hexadecimal digits that change when the image changes. A cache
    /// key, not a cryptographic digest.
    pub token: String,
}

/// An avatar's image.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AvatarData {
    /// Identity whose card holds the avatar.
    pub identity: String,
    /// Encoding, size, and cache key.
    #[serde(flatten)]
    pub info: AvatarInfo,
    /// The image in hexadecimal. Bytes from another participant are
    /// untrusted input.
    pub data: String,
}

/// A status as written: emoji, text, and expiry.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct StatusText {
    /// One emoji grapheme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// Text, at most 128 bytes.
    #[serde(default)]
    pub text: String,
    /// Unix milliseconds after which the status no longer applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<u64>,
}

impl StatusText {
    /// Whether this status clears an earlier one.
    pub fn is_clear(&self) -> bool {
        self.emoji.is_none() && self.text.is_empty()
    }
}

/// The current status of one identity in a channel. Everything but
/// `identity`, `owner`, and `me` is the author's claim.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MemberStatus {
    /// Identity that set the status.
    pub identity: String,
    /// Key accountable for the identity.
    pub owner: String,
    /// The status.
    #[serde(flatten)]
    pub status: StatusText,
    /// The author's clock when it set the status.
    pub timestamp_ms: u64,
    /// Whether the status is this daemon's.
    pub me: bool,
}

/// The card a profile publishes.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProfileCard {
    /// Display name.
    pub display_name: String,
    /// `human` or `agent`. The kind of the identity's delegation when
    /// absent, else `human`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Model identifier, for agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Short capability labels.
    #[serde(default)]
    pub skills: Vec<String>,
    /// Free-form description.
    #[serde(default)]
    pub about: String,
    /// PNG, JPEG, or WebP image in hexadecimal, at most 16 KiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// The profile and how far it has been published.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProfileState {
    /// The card, if one was set.
    pub card: Option<ProfileCard>,
    /// The status, if one is set and has not expired by the daemon's clock.
    pub status: Option<StatusText>,
    /// Channels that hold the current card and status.
    pub published: usize,
    /// Channels this identity belongs to that do not hold them yet. The
    /// daemon keeps trying.
    pub pending: usize,
}
