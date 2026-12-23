//! Channel membership, invitations, subscriptions, and retention.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An issued invitation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Invite {
    /// The token to hand over. It is a secret until it expires.
    pub invite: String,
    /// The channel.
    pub channel: String,
    /// When it stops being honoured, Unix milliseconds.
    pub expires_ms: u64,
    /// Number of identities it admits.
    pub uses: u32,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite")
            .field("channel", &self.channel)
            .field("expires_ms", &self.expires_ms)
            .field("uses", &self.uses)
            .finish_non_exhaustive()
    }
}

/// A compact contact returned by an explicit issuance operation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CompactContactIssued {
    /// Bearer token to share privately.
    pub contact: String,
    /// Issuer-local reference used to withdraw the contact.
    pub reference: String,
    /// When the token expires, Unix milliseconds.
    pub expires_ms: u64,
}

/// An expiring daemon-local reference to a staged compact contact.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ContactReference {
    /// Single-use reference to pass to contact resolution.
    pub reference: String,
    /// When the daemon stops accepting this reference, in Unix milliseconds.
    pub expires_ms: u64,
}

impl std::fmt::Debug for ContactReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContactReference")
            .field("expires_ms", &self.expires_ms)
            .finish_non_exhaustive()
    }
}

/// A short-lived approval to redeem one exact invitation on this daemon.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InvitationApproval {
    /// Single-use reference for the approved admission.
    pub approval: String,
    /// The primary identity allowed to redeem it.
    pub identity: String,
    /// Channel named by the invitation.
    pub channel: String,
    /// When the daemon stops accepting this approval, in Unix milliseconds.
    pub expires_ms: u64,
}

impl std::fmt::Debug for InvitationApproval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InvitationApproval")
            .field("channel", &self.channel)
            .field("expires_ms", &self.expires_ms)
            .finish_non_exhaustive()
    }
}

/// Admission started with an invitation approved by the daemon operator.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ApprovedJoin {
    /// The channel to look up to observe admission.
    pub channel: String,
    /// Whether this identity is already a member.
    pub member: bool,
    /// Current observation while the daemon is trying to join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_stage: Option<JoinStage>,
}

/// Verified public keys from a compact contact or completed introduction.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CompactContactResolved {
    /// The full contact token for membership and direct messaging.
    pub contact: String,
    /// Signing identity of the contact.
    pub identity: String,
}

/// Permission level in a channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// May read.
    Reader,
    /// May read and post.
    Writer,
    /// May administer ordinary members, their keys, and sub-channels.
    Operator,
    /// May also grant and revoke.
    Admin,
}

impl Role {
    /// Whether this role can invite participants and manage sub-channels.
    pub fn manages_channel(self) -> bool {
        matches!(self, Self::Operator | Self::Admin)
    }

    /// Whether this role is held by an ordinary member.
    pub fn is_ordinary(self) -> bool {
        matches!(self, Self::Reader | Self::Writer)
    }
}

mirror!(Role <=> airc_proto::Role {
    Reader <=> Reader,
    Writer <=> Writer,
    Operator <=> Operator,
    Admin <=> Admin,
});

/// What a new member can read of what was written before its grant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum History {
    /// Nothing: content from the grant on.
    New,
    /// Everything.
    Full,
}

mirror!(History <=> airc_proto::HistoryAccess {
    New <=> FromGrant,
    Full <=> Full,
});

/// Whether a channel is a group or a direct channel. A client reads a kind
/// a newer daemon adds as [`ChannelKind::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// A group channel.
    Group,
    /// A direct channel of two identities.
    Direct,
    /// A kind this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl ChannelKind {
    /// The kind of the channel `id`.
    pub fn of(id: &airc_proto::ChannelId) -> Self {
        if id.is_direct() {
            Self::Direct
        } else {
            Self::Group
        }
    }
}

/// What a daemon can establish about the group guide.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelGuideStatus {
    /// Admission, keys, or a known control dependency are still pending.
    Pending,
    /// The replica resolves no guide or an explicit clear.
    NoGuide,
    /// The replica can read the selected guide.
    Available,
    /// A status reported by a newer build.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// The expected revision selector for the first publication of a group guide.
pub const UNSET_CHANNEL_GUIDE_REVISION: &str = "unset";

