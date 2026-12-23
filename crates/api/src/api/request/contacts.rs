//! Arguments of the invitation, introduction, and contact operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::ChannelInvite`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelInvite {
    /// The channel.
    pub channel: String,
    /// Role to give: reader or writer.
    pub role: Role,
    /// History access to give.
    pub history: History,
    /// Lifetime in milliseconds.
    pub ttl_ms: u64,
    /// Number of identities admitted.
    pub uses: u32,
    /// Whether the token carries the inviter's advertised name. Builds
    /// before advertised names refuse a token that carries one. True
    /// when absent.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub name: bool,
}

/// The arguments of [`Request::ChannelInviteCompact`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelInviteCompact {
    /// The channel.
    pub channel: String,
    /// Role to give.
    pub role: Role,
    /// History access to give.
    pub history: History,
    /// Lifetime in milliseconds.
    pub ttl_ms: u64,
    /// Number of identities admitted.
    pub uses: u32,
}

/// The arguments of [`Request::IntroductionStart`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionStart {
    /// Full identity to ask first.
    pub first: String,
    /// Full identity to ask second.
    pub second: String,
}

/// The arguments of [`Request::IntroductionSuppress`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionSuppress {
    /// Mentioned participant.
    pub first: String,
    /// Other DM participant.
    pub second: String,
}

/// The arguments of [`Request::IntroductionActivity`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionActivity {
    /// Opaque continuation from a previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// The arguments of [`Request::IntroductionRequests`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionRequests {
    /// Local continuation returned by the previous page.
    pub after: Option<String>,
}

/// The arguments of [`Request::IntroductionEvidence`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionEvidence {
    /// Local reference to the exact request.
    pub request: String,
}

/// The arguments of [`Request::IntroductionPermit`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionPermit {
    /// Signed request from the agent.
    pub evidence: String,
    /// Agent's full signing identity.
    pub agent: String,
    /// Selected contact's signing identity.
    pub contact: String,
    /// Verified introducer for this exchange.
    pub trust_introducer: String,
}

/// The arguments of [`Request::IntroductionPrivate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionPrivate {
    /// Local reference to the exact request.
    pub request: String,
    /// Absolute path of the owner-only private root.
    pub root: String,
    /// Separate passphrase supplied on the local socket only.
    pub passphrase: String,
    /// Explicit operation.
    pub action: PrivateIntroduction,
}

/// The arguments of [`Request::IntroductionAccept`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionAccept {
    /// Local reference to the exact request.
    pub request: String,
    /// Verified signing identity trusted to confirm the opposite contact for this exchange.
    pub trust_introducer: String,
    /// Signed owner permission for an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// Consent to share this daemon's configured relays as route hints with
    /// the other participant, for this exchange only. Absent means no
    /// consent. Refused for an agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_route_hints: bool,
}

/// The arguments of [`Request::IntroductionDecline`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionDecline {
    /// Local reference to the exact request.
    pub request: String,
}

/// The arguments of [`Request::IntroductionDismiss`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionDismiss {
    /// Local reference to the exact request.
    pub request: String,
}

/// The arguments of [`Request::IntroductionBlock`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IntroductionBlock {
    /// Local reference to the exact request.
    pub request: String,
}

/// The arguments of [`Request::ContactIssue`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContactIssue {
    /// Lifetime in milliseconds.
    pub ttl_ms: u64,
}

/// The arguments of [`Request::ContactResolve`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContactResolve {
    /// The compact contact token, supplied by the operator.
    pub token: String,
}

/// The arguments of [`Request::ContactStage`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContactStage {
    /// The compact contact token, supplied by the operator.
    pub token: String,
}

/// The arguments of [`Request::ContactResolveReference`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContactResolveReference {
    /// Single-use reference returned by `contact_stage`.
    pub reference: String,
}

/// The arguments of [`Request::ContactWithdraw`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ContactWithdraw {
    /// The reference returned when the contact was issued.
    pub reference: String,
}

/// The arguments of [`Request::ChannelJoinResume`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelJoinResume {
    /// Channel with a pending compact invitation.
    pub channel: String,
}

/// The arguments of [`Request::ChannelJoinCancel`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelJoinCancel {
    /// Channel with a pending compact invitation.
    pub channel: String,
}
