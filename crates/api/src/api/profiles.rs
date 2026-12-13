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

/// `human` or `agent`, as an owner asserts for an identity in a result. A
/// client reads a kind a newer daemon adds as [`AssertedKind::Unknown`];
/// a request names a [`Kind`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssertedKind {
    /// A person.
    Human,
    /// A program acting for its owner.
    Agent,
    /// A kind this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl AssertedKind {
    /// The kind as the daemon writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
            Self::Unknown => "unknown",
        }
    }
}

impl From<airc_proto::ParticipantKind> for AssertedKind {
    fn from(kind: airc_proto::ParticipantKind) -> Self {
        match kind {
            airc_proto::ParticipantKind::Human => Self::Human,
            airc_proto::ParticipantKind::Agent => Self::Agent,
        }
    }
}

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

/// A participant as the group channels this identity is a member of show
/// it, with the direct channel this identity tracks with it. Display names,
/// cards, and statuses are claims of their authors.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Participant {
    /// The identity key.
    pub identity: String,
    /// Whether this is the acting identity.
    pub me: bool,
    /// The card with the latest timestamp among the shared channels.
    pub card: Option<Card>,
    /// The channel `card` was read from, which serves its avatar.
    pub card_channel: Option<String>,
    /// The latest status among the shared channels; absent when it is
    /// cleared, expired, or was never set.
    pub status: Option<StatusText>,
    /// Key accountable for the participant, as a membership records it,
    /// else as its card states. The identity itself when neither does.
    pub owner: ParticipantLink,
    /// `human` or `agent` as the owner's delegation states, from the first
    /// shared channel whose membership records one.
    pub kind: Option<AssertedKind>,
    /// For a sub-identity, the member that issued it.
    pub issuer: Option<ParticipantLink>,
    /// For a sub-identity, when its membership ends unless renewed, Unix
    /// milliseconds.
    pub expires_ms: Option<u64>,
    /// The shared channels where the participant is a member or has a
    /// card, in the order of `channel_list`.
    pub channels: Vec<ParticipantChannel>,
    /// The sub-identities the participant issued, in the shared channels,
    /// in the order of `channel_list` and then of `channel_members`.
    pub subs: Vec<ParticipantSub>,
    /// The direct channel with the participant, when this identity tracks
    /// one and is its member.
    pub direct: Option<String>,
}

/// An identity a [`Participant`] names.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantLink {
    /// The identity key.
    pub identity: String,
    /// Display name of its card with the latest timestamp among the shared
    /// channels.
    pub name: Option<String>,
    /// Whether it is a member of, or has a card in, a shared channel.
    pub shared: bool,
}

/// A shared channel of a [`Participant`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantChannel {
    /// Channel token.
    pub channel: String,
    /// Display name of the channel.
    pub name: Option<String>,
    /// The participant's membership; absent for a former member, whose card
    /// the channel still holds.
    pub member: Option<ParticipantMembership>,
}

/// A participant's membership of one channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantMembership {
    /// Role.
    pub role: super::Role,
    /// History access.
    pub history: super::History,
    /// Whether the member is the creator or an observer, which cannot be
    /// removed.
    pub permanent: bool,
}

/// A sub-identity a [`Participant`] issued, in one shared channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantSub {
    /// The sub-identity's key.
    pub identity: String,
    /// Display name of its card with the latest timestamp among the shared
    /// channels.
    pub name: Option<String>,
    /// Channel token.
    pub channel: String,
    /// Display name of the channel.
    pub channel_name: Option<String>,
    /// When its membership ends unless renewed, Unix milliseconds.
    pub expires_ms: Option<u64>,
}