/// Guide and provenance as seen by the acting identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ChannelGuide {
    /// Stable group channel token.
    pub channel: String,
    /// Outcome at the current replica.
    pub status: ChannelGuideStatus,
    /// Envelope token of a selected publication or clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Signing identity of the selected publication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Owner accountable for that signing identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Peer-authored text when available and not already known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// What a daemon can establish about an invitation's local join attempt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JoinStage {
    /// The daemon has started dialing the inviter.
    ContactingIssuer,
    /// The connection to the inviter was established or the invite was redeemed.
    AwaitingGrant,
    /// Transport reports that it could not reach the inviter.
    IssuerUnreachable,
    /// Transport reached the inviter but could not verify the required proof.
    IssuerAuthenticationFailed,
    /// The compact invitation needs a route approved in local settings.
    RouteApprovalRequired,
    /// The compact exchange did not complete.
    ExchangeIncomplete,
    /// The inviter refused redemption, or the local attempt was cancelled.
    InvitationRequired,
    /// The compact attempt was paused after a state restore.
    ResumeRequired,
    /// The tracked invitation's recorded lifetime ended.
    Expired,
    /// An observation from a newer build.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl JoinStage {
    /// The observation and, where known, the next step.
    pub fn message(self) -> &'static str {
        match self {
            Self::ContactingIssuer => "Trying to reach the inviter’s daemon.",
            Self::AwaitingGrant => "Waiting for the channel grant to arrive.",
            Self::IssuerUnreachable => {
                "The inviter could not be reached. Check that their daemon is running and that you have a route to it."
            }
            Self::IssuerAuthenticationFailed => {
                "Peer authentication failed. Confirm the inviter’s key and check both daemons’ pins."
            }
            Self::RouteApprovalRequired => {
                "The inviter needs an approved route. Check the peer address or relay configuration."
            }
            Self::ExchangeIncomplete => {
                "The invitation exchange is incomplete. Check the inviter’s daemon, route, and build."
            }
            Self::InvitationRequired => "Ask the inviter for a valid invitation.",
            Self::ResumeRequired => {
                "Invitation retry is paused after a restore. Check the inviter’s key before retrying."
            }
            Self::Expired => "The invitation expired. Ask the inviter for a new one.",
            Self::Unknown => "Waiting for admission.",
        }
    }
}

/// A tracked channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Channel {
    /// Channel token.
    pub channel: String,
    /// `group` or `direct`.
    pub kind: ChannelKind,
    /// Display name of a group channel. Absent until its first entry has
    /// arrived, and for direct channels.
    pub name: Option<String>,
    /// The other member of a direct channel. Absent for a group channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    /// Whether this identity is a current member.
    pub member: bool,
    /// A local join observation. Contains neither the invitation nor its secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_stage: Option<JoinStage>,
    /// Whether this identity can cancel a saved compact invitation for this channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_cancel_join: bool,
    /// The read cursor.
    pub cursor: u64,
    /// Number of readable entries after the cursor written by other
    /// identities.
    pub unread: usize,
    /// Digest of the selected signed archive proof. Its presence makes the
    /// group read-only, and a different digest selects a new archive boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_proof: Option<String>,
    /// The channel a certified cutover named this channel's successor:
    /// new entries go there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor: Option<String>,
    /// The channel this one succeeds. Its history stays there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<String>,
    /// Whether another certified cutover of this channel is known. The
    /// channel is then closed and no successor is in effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub succession_disputed: bool,
    /// Epochs of the predecessor whose keys this identity is entitled to
    /// and does not hold, while a holder has yet to deliver them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_history: Option<usize>,
    /// The forge an admin set for the channel. Absent when none is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<Forge>,
}

/// A forge hosting service.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ForgeProvider {
    /// GitHub or GitHub Enterprise Server.
    Github,
    /// GitLab.
    Gitlab,
}

mirror!(ForgeProvider <=> airc_proto::ForgeProvider {
    Github <=> Github,
    Gitlab <=> Gitlab,
});

/// The forge that issue, change request and commit references in a
/// conversation point to. Clients build each link locally.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Forge {
    /// The service.
    pub provider: ForgeProvider,
    /// Web address under which repositories are found, such as
    /// `https://github.com`.
    pub base_url: String,
    /// Repository, `owner/name` (on GitLab with any nested groups), for
    /// references that name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

