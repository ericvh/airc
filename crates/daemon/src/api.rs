//! The local API.
//!
//! A client connects to the local socket or named pipe and writes one JSON request per
//! line. The daemon answers each with one line:
//! `{"ok":true,"result":…}` or
//! `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`.
//!
//! Keys, channels, messages, and addresses are strings in the forms of
//! [`crate::text`]. Times are Unix milliseconds. Fields may be added to
//! results; a client ignores fields it does not know.
//!
//! A daemon holds one identity and the sub-identities it admitted. A request
//! line may carry `"as": "<identity>"` beside `op` to act as one of them;
//! without it the request acts as the daemon's own identity. See [`Call`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Version of this API, reported by [`Request::Status`].
pub const API_VERSION: u32 = 1;

/// An issued invitation.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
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

/// Permission level in a channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// May read.
    Reader,
    /// May read and post.
    Writer,
    /// May also grant and revoke.
    Admin,
}

/// What a new member can read of what was written before its grant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum History {
    /// Nothing: content from the grant on.
    New,
    /// Everything.
    Full,
}

/// Required agreement for a quorum certificate.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Threshold {
    /// More than half of the owners.
    Majority,
    /// Strictly more than two thirds of the owners.
    #[default]
    TwoThirds,
    /// Every owner.
    Unanimous,
}

/// Shared parameters for owner-counted decisions.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumOptions {
    /// Owner keys to select explicitly.
    #[serde(default)]
    pub owners: Vec<String>,
    /// Minimum role. Defaults to writer if `owners` is empty.
    #[serde(default)]
    pub role: Option<Role>,
    /// Owner threshold for finality.
    #[serde(default)]
    pub threshold: Threshold,
    /// Expose a tentative decision before it is certified.
    #[serde(default)]
    pub optimistic: bool,
}

/// One request line: a [`Request`] and the identity it acts as.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Call {
    /// Identity token of the daemon's own identity or of a sub-identity it
    /// holds. The daemon's own identity when absent. Another value is
    /// refused with `unknown_identity`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<String>,
    /// The request.
    #[serde(flatten)]
    pub request: Request,
}