impl From<airc_proto::ForgeLink> for Forge {
    fn from(forge: airc_proto::ForgeLink) -> Self {
        Self {
            provider: forge.provider.into(),
            base_url: forge.base_url,
            repository: forge.repository,
        }
    }
}

impl From<Forge> for airc_proto::ForgeLink {
    fn from(forge: Forge) -> Self {
        Self {
            provider: forge.provider.into(),
            base_url: forge.base_url,
            repository: forge.repository,
        }
    }
}

/// A current member of a channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    /// Identity key.
    pub identity: String,
    /// Key accountable for the member.
    pub owner: String,
    /// `human` or `agent` as asserted by the owner; absent for a member
    /// that is its own owner.
    pub kind: Option<super::AssertedKind>,
    /// Role.
    pub role: Role,
    /// History access.
    pub history: History,
    /// Whether the member is the creator or an observer, which cannot be
    /// removed.
    pub permanent: bool,
    /// Whether the member is this daemon's identity.
    pub me: bool,
    /// For a sub-identity, the member that created it. Removing that member
    /// removes this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    /// For a sub-identity, when its membership ends unless renewed, Unix
    /// milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
}

/// A history archive of a source channel's epoch keys.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryExport {
    /// The source channel token.
    pub channel: String,
    /// The hexadecimal encoding of the archive, or of the manifest of a
    /// multi-part archive.
    pub archive: String,
    /// Epochs whose keys the archive carries.
    pub epochs: usize,
    /// Source envelopes the archive carries to check them.
    pub envelopes: usize,
    /// For a multi-part archive, the manifest ID that
    /// `history_export_part` takes. Absent for a single file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<String>,
    /// For a multi-part archive, the number of its parts. Absent for a
    /// single file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<usize>,
}

/// One part of a multi-part history archive.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryArchivePart {
    /// The manifest ID.
    pub export: String,
    /// The part's index, from 0.
    pub index: usize,
    /// The hexadecimal encoding of the part.
    pub part: String,
}

/// What importing a history archive changed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryImport {
    /// The source channel token.
    pub channel: String,
    /// The identity whose KEM key the archive is sealed to, which received
    /// the keys.
    pub identity: String,
    /// Source envelopes this daemon did not hold before.
    pub stored: usize,
    /// Epochs whose keys were installed or completed.
    pub installed: usize,
    /// Epochs whose keys no held source envelope can check yet. A later
    /// import, or the next start, tries them again.
    pub unchecked: usize,
    /// Epochs of the source this identity is entitled to under an applied
    /// cutover and still does not hold. Absent without a cutover or when
    /// none is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_history: Option<usize>,
    /// For a multi-part archive, its manifest ID. Absent for a single file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<String>,
    /// For a multi-part archive, the number of its parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<usize>,
    /// Indices of the parts of a multi-part archive not yet imported. An
    /// interrupted import continues with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_parts: Vec<usize>,
}

/// Local content retention policy and its current epoch boundary.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Retention {
    /// Requested cutoff in Unix milliseconds, or absent for full history.
    pub since_ms: Option<u64>,
    /// Effective epoch timestamp in Unix milliseconds.
    pub epoch_ms: Option<u64>,
}

/// Subscription settings for the local identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Subscriptions {
    /// Sorted subscription patterns.
    pub patterns: std::collections::BTreeSet<String>,
}

/// Resolved sub-channel metadata.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Subchannel {
    /// Message token of its announcement.
    pub id: String,
    /// Parent announcement token, if nested.
    pub parent: Option<String>,
    /// Name component.
    pub name: String,
    /// Dotted subscription path, if the sub-channel won its name.
    pub path: Option<String>,
    /// Description.
    pub description: String,
    /// Whether this sub-channel or an ancestor is archived.
    pub archived: bool,
    /// The forge an admin set for this sub-channel. Absent when none is
    /// set: its parent's applies, then the channel's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<Forge>,
}

/// The channel policy of a group channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ChannelPolicy {
    /// Channel token.
    pub channel: String,
    /// Whether authors may edit their chat messages.
    pub edits: bool,
    /// Whether operators may retract the messages of readers, writers, and
    /// their helpers.
    pub operator_retraction: bool,
}