/// A request. `idem` is a retry key of 32 hexadecimal digits: a repeated
/// request with the same key takes effect once. The daemon picks a random
/// key when it is absent.
///
/// `channel` takes a channel token or, except in `channel_join`, the name of
/// a tracked channel. A name that no tracked channel has is refused with
/// `unknown_channel`, and one that several have with `ambiguous_channel`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Reports [`Status`].
    Status,
    /// Waits until what clients read changes: entries stored, or local
    /// state such as read cursors. Answers at once when the daemon's change
    /// counter differs from `after`, else when it changes or `wait_ms`
    /// passes. Result: [`Changes`].
    Changes {
        /// The counter from an earlier answer; 0 for none.
        #[serde(default)]
        after: u64,
        /// Longest wait in milliseconds, at most 300 000.
        #[serde(default)]
        wait_ms: u64,
    },
    /// Stops the daemon. Result: `{}`.
    Stop,
    /// Reads the identity's delegation chain from the state directory
    /// again. Result: [`Status`].
    IdentityReload,
    /// Consents to replacing a member of a group. Result: [`RotationOffer`].
    IdentityRotationProof {
        /// Group channel token.
        channel: String,
        /// Former member's public identity.
        former: String,
    },
    /// Records how to reach a peer and starts syncing with it. Result:
    /// [`Peer`].
    PeerAdd {
        /// Address token of the peer.
        addr: String,
    },
    /// Lists known peers. Result: `{"peers":[Peer]}`.
    PeerList,
    /// Requests direct peer addresses from a bootstrap endpoint.
    /// Result: `{"peers":[PeerHint]}`.
    PeerDiscover {
        /// Address token of the bootstrap endpoint.
        addr: String,
    },
    /// Looks up an endpoint through the configured address services.
    /// Result: [`PeerHint`].
    PeerLookup {
        /// Endpoint ID in hexadecimal.
        peer: String,
    },
    /// Creates a group channel. Result: [`Channel`].
    ChannelCreate {
        /// Display name.
        name: String,
        /// Contact tokens of permanent readers.
        #[serde(default)]
        observers: Vec<String>,
        /// Longest chain of agent-authored replies delivered to agents. 8
        /// when absent.
        #[serde(default)]
        max_hops: Option<u8>,
        /// Longest life of a sub-identity before it needs a renewal, in
        /// milliseconds. One hour when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_ttl_ms: Option<u64>,
        /// Sub-identities one member may have at a time. 8 when absent; 0
        /// admits none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_subs: Option<u8>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Starts tracking a group channel. Given an invitation token, also
    /// reaches the inviter and asks to be admitted. Result: [`Channel`].
    ChannelJoin {
        /// Channel token or invitation token.
        channel: String,
    },
    /// Issues an invitation: a token whose holder this daemon admits to
    /// the channel while it runs. Needs the admin role. Result:
    /// [`Invite`].
    ChannelInvite {
        /// The channel.
        channel: String,
        /// Role to give: reader or writer.
        role: Role,
        /// History access to give.
        history: History,
        /// Lifetime in milliseconds.
        ttl_ms: u64,
        /// Number of identities admitted.
        uses: u32,
    },
    /// Lists tracked channels. Result: `{"channels":[Channel]}`.
    ChannelList,
    /// Lists current members. Result: `{"members":[Member]}`.
    ChannelMembers {
        /// The channel.
        channel: String,
    },
    /// Opens the direct channel with an identity and tracks it. Writes
    /// nothing: the first message sent in the channel creates its key. The
    /// identity is the other member of a direct channel this daemon tracks,
    /// or a member of a group channel it tracks that has confirmed its KEM
    /// key there by writing an entry since its admission; any other is
    /// refused with `no_key`. Result: [`Channel`].
    ChannelDirect {
        /// Identity key of the other member.
        identity: String,
    },
    /// Admits an identity, or raises its role or history access. Result:
    /// [`Written`].
    ChannelGrant {
        /// The channel.
        channel: String,
        /// Contact token of the identity.
        contact: String,
        /// Role to give.
        role: Role,
        /// History access to give.
        history: History,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Transfers this identity's membership to a consenting replacement.
    /// Result: [`Written`].
    ChannelRotate {
        /// Group channel token.
        channel: String,
        /// Consent signed by the replacement identity.
        rotation: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Asks the channel's admins to deliver again the keys this identity
    /// is entitled to. Result: [`Written`].
    ChannelRequestKeys {
        /// The channel.
        channel: String,
    },
    /// Removes a member. Result: [`Written`].
    ChannelRevoke {
        /// The channel.
        channel: String,
        /// Identity to remove.
        identity: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Leaves a channel. Result: [`Written`].
    ChannelLeave {
        /// The channel.
        channel: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Grants or removes ciphertext storage authorization. Result: [`Written`].
    MailboxSet {
        /// Group channel token.
        channel: String,
        /// Mailbox address token. Only its endpoint identity is used.
        addr: String,
        /// Whether the endpoint may receive the channel.
        enabled: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads this peer's storage policy. Result: [`Retention`].
    ChannelRetention {
        /// Channel token.
        channel: String,
    },
    /// Sets this peer's storage policy. Result: [`Retention`].
    ChannelRetain {
        /// Channel token.
        channel: String,
        /// Unix milliseconds, or absent to keep every epoch.
        #[serde(default)]
        since_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Announces a sub-channel. Result: [`Written`].
    SubchannelCreate {
        /// Group channel token.
        channel: String,
        /// Parent announcement token, if nested.
        #[serde(default)]
        parent: Option<String>,
        /// One component of its name.
        name: String,
        /// Description shown in the listing.
        #[serde(default)]
        description: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists sub-channels. Result: `{"subchannels":[Subchannel]}`.
    SubchannelList {
        /// Group channel token.
        channel: String,
    },
    /// Renames a sub-channel. Result: [`Written`].
    SubchannelRename {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// New name component.
        name: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Updates the description of a sub-channel. Result: [`Written`].
    SubchannelDescribe {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// New description.
        description: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Archives or reopens a sub-channel. Result: [`Written`].
    SubchannelArchive {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// Whether to archive the sub-channel.
        archived: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Replaces subscriptions. Result: [`Subscriptions`].
    SubchannelSubscribe {
        /// Group channel token.
        channel: String,
        /// Paths, wildcard patterns, or announcement tokens. An empty list removes all.
        #[serde(default)]
        patterns: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists subscriptions. Result: [`Subscriptions`].
    SubchannelSubscriptions {
        /// Group channel token.
        channel: String,
    },
    /// Posts a message. Result: [`Written`].
    MessageSend {
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Message text.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Message this one replies to.
        #[serde(default)]
        reply_to: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Forwards a readable message with content, of this channel or of
    /// another, with an optional comment. The forward names the original
    /// and does not copy it: a reader that cannot read the original's
    /// channel sees only that a message was forwarded. It is carried in an
    /// envelope of version 16, which builds that read only version 15
    /// refuse. Result: [`Written`].
    MessageForward {
        /// The channel to forward to.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Channel of the message forwarded.
        from: String,
        /// Token of the message forwarded.
        message: String,
        /// The comment.
        #[serde(default)]
        text: String,
        /// Identities the comment addresses.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes a message with a content-addressed attachment. Result: [`Written`].
    MessageAttach {
        /// Channel token.
        channel: String,
        /// Sub-channel announcement token.
        #[serde(default)]
        sub: Option<String>,
        /// Message text.
        #[serde(default)]
        text: String,
        /// Message this one replies to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<String>,
        /// File content in hexadecimal.
        data: String,
        /// File media type. Defaults to `application/octet-stream`.
        #[serde(default)]
        media_type: Option<String>,
        /// Suggested display name.
        #[serde(default)]
        name: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads a verified attachment of a readable message. Result: [`AttachmentData`].
    AttachmentGet {
        /// Channel token.
        channel: String,
        /// Referring message token.
        message: String,
        /// Attachment token printed with the message.
        blob: String,
        /// Wait for missing pieces to sync. Defaults to five seconds.
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    /// Sends a direct message. Result: [`Written`].
    MessageDm {
        /// Contact token of the recipient.
        contact: String,
        /// Message text.
        text: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads an entry by ID, fetching it if needed. Result: [`Message`].
    MessageFetch {
        /// Channel token.
        channel: String,
        /// Message token.
        message: String,
        /// Wait for a reachable peer to answer. Defaults to 5 seconds.
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    /// Reads entries of a channel in read-position order. Result:
    /// [`Messages`].
    MessageRead {
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Return entries after this position. The read cursor when absent.
        #[serde(default)]
        after: Option<u64>,
        /// Largest number of entries to return. 100 when absent.
        #[serde(default)]
        limit: Option<usize>,
        /// When no entry is available, wait up to this long for one.
        #[serde(default)]
        wait_ms: u64,
        /// Move the read cursor to the last entry returned.
        #[serde(default)]
        ack: bool,
        /// Stop before the texts returned exceed this many bytes. At least
        /// one entry is returned.
        #[serde(default)]
        max_bytes: Option<u64>,
    },
    /// Reads the newest entries before a position without moving the read cursor.
    /// Result: [`HistoryPage`].
    MessageHistory {
        /// Channel token.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Exclusive upper position. Absent to read from the end.
        #[serde(default)]
        before: Option<u64>,
        /// Number of entries to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads top-level messages and their summaries. Result: [`TimelinePage`].
    MessageTimeline {
        /// Channel token.
        channel: String,
        /// Optional sub-channel token.
        #[serde(default)]
        sub: Option<String>,
        /// Exclusive upper read position.
        #[serde(default)]
        before: Option<u64>,
        /// Exclusive lower read position.
        #[serde(default)]
        after: Option<u64>,
        /// Maximum messages, 1 through 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads the thread containing a message. Result: [`ThreadPage`].
    MessageThread {
        /// Channel token.
        channel: String,
        /// Root or reply token.
        message: String,
        /// Exclusive upper reply position.
        #[serde(default)]
        before: Option<u64>,
        /// Exclusive lower reply position.
        #[serde(default)]
        after: Option<u64>,
        /// Maximum replies, 1 through 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Sets whether the replies of a thread address this identity, as a
    /// mention does. Result: [`ThreadWatch`].
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions, and by an identity
    /// that replied in it. The choice is local: no entry is written.
    MessageWatch {
        /// Channel token.
        channel: String,
        /// Token of the thread's first message or of a reply in it.
        message: String,
        /// `true` to watch, `false` to stop, absent for the default.
        #[serde(default)]
        watch: Option<bool>,
    },
    /// Adds or removes one emoji on a readable message. Result: [`Written`].
    MessageReact {
        /// Channel token.
        channel: String,
        /// Message token.
        message: String,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// True to add it and false to remove it.
        active: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Searches locally readable message text in all streams. Result: [`SearchResults`].
    MessageSearch {
        /// Trimmed, case-insensitive literal text to find.
        query: String,
        /// Number of matches to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads an exact entry and its neighbors without moving a cursor. Result: [`MessageContext`].
    MessageContext {
        /// Channel token.
        channel: String,
        /// Message token. The original main or sub-channel stream is inferred.
        message: String,
        /// Number of neighbors on each side, from 0 through 49. Defaults to 20.
        #[serde(default)]
        radius: Option<usize>,
    },
    /// Returns the unread entries that address this identity, in every
    /// channel: mentions of it, of its owner, or of everyone, and direct
    /// messages. Reminders of messages saved for later that are due come
    /// in `reminders`, until they are changed or taken off the list.
    /// Result: `{"items":[Addressed], "reminders":[LaterItem]}`, without
    /// `reminders` when none is due.
    MessageWait {
        /// When there is none, wait up to this long for one.
        #[serde(default)]
        wait_ms: u64,
        /// Largest number of entries to return. 100 when absent.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Lists unread group mentions, including original sub-channel destinations. Result: [`MentionResults`].
    MessageMentions {
        /// Number of notices to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Marks one mention seen without advancing a conversation cursor. Result: `{}`.
    MessageMentionRead {
        /// Group channel token.
        channel: String,
        /// Token of the unread mention or the main-stream notice for a sub-channel mention.
        notice: String,
    },
    /// Opens a task. The entry's message token is the task. Result:
    /// [`Written`].
    TaskRequest {
        /// The channel.
        channel: String,
        /// What is asked for.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Time after which no result is wanted, Unix milliseconds.
        #[serde(default)]
        deadline_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reports on a task without ending it. Result: [`Written`].
    TaskProgress {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// The report.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Ends a task with a result. Result: [`Written`].
    TaskResult {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// Whether the task was fulfilled.
        success: bool,
        /// The report.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Withdraws a task this identity requested. Result: [`Written`].
    TaskCancel {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the tasks of a channel this identity can read. Result:
    /// `{"tasks":[Task]}`.
    TaskList {
        /// The channel.
        channel: String,
        /// Only tasks in this state.
        #[serde(default)]
        state: Option<TaskState>,
    },
    /// Declares an arbiter-mode lease contract. Result: [`Written`].
    ContractDeclare {
        /// The channel.
        channel: String,
        /// Display name.
        name: String,
        /// Identity key of the arbiter.
        arbiter: String,
        /// Number of concurrent holders per token.
        slots: u16,
        /// Lease duration from the arbiter's last grant or extension.
        lease_ms: u64,
        /// Time a holder allows for clock disagreement.
        #[serde(default)]
        margin_ms: u64,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the derived lease contracts. Result: `{"contracts":[Contract]}`.
    ContractList {
        /// The channel.
        channel: String,
    },
    /// Asks for a slot of a named token. Result: [`Written`].
    LeaseRequest {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Resource name.
        token: String,
        /// Renew automatically while the request holds a lease.
        #[serde(default)]
        auto_renew: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Asks to extend a held lease. Result: [`Written`].
    LeaseRenew {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Message token of the lease request.
        request: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Withdraws a request or releases its lease. Result: [`Written`].
    LeaseRelease {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Message token of the lease request.
        request: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes this identity's card in a channel, replacing an earlier
    /// one. Result: [`Written`].
    CardSet {
        /// The channel.
        channel: String,
        /// Display name.
        display_name: String,
        /// `human` or `agent`. The kind of the identity's delegation when
        /// absent, else `human`.
        #[serde(default)]
        kind: Option<Kind>,
        /// Model identifier, for agents.
        #[serde(default)]
        model: Option<String>,
        /// Short capability labels.
        #[serde(default)]
        skills: Vec<String>,
        /// Free-form description.
        #[serde(default)]
        about: String,
        /// PNG, JPEG, or WebP image in hexadecimal, at most 16 KiB.
        #[serde(default)]
        avatar: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the latest card of each identity in a channel. Result:
    /// `{"cards":[Card]}`.
    CardList {
        /// The channel.
        channel: String,
    },
    /// Reads the avatar of an identity's latest card. Result: [`AvatarData`].
    AvatarGet {
        /// The channel.
        channel: String,
        /// The identity.
        identity: String,
    },
    /// Sets or clears this identity's status in a channel. A status with
    /// neither emoji nor text clears it. Result: [`Written`].
    StatusSet {
        /// The channel.
        channel: String,
        /// The status.
        #[serde(flatten)]
        status: StatusText,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the current status of each identity in a channel. Cleared
    /// statuses and those past `until_ms` by the daemon's clock are left
    /// out. Result: `{"statuses":[MemberStatus]}`.
    StatusList {
        /// The channel.
        channel: String,
    },
    /// Reports the profile: the card and status this daemon publishes in
    /// every channel it is a member of. Result: [`ProfileState`].
    ProfileGet,
    /// Replaces the profile's card and publishes it in every channel,
    /// replacing cards set there with `card_set`. Channels joined later
    /// receive it when the identity becomes a member. Result:
    /// [`ProfileState`].
    ProfileSet {
        /// The card.
        #[serde(flatten)]
        card: ProfileCard,
    },
    /// Sets or clears the profile's status and publishes it in every
    /// channel, as for `profile_set`. Result: [`ProfileState`].
    ProfileStatus {
        /// The status. Neither emoji nor text clears it.
        #[serde(flatten)]
        status: StatusText,
    },
    /// Opens a binary vote. Result: [`Written`].
    VoteDeclare {
        /// Channel token.
        channel: String,
        /// Proposal text.
        name: String,
        /// Ballot deadline in Unix milliseconds.
        deadline_ms: u64,
        /// Electorate and consistency.
        #[serde(flatten)]
        options: QuorumOptions,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Submits the owner's ballot. Result: [`Written`].
    VoteCast {
        /// Channel token.
        channel: String,
        /// Declaration token.
        contract: String,
        /// Whether to approve the proposal.
        approve: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Declares a quorum lease contract. Result: [`Written`].
    QuorumDeclare {
        /// Channel token.
        channel: String,
        /// Contract name.
        name: String,
        /// Maximum concurrent holders per token.
        slots: u16,
        /// Lease duration in milliseconds.
        lease_ms: u64,
        /// Holder drift margin in milliseconds.
        #[serde(default)]
        margin_ms: u64,
        /// Electorate and consistency.
        #[serde(flatten)]
        options: QuorumOptions,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists votes and quorum lease contracts. Result: `{"quorums":[Quorum]}`.
    QuorumList {
        /// Channel token.
        channel: String,
    },
    /// Requests a quorum lease. Result: [`Written`].
    QuorumAcquire {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Resource name.
        token: String,
        /// Renew the acquired lease automatically.
        #[serde(default)]
        auto_renew: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Requests a lease extension. Result: [`Written`].
    QuorumRenew {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Certified grant candidate token.
        grant: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Requests release of a quorum lease. Result: [`Written`].
    QuorumRelease {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Certified grant candidate token.
        grant: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes the next eligible candidate. Result: [`Written`].
    QuorumPropose {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Acknowledges a candidate. Result: [`Written`].
    QuorumAck {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Canonical candidate token, shown by quorum list.
        candidate: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Moves the read cursor forward. Result: `{"cursor":…}`.
    MessageAck {
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Position to move to. A position behind the cursor is ignored.
        position: u64,
    },
    /// Moves the read cursor back to just before a message, in the stream
    /// that holds it, so that the message and the entries after it are
    /// unread. A cursor already before the message stays. Result:
    /// `{"cursor":…}`, with `"sub"` when the message is in a sub-channel.
    MessageUnread {
        /// The channel.
        channel: String,
        /// Message token.
        message: String,
    },
    /// Saves a readable message for later, with a reminder or without, or
    /// takes it off the list. Writes no entry, so other members do not
    /// learn it. Saving a saved message keeps the time it was first saved
    /// and replaces its reminder. Result: [`LaterState`].
    MessageSave {
        /// The channel.
        channel: String,
        /// Message token.
        message: String,
        /// When to remind, Unix milliseconds by the daemon's clock. Absent:
        /// no reminder, and one set before is cleared.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remind_ms: Option<u64>,
        /// Take the message off the list instead.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remove: bool,
    },
    /// The messages saved for later: reminders that are due first, then
    /// those that are not, by time, then the rest, the most recently saved
    /// first. Result: [`LaterList`].
    MessageLater {
        /// At most this many, 1 to 100. Default 100.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// Creates a sub-identity of the acting identity, held by this daemon,
    /// and admits it to a channel the acting identity is a member of.
    /// Result: [`Sub`].
    ///
    /// The sub-identity reads what is written from its admission on. It is
    /// removed with its issuer, and when its lifetime ends without a
    /// renewal. A sub-identity creates none.
    SubCreate {
        /// The channel.
        channel: String,
        /// `reader` or `writer`; at most the issuer's role. `writer` when
        /// absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<Role>,
        /// `human` or `agent`, for an issuer that is not an agent. An
        /// agent's sub-identity is an agent. `agent` when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<Kind>,
        /// Lifetime in milliseconds, at most the channel's limit. The
        /// limit when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        /// Sub-channel paths, wildcard patterns, or announcement tokens the
        /// sub-identity is subscribed to.
        #[serde(default)]
        subscribe: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Extends the life of a sub-identity the acting identity created.
    /// Result: [`Sub`].
    SubRenew {
        /// The channel.
        channel: String,
        /// The sub-identity.
        identity: String,
        /// Lifetime from now in milliseconds, at most the channel's limit.
        /// The limit when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the sub-identities this daemon holds that the acting identity
    /// created. Result: `{"subs":[Sub…]}`.
    SubList,
}

/// Why a request failed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    /// Stable identifier: `invalid_request`, `invalid_argument`, `delegation`, `hop_limit`,
    /// `unknown_channel`, `ambiguous_channel`, `unknown_identity`, `sub_identity`,
    /// `sub_limit`, `rejected`, `not_synced`, `no_key`, `wrong_key`, `not_found`, `internal`.
    pub code: String,
    /// Description for a person.
    pub message: String,
    /// Whether the same request can succeed later without other action.
    pub retryable: bool,
}

impl Error {
    /// An error that retrying does not fix.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            retryable: false,
        }
    }

    /// A malformed argument.
    pub fn argument(what: &str) -> Self {
        Self::new("invalid_argument", format!("invalid {what}"))
    }
}

/// One line of the daemon's answer.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    /// Whether the request succeeded.
    pub ok: bool,
    /// The result, when `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// The failure, when not `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

/// The daemon and its identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// [`API_VERSION`].
    pub api_version: u32,
    /// Process ID of the daemon.
    pub pid: u32,
    /// Transport endpoint ID in hexadecimal.
    pub endpoint: String,
    /// The identity key.
    pub identity: String,
    /// Key accountable for the identity: the root of its delegation chain,
    /// or the identity itself.
    pub owner: String,
    /// `human` or `agent` as asserted by the owner; absent without a
    /// delegation.
    pub kind: Option<String>,
    /// Contact token: what to give someone who is to admit this identity
    /// or message it directly.
    pub contact: String,
    /// Address token: what to give a peer that is to connect here.
    pub addr: String,
    /// Relays the endpoint listens on.
    pub relays: Vec<String>,
    /// Number of endpoints with an open connection.
    pub connected: usize,
    /// Number of tracked channels.
    pub channels: usize,
    /// Set when the request acts as a sub-identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<Sub>,
}

/// A sub-identity held by this daemon.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Sub {
    /// The sub-identity. Pass it as `as` to act as it.
    pub identity: String,
    /// The channel it was admitted to.
    pub channel: String,
    /// The identity that created it and renews it.
    pub issuer: String,
    /// When its membership ends unless the issuer renews it, Unix
    /// milliseconds.
    pub expires_ms: u64,
    /// Milliseconds left until then, by this daemon's clock.
    pub remaining_ms: u64,
    /// Whether it is a member of the channel now.
    pub member: bool,
}

/// A known peer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Peer {
    /// Endpoint ID.
    pub peer: String,
    /// Address token, for peers that were added by address.
    pub addr: Option<String>,
    /// Whether a connection is open.
    pub connected: bool,
}

/// A direct address supplied by an endpoint that shares its known peers.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerHint {
    /// Endpoint ID of the suggested peer.
    pub peer: String,
    /// Address token containing direct socket addresses.
    pub addr: String,
}

/// Consent to replace an earlier identity in one group channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RotationOffer {
    /// Token for the former identity to submit to `channel_rotate`.
    pub rotation: String,
}

/// A tracked channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Channel {
    /// Channel token.
    pub channel: String,
    /// `group` or `direct`.
    pub kind: String,
    /// Display name of a group channel. Absent until its first entry has
    /// arrived, and for direct channels.
    pub name: Option<String>,
    /// The other member of a direct channel. Absent for a group channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    /// Whether this identity is a current member.
    pub member: bool,
    /// The read cursor.
    pub cursor: u64,
    /// Number of readable entries after the cursor written by other
    /// identities.
    pub unread: usize,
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
    pub kind: Option<String>,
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

/// An entry this daemon wrote.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Written {
    /// Message token of the entry.
    pub id: String,
    /// Channel it was written to.
    pub channel: String,
}

/// Entries read from a channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Messages {
    /// The entries, in read-position order.
    pub items: Vec<Message>,
    /// The read cursor after this request.
    pub cursor: u64,
    /// Position to pass as `after` to continue behind these entries.
    pub next: u64,
    /// Whether entries behind `next` were readable when this was answered.
    pub more: bool,
}

/// A page of recent entries in a single stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryPage {
    /// Entries in increasing read-position order.
    pub items: Vec<Message>,
    /// The current read cursor.
    pub cursor: u64,
    /// Whether valid entries precede the first returned entry.
    pub older: bool,
}

/// Reply and emoji data for one displayed message.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MessageActivity {
    /// Original message token.
    pub message: String,
    /// Thread root token if this is a reply.
    pub root: Option<String>,
    /// Number of readable replies to the root.
    pub replies: usize,
    /// Up to four recent reply authors.
    pub participants: Vec<String>,
    /// Present emoji reactions.
    pub reactions: Vec<EmojiReaction>,
    /// Whether the replies of the message's thread address this identity.
    /// Absent in a direct channel, which has no thread watching, and for an
    /// entry other than a message, such as a membership change. A list of
    /// activity leaves out a message without replies, thread, or reactions
    /// that is not watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watched: Option<bool>,
}

/// One emoji's current reaction count.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct EmojiReaction {
    /// Emoji.
    pub emoji: String,
    /// Number of reacting identities.
    pub count: usize,
    /// Whether the current user has reacted with it.
    pub mine: bool,
}

/// A page of top-level messages in one stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct TimelinePage {
    /// The messages and cursor.
    pub page: HistoryPage,
    /// Whether newer top-level messages exist.
    pub newer: bool,
    /// Thread and reaction data for the returned messages.
    pub activity: Vec<MessageActivity>,
}

/// A thread root followed by a page of replies.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ThreadPage {
    /// Sub-channel token, absent for a main stream or DM.
    pub sub: Option<String>,
    /// Root message.
    pub root: Message,
    /// Replies in read-position order.
    pub replies: Vec<Message>,
    /// Whether earlier replies exist.
    pub older: bool,
    /// Whether newer replies exist.
    pub newer: bool,
    /// Thread and reaction data for the returned messages.
    pub activity: Vec<MessageActivity>,
    /// Whether the replies of the thread address this identity.
    #[serde(default)]
    pub watched: bool,
}

/// Whether the replies of a thread address this identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ThreadWatch {
    /// Token of the thread's first message.
    pub root: String,
    /// Whether replies address this identity.
    pub watched: bool,
    /// The choice made with `message_watch`; absent when `watched` is the
    /// default.
    pub choice: Option<bool>,
}

/// A history page centered on a requested entry.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MessageContext {
    /// Sub-channel token, or absent for the main stream.
    pub sub: Option<String>,
    /// Surrounding entries, including the target.
    pub page: HistoryPage,
    /// Whether newer entries follow the page.
    pub newer: bool,
    /// Thread and reaction data for the returned messages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activity: Vec<MessageActivity>,
}

/// Matches in descending order of stated timestamp and message ID.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SearchResults {
    /// Matches limited to the requested count.
    pub items: Vec<SearchHit>,
    /// Whether additional matches exist.
    pub more: bool,
}

/// A search match with the fields needed to preview and open it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SearchHit {
    /// Channel token.
    pub channel: String,
    /// Sub-channel announcement token, when tagged.
    pub sub: Option<String>,
    /// Dotted sub-channel path, when available.
    pub sub_path: Option<String>,
    /// Matched message token.
    pub message: String,
    /// Author identity.
    pub author: String,
    /// Timestamp stated by the author.
    pub timestamp_ms: u64,
    /// Excerpt of the untrusted message text surrounding the match.
    pub preview: String,
}

/// Whether a message is saved for later.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LaterState {
    /// Message token.
    pub message: String,
    /// Whether the message is on the list.
    pub saved: bool,
    /// When it was saved, Unix milliseconds by the daemon's clock.
    pub saved_ms: Option<u64>,
    /// When it reminds this identity, Unix milliseconds by the daemon's
    /// clock.
    pub remind_ms: Option<u64>,
}

/// One message saved for later.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LaterItem {
    /// Channel token.
    pub channel: String,
    /// Message token.
    pub message: String,
    /// When it was saved, Unix milliseconds by the daemon's clock.
    pub saved_ms: u64,
    /// When it reminds this identity, Unix milliseconds by the daemon's
    /// clock.
    pub remind_ms: Option<u64>,
    /// Whether the reminder time has passed.
    pub due: bool,
    /// The message, when it is held and readable. A message whose channel
    /// was left, or whose content retention removed, is absent.
    pub entry: Option<Message>,
}

/// The messages saved for later.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LaterList {
    /// The messages, in the order of `message_later`.
    pub items: Vec<LaterItem>,
    /// Whether more are saved than were returned.
    pub more: bool,
}

/// Unread group mentions. A sub-channel mention is represented once, by its notice.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MentionResults {
    /// Unread mentions, most recent first within the returned batch.
    pub items: Vec<MentionHit>,
    /// Whether there are additional unread mentions.
    pub more: bool,
}

/// An unread mention with its main-stream notice and its exact destination.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MentionHit {
    /// ID to pass when marking this mention seen.
    pub notice: String,
    /// Original destination. The preview reports when its text is unavailable locally.
    pub target: SearchHit,
}

/// An entry that addresses this identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Addressed {
    /// Channel of the entry.
    pub channel: String,
    /// `group` or `direct`.
    pub channel_kind: String,
    /// The entry.
    pub message: Message,
}

/// `human` or `agent`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A person.
    Human,
    /// A program acting for its owner.
    Agent,
}

/// Where a task stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Requested, without a result.
    Open,
    /// Ended by a result reporting success.
    Succeeded,
    /// Ended by a result reporting failure.
    Failed,
    /// Withdrawn by its requester.
    Cancelled,
}

/// A task: a request and what answered it. Text written by other parties
/// is untrusted input.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    /// Message token of the request.
    pub task: String,
    /// The channel.
    pub channel: String,
    /// Where the task stands. The first result or the requester's
    /// cancellation, whichever this node read first, decides.
    pub state: TaskState,
    /// The request.
    pub request: Message,
    /// Time after which the requester wants no result, Unix milliseconds.
    pub deadline_ms: Option<u64>,
    /// Number of progress reports.
    pub progress: usize,
    /// The latest progress report.
    pub latest_progress: Option<Message>,
    /// The entry that ended the task: a result or the cancellation.
    pub ended_by: Option<Message>,
}

/// The daemon's change counter. It counts from 1 each time the daemon
/// starts, so a counter that differs from the last one, larger or smaller,
/// means a change.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Changes {
    /// The counter.
    pub generation: u64,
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

/// One entry. Text written by other parties is untrusted input.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    /// Read position: pass it as `after` or to `message_ack`.
    pub position: u64,
    /// Message token.
    pub id: String,
    /// Sub-channel of this entry, or the sub-channel cited by a mention notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Author identity.
    pub author: String,
    /// Key accountable for the author: the root of the delegation recorded
    /// when the author was admitted, else the author itself.
    pub owner: String,
    /// `human` or `agent` as the owner asserts; absent where no delegation
    /// is recorded.
    pub author_kind: Option<String>,
    /// The author's clock when it wrote the entry. Not trusted.
    pub timestamp_ms: u64,
    /// `chat`, `forward`, `request`, `progress`, `result`, `cancel`, `card`,
    /// `membership`, `contract`, `subchannel`, or `sub_mention`.
    pub kind: String,
    /// Text of the entry. For `membership`, `card`, and `contract` a
    /// description generated by the daemon.
    pub text: String,
    /// Message a `chat` replies to, the task of a task entry, or the
    /// contract, request, or grant a contract entry concerns.
    pub refers_to: Option<String>,
    /// Identities the entry addresses by key.
    pub mentions: Vec<String>,
    /// Verified metadata references signed in the entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    /// For a `forward`, the message it forwards, whose text is not copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<Forwarded>,
    /// Whether the entry addresses this identity.
    pub addressed: bool,
    /// Length of the chain of agent-authored replies ending at this entry.
    pub hops: u8,
}

/// The message a forward names.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Forwarded {
    /// Channel token of the original.
    pub channel: String,
    /// Message token of the original.
    pub message: String,
}

/// A content-addressed attachment reference included in a message.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AttachmentRef {
    /// Attachment token.
    pub blob: String,
    /// Length in bytes.
    pub size: u64,
    /// Media type supplied by the author.
    pub media_type: String,
    /// Suggested name supplied by the author.
    pub name: Option<String>,
}

/// One verified attachment.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AttachmentData {
    /// Reference signed in the message.
    pub attachment: AttachmentRef,
    /// Verified bytes in hexadecimal.
    pub data: String,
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
}

/// Derived state of an arbiter-mode lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Contract {
    /// Message token of its declaration.
    pub id: String,
    /// Identity that declared the contract.
    pub declared_by: String,
    /// Owner accountable for the declarer.
    pub declared_owner: String,
    /// Kind asserted by the declarer's owner, if recorded.
    pub declared_kind: Option<String>,
    /// Display name.
    pub name: String,
    /// Identity whose log decides leases.
    pub arbiter: String,
    /// Concurrent leases per token.
    pub slots: u16,
    /// Lease duration in milliseconds.
    pub lease_ms: u64,
    /// Time to allow for clock disagreement in milliseconds.
    pub margin_ms: u64,
    /// Whether all known arbiter positions could be evaluated.
    pub complete: bool,
    /// Whether the arbiter is still a member.
    pub arbiter_present: bool,
    /// Per-resource state keyed by token name.
    pub tokens: std::collections::BTreeMap<String, LeaseToken>,
}

/// The state of one resource in a lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LeaseToken {
    /// Fencing counter of the latest valid grant for this token.
    pub counter: u64,
    /// Grants still active in the part of the arbiter's log held here.
    pub leases: Vec<Lease>,
    /// Ungranted requests, by message token.
    pub waiting: Vec<LeaseRequest>,
}

/// A grant still active in the arbiter's log.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Lease {
    /// Message token of the grant.
    pub grant: String,
    /// Message token of the request it grants.
    pub request: String,
    /// Identity holding the lease.
    pub holder: String,
    /// Fencing counter for this grant of the token.
    pub counter: u64,
    /// When the lease ends by the arbiter's clock unless extended.
    pub deadline_ms: u64,
    /// Number of extensions granted.
    pub extensions: u32,
    /// Message token of an unanswered renewal request, if any.
    pub renewal: Option<String>,
    /// Whether a holder or an admin released it before the arbiter ended it.
    pub released: Option<ReleaseReason>,
}

/// Release of a lease awaiting an end from its arbiter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseReason {
    /// The holder released it.
    Released,
    /// An admin released it.
    Forced,
}

/// A request waiting for a grant.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LeaseRequest {
    /// Message token of the request.
    pub request: String,
    /// Identity that asked for a lease.
    pub identity: String,
}

/// Resolved state of an owner-counted vote or quorum lease contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Quorum {
    /// Declaration token.
    pub id: String,
    /// Declaring identity.
    pub author: String,
    /// Accountable owner.
    pub author_owner: String,
    /// Kind asserted by the owner.
    pub author_kind: Option<String>,
    /// Vote text or contract name.
    pub name: String,
    /// `vote` or `leases`.
    pub kind: String,
    /// Latest electorate epoch token.
    pub epoch: String,
    /// Most recent certified decision or initial declaration token.
    pub parent: String,
    /// Owner keys in the electorate.
    pub owners: Vec<String>,
    /// Required fraction of owner signatures, applied separately in each epoch.
    pub threshold: Threshold,
    /// Electorate by epoch, mapping each signing identity to its owner.
    pub electorates: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Required owner signatures.
    pub required: usize,
    /// Ballots keyed by owner.
    pub ballots: std::collections::BTreeMap<String, bool>,
    /// Certified vote outcome.
    pub outcome: Option<bool>,
    /// Active leases.
    pub leases: Vec<QuorumLease>,
    /// Candidates eligible for acknowledgement.
    pub pending: Vec<QuorumCandidate>,
    /// Tentative candidate selected under optimistic consistency.
    pub tentative: Option<String>,
    /// Certified transitions.
    pub decisions: Vec<QuorumCandidate>,
    /// Directly conflicting certificates, when fault tolerance was exceeded.
    pub conflicting: Vec<QuorumCandidate>,
    /// Transferable proofs of owner equivocation.
    pub equivocations: Vec<QuorumProof>,
    /// Whether a different electorate would follow current membership.
    pub reconfiguring: bool,
}

/// A quorum lease in certified state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumLease {
    /// Grant candidate token.
    pub grant: String,
    /// Original request token.
    pub request: String,
    /// Named resource.
    pub token: String,
    /// Holding identity.
    pub holder: String,
    /// Fencing counter.
    pub fence: u64,
    /// Deadline established by the certificate.
    pub deadline_ms: u64,
}

/// A candidate or certified transition of a quorum contract.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumCandidate {
    /// Canonical candidate token.
    pub id: String,
    /// Canonical proposal token, including the epoch, predecessor, and witnesses.
    pub proposal: String,
    /// Candidate action.
    pub action: String,
    /// Certified outcome for a binary decision.
    pub approved: Option<bool>,
    /// Request or grant that the action addresses.
    pub subject: Option<String>,
    /// Resource named by a grant proposal.
    pub token: Option<String>,
    /// Prospective holder named by a grant proposal.
    pub holder: Option<String>,
    /// Signed statements when certified.
    pub evidence: Vec<String>,
}

/// Two contradictory signatures from one owner.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuorumProof {
    /// Accountable owner.
    pub owner: String,
    /// First signed statement token.
    pub first: String,
    /// Conflicting signed statement token.
    pub second: String,
}

/// Result type of each operation, by the operation's `op` value. A name in
/// braces is an object with that one field holding a list of the type.
pub const RESULTS: &[(&str, &str)] = &[
    ("status", "Status"),
    ("changes", "Changes"),
    ("stop", "{}"),
    ("identity_reload", "Status"),
    ("identity_rotation_proof", "RotationOffer"),
    ("peer_add", "Peer"),
    ("peer_list", "{peers: [Peer]}"),
    ("peer_discover", "{peers: [PeerHint]}"),
    ("peer_lookup", "PeerHint"),
    ("channel_create", "Channel"),
    ("channel_join", "Channel"),
    ("channel_invite", "Invite"),
    ("channel_list", "{channels: [Channel]}"),
    ("channel_members", "{members: [Member]}"),
    ("channel_direct", "Channel"),
    ("channel_grant", "Written"),
    ("channel_rotate", "Written"),
    ("channel_request_keys", "Written"),
    ("channel_revoke", "Written"),
    ("channel_leave", "Written"),
    ("mailbox_set", "Written"),
    ("channel_retain", "Retention"),
    ("channel_retention", "Retention"),
    ("subchannel_create", "Written"),
    ("subchannel_list", "{subchannels: [Subchannel]}"),
    ("subchannel_rename", "Written"),
    ("subchannel_describe", "Written"),
    ("subchannel_archive", "Written"),
    ("subchannel_subscribe", "Subscriptions"),
    ("subchannel_subscriptions", "Subscriptions"),
    ("message_send", "Written"),
    ("message_attach", "Written"),
    ("message_forward", "Written"),
    ("attachment_get", "AttachmentData"),
    ("message_dm", "Written"),
    ("message_fetch", "Message"),
    ("message_read", "Messages"),
    ("message_history", "HistoryPage"),
    ("message_timeline", "TimelinePage"),
    ("message_thread", "ThreadPage"),
    ("message_watch", "ThreadWatch"),
    ("message_react", "Written"),
    ("message_search", "SearchResults"),
    ("message_context", "MessageContext"),
    (
        "message_wait",
        "{items: [Addressed], reminders?: [LaterItem]}",
    ),
    ("message_mentions", "MentionResults"),
    ("message_mention_read", "{}"),
    ("message_ack", "{cursor: integer}"),
    ("message_unread", "{cursor: integer, sub?: string}"),
    ("message_save", "LaterState"),
    ("message_later", "LaterList"),
    ("task_request", "Written"),
    ("task_progress", "Written"),
    ("task_result", "Written"),
    ("task_cancel", "Written"),
    ("task_list", "{tasks: [Task]}"),
    ("contract_declare", "Written"),
    ("contract_list", "{contracts: [Contract]}"),
    ("lease_request", "Written"),
    ("lease_renew", "Written"),
    ("lease_release", "Written"),
    ("vote_declare", "Written"),
    ("vote_cast", "Written"),
    ("quorum_declare", "Written"),
    ("quorum_list", "{quorums: [Quorum]}"),
    ("quorum_acquire", "Written"),
    ("quorum_renew", "Written"),
    ("quorum_release", "Written"),
    ("quorum_propose", "Written"),
    ("quorum_ack", "Written"),
    ("card_set", "Written"),
    ("card_list", "{cards: [Card]}"),
    ("sub_create", "Sub"),
    ("sub_renew", "Sub"),
    ("sub_list", "{subs: [Sub]}"),
    ("avatar_get", "AvatarData"),
    ("status_set", "Written"),
    ("status_list", "{statuses: [MemberStatus]}"),
    ("profile_get", "ProfileState"),
    ("profile_set", "ProfileState"),
    ("profile_status", "ProfileState"),
];

/// JSON Schema of the requests, the response line, and every result type,
/// with the result type of each operation.
pub fn schema() -> serde_json::Value {
    use schemars::schema_for;
    serde_json::json!({
        "api_version": API_VERSION,
        "request": schema_for!(Request),
        "as": "Optional field of a request line, beside op: the identity token of the daemon's \
               own identity or of a sub-identity it holds, to act as.",
        "response": schema_for!(Response),
        "operations": RESULTS
            .iter()
            .map(|(op, result)| ((*op).to_owned(), serde_json::Value::from(*result)))
            .collect::<serde_json::Map<_, _>>(),
        "results": {
            "Status": schema_for!(Status),
            "Changes": schema_for!(Changes),
            "Sub": schema_for!(Sub),
            "Peer": schema_for!(Peer),
            "PeerHint": schema_for!(PeerHint),
            "RotationOffer": schema_for!(RotationOffer),
            "Channel": schema_for!(Channel),
            "Invite": schema_for!(Invite),
            "Member": schema_for!(Member),
            "Subchannel": schema_for!(Subchannel),
            "Subscriptions": schema_for!(Subscriptions),
            "Written": schema_for!(Written),
            "Messages": schema_for!(Messages),
            "HistoryPage": schema_for!(HistoryPage),
            "TimelinePage": schema_for!(TimelinePage),
            "ThreadPage": schema_for!(ThreadPage),
            "ThreadWatch": schema_for!(ThreadWatch),
            "LaterState": schema_for!(LaterState),
            "LaterList": schema_for!(LaterList),
            "LaterItem": schema_for!(LaterItem),
            "SearchResults": schema_for!(SearchResults),
            "MessageContext": schema_for!(MessageContext),
            "MentionResults": schema_for!(MentionResults),
            "Message": schema_for!(Message),
            "AttachmentData": schema_for!(AttachmentData),
            "Retention": schema_for!(Retention),
            "Addressed": schema_for!(Addressed),
            "Task": schema_for!(Task),
            "Contract": schema_for!(Contract),
            "Quorum": schema_for!(Quorum),
            "Card": schema_for!(Card),
            "AvatarData": schema_for!(AvatarData),
            "MemberStatus": schema_for!(MemberStatus),
            "ProfileState": schema_for!(ProfileState),
        },
    })
}