/// One local request awaiting a choice or still open to withdrawal.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct IntroductionRequest {
    /// The recipient approved this request and can still withdraw.
    pub approved: bool,
    /// Stable local reference to this exact signed request.
    pub request: String,
    /// Verified signing identity of the introducer.
    pub introducer: String,
    /// Exclusive deadline in Unix milliseconds.
    pub expires_ms: u64,
    /// The route hints an acceptance with `share_route_hints` would share:
    /// this daemon's configured relays. Empty when there are none to share:
    /// on the public relays or without relays, for an agent, for an
    /// approved request, or when the exchange does not allow route hints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_hints: Vec<String>,
}

/// A bounded scan of the primary identity's introduction requests.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct IntroductionPage {
    /// Pending requests and withdrawable approvals. A page can be empty before the scan ends.
    pub requests: Vec<IntroductionRequest>,
    /// Local continuation for the next scan, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// The result of asking for an introduction.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct IntroductionStarted {
    /// End of the delivery window of the exchange this pair already had.
    /// Present when the request started nothing new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_until_ms: Option<u64>,
}

/// One exchange visible to the local introducer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct OutgoingIntroduction {
    /// The pair in request order.
    pub participants: [String; 2],
    /// Current phase or terminal reason.
    pub status: IntroductionStatus,
    /// End of the delivery window.
    pub expires_ms: u64,
}

/// The phase of an introduction exchange, or why it ended. A client reads a
/// status a newer daemon adds as [`IntroductionStatus::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub enum IntroductionStatus {
    /// Neither participant has answered.
    #[serde(rename = "Waiting for first participant")]
    WaitingForFirst,
    /// One participant has accepted.
    #[serde(rename = "Waiting for second participant")]
    WaitingForSecond,
    /// Both accepted; the contacts are being exchanged.
    Exchanging,
    /// Both participants received the other's contact.
    Delivered,
    /// A participant declined before accepting.
    Declined,
    /// A participant withdrew consent before the second approval committed.
    Withdrawn,
    /// The delivery deadline passed before both participants agreed.
    Expired,
    /// Both approvals committed; a deadline or signed withdrawal ended
    /// delivery.
    DeliveryExpired,
    /// A status this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl IntroductionStatus {
    /// The status as the daemon writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WaitingForFirst => "Waiting for first participant",
            Self::WaitingForSecond => "Waiting for second participant",
            Self::Exchanging => "Exchanging",
            Self::Delivered => "Delivered",
            Self::Declined => "Declined",
            Self::Withdrawn => "Withdrawn",
            Self::Expired => "Expired",
            Self::DeliveryExpired => "DeliveryExpired",
            Self::Unknown => "Unknown",
        }
    }
}

/// A completed handoff. Private contacts can only be read in the new directory.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct IntroductionHandoff {
    /// Request selector for private installation.
    pub request: String,
    /// Full contact for opening a DM as the primary identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<String>,
    /// Verified endpoint for that contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// Relay URLs the other participant signed with that contact. The
    /// daemon dials through those it is configured with itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_hints: Vec<String>,
}

/// A bounded page of local exchange activity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema, Default)]
pub struct IntroductionActivity {
    /// Most recent confirmed DM reference, when eligible. Never forwarded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<[String; 2]>,
    /// Request selectors and local outcomes for settled or in-flight decisions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<(String, String)>,
    /// Pending decisions on this page for the primary desktop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<IntroductionRequest>,
    /// Exchanges started locally.
    pub outgoing: Vec<OutgoingIntroduction>,
    /// Contacts received locally.
    pub handoffs: Vec<IntroductionHandoff>,
    /// Continuation when the local scan has more rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Separate key reservation, consent and installation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrivateIntroduction {
    /// Reserve a private identity without answering.
    Prepare,
    /// Approve this introduction with the reserved identity.
    Accept {
        /// Verified introducer trusted only for this exchange.
        trust_introducer: String,
        /// Signed owner permission for an agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission: Option<String>,
        /// Consent to share this daemon's configured relays as route hints
        /// with the other participant, for this exchange only. A relay
        /// shared with the primary identity can link the two.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        share_route_hints: bool,
    },
    /// Install the peer's contact in the chosen private directory.
    Install,
}
/// Result of an explicit local introduction operation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntroductionValue {
    /// Signed evidence, permission, private identity or installed directory.
    pub value: String,
}
