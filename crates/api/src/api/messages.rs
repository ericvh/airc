//! Messages, threads, attachments, and task results.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ChannelKind;

/// The chat entries hidden by one local ignore.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IgnoreScope {
    /// A message and its thread.
    Message {
        /// Channel token.
        channel: String,
        /// Message token.
        message: String,
    },
    /// An identity and its helpers in one channel or across channels.
    Identity {
        /// Identity token.
        identity: String,
        /// Restrict the ignore to this channel and its sub-channels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
    },
    /// Chat attributed to a stable owner across key rotations.
    Owner {
        /// Owner token.
        owner: String,
    },
}

/// The acting identity's private ignores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ignores {
    /// Active ignores.
    pub items: Vec<IgnoreScope>,
}

/// A conversation with notification delivery muted.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mute {
    /// Channel token.
    pub channel: String,
    /// Sub-channel announcement token. Absent to mute the entire channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

/// The acting identity's explicit notification mutes.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mutes {
    /// The stored rules, ordered by channel and sub-channel token.
    pub items: Vec<Mute>,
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
    /// Ignored entries omitted from the portion read by this request.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub omitted: usize,
    /// The read cursor after this request.
    pub cursor: u64,
    /// Position to pass as `after` to continue behind these entries.
    pub next: u64,
    /// Whether entries behind `next` were readable when this was answered.
    pub more: bool,
    /// Earlier messages that edits and retractions in the range read
    /// revised, other than those in `items`, which carry their own `edited`
    /// and `retraction`. Absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<MessageChange>,
}

/// A page of recent entries in a single stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryPage {
    /// Entries in increasing read-position order.
    pub items: Vec<Message>,
    /// Ignored entries omitted from this page.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub omitted: usize,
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
    /// Latest timestamp among readable replies, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply_ms: Option<u64>,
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
    /// Up to four identities with an active reaction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactors: Vec<String>,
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
    /// Ignored replies or thread root omitted from this page.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub omitted: usize,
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

/// How edits or a retraction revised a message read earlier. The message
/// keeps its position; a reader that holds it replaces its text and
/// mentions with those of the effective revision, which `message_revisions`
/// lists, or shows a placeholder for the retraction.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MessageChange {
    /// Message token of the revised message.
    pub message: String,
    /// The effective revision, when the message was edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<Edited>,
    /// The retraction, when the message was retracted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retraction: Option<Retraction>,
}

/// The effective revision of an edited message.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Edited {
    /// Message token of the edit in force.
    pub revision: String,
    /// The author's clock when it wrote that edit. Not trusted.
    pub timestamp_ms: u64,
    /// Number of edits. `message_revisions` lists them.
    pub edits: usize,
}

/// Who retracted an entry, relative to its author.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetractionKind {
    /// The author, an issuer of its delegation, or the successor of its seat.
    #[serde(rename = "self")]
    SelfRetraction,
    /// An admin, or an operator where the channel policy permits.
    Moderation,
}

/// Whether a moderation retraction shows a placeholder.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// A placeholder names the retracting identity.
    #[default]
    Shown,
    /// Nothing is shown, unless a reply or forward refers to the entry.
    Hidden,
}

/// A retraction of an entry.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Retraction {
    /// Message token of the retraction.
    pub id: String,
    /// The retracting identity.
    pub by: String,
    /// `self` or `moderation`.
    pub kind: RetractionKind,
    /// `shown` or `hidden`. A self retraction is always shown.
    pub visibility: Visibility,
    /// The reason, when the moderator made it public.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
}

/// Why a moderator retracted an entry.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Reason {
    /// `spam`, `harassment`, `personal-data`, `credentials`, `illegal`,
    /// `off-topic`, `legal-request`, or `other`.
    pub code: String,
    /// The moderator's explanation, at most 512 bytes. Untrusted input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// What a moderation notice reports to the author of a retracted message.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ModerationNotice {
    /// Channel token of the retracted message.
    pub channel: String,
    /// Message token of the retracted message.
    pub message: String,
    /// Why it was retracted.
    pub reason: Reason,
}

/// The revisions of a chat message, oldest first.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Revisions {
    /// Message token of the original.
    pub message: String,
    /// The original, then each edit in the order its author wrote it. The
    /// last is the effective revision.
    pub items: Vec<Revision>,
}

/// One revision of a chat message. Text written by other parties is
/// untrusted input.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Revision {
    /// Message token of the original or of the edit.
    pub id: String,
    /// The author's clock when it wrote this revision. Not trusted.
    pub timestamp_ms: u64,
    /// Text of this revision.
    pub text: String,
    /// Identities this revision addresses by key.
    pub mentions: Vec<String>,
}

/// A retraction this daemon wrote.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Retracted {
    /// Message token of the retraction.
    pub id: String,
    /// The channel.
    pub channel: String,
    /// `self` or `moderation`.
    pub kind: RetractionKind,
    /// For a moderation retraction, the moderation notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<NoticeState>,
}

/// Where a moderation notice stands.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct NoticeState {
    /// The identity told: the author, or the issuer of a sub-identity.
    pub recipient: String,
    /// Message token of the notice in the direct channel; absent while it
    /// waits until that channel can be written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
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
    /// Ignored matches omitted by the search.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub omitted: usize,
    /// Whether additional matches exist.
    pub more: bool,
}

/// A timeline entry chosen by date in one stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MessageAnchor {
    /// The selected message token.
    pub message: String,
    /// Its receipt position in the local reader's stream.
    pub position: u64,
    /// The author's stated Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
}

/// The date lookup result. The anchor is absent for an empty readable stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MessageAt {
    /// Selected entry, if there is one.
    pub anchor: Option<MessageAnchor>,
}

/// A search match with the fields needed to preview and open it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SearchHit {
    /// Included explicitly despite an active ignore.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignored: bool,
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
    pub channel_kind: ChannelKind,
    /// The entry.
    pub message: Message,
}

/// A bounded snapshot of the acting identity's unread addressed messages.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Inbox {
    /// Opaque local revision to pass to `inbox_wait`. It covers the whole view.
    pub revision: String,
    /// Oldest unread references, interleaved across channels.
    pub items: Vec<InboxEntry>,
    /// Whether further unread references remain.
    pub more: bool,
}

/// A reference to an addressed entry, without its text.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct InboxEntry {
    /// Channel holding the entry.
    pub channel: String,
    /// Message token of the entry.
    pub message: String,
    /// Acknowledgement position in the entry's stream.
    pub position: u64,
    /// Sub-channel announcement token of the acknowledgement stream.
    /// Absent for the main stream, including for signed mention notices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Original sub-channel message when the main-stream entry is a mention notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<InboxOrigin>,
}

/// The original destination of a sub-channel mention.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct InboxOrigin {
    /// Sub-channel announcement token.
    pub sub: String,
    /// Message token in that sub-channel. The message may not be held yet.
    pub message: String,
}

/// Local observation of new inbox arrivals for a single channel and author.
/// The first sample in each epoch is a baseline. No cursor moves.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct InboxArrival {
    /// Signing identity whose inbox was sampled.
    pub identity: String,
    /// Root of the acting identity's delegation chain.
    pub owner: String,
    /// Resolved channel token.
    pub channel: String,
    /// Exact signing identity selected by the caller.
    pub author: String,
    /// Opaque observation identifier. Changes after restart or inactivity.
    pub epoch: String,
    /// Number of journal batches with eligible arrivals observed in this epoch.
    pub sequence: u64,
    /// Latest eligible arrival, only while it is still in this inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<InboxEntry>,
    /// Scoped revision sampled under the same lock. Pass to inbox_wait.
    pub revision: String,
}

/// The latest revision at the end of an inbox wait.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct InboxChange {
    /// Opaque revision of the acting identity's view.
    pub revision: String,
    /// Whether it differs from the caller's revision. False on timeout.
    pub changed: bool,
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

/// What an entry is. A client reads a kind a newer daemon adds as
/// [`MessageKind::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// A chat message: the kind of a message that names none.
    #[default]
    Chat,
    /// A forward of another message.
    Forward,
    /// A task request.
    Request,
    /// A progress report on a task.
    Progress,
    /// A result of a task.
    Result,
    /// The cancellation of a task by its requester.
    Cancel,
    /// A card.
    Card,
    /// A status.
    Status,
    /// A change of membership or keys.
    Membership,
    /// A lease contract operation.
    Contract,
    /// A quorum operation.
    Quorum,
    /// The creation or an edit of a sub-channel.
    Subchannel,
    /// A notice of a mention in a sub-channel.
    SubMention,
    /// A piece of an attachment.
    AttachmentPiece,
    /// An emoji reaction.
    Reaction,
    /// An entry this identity cannot open.
    Sealed,
    /// A retracted message: no content, and `retraction` names who
    /// retracted it.
    Retracted,
    /// A moderation notice in a direct channel whose retraction holds:
    /// `notice` says what it reports.
    ModerationNotice,
    /// A kind this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl MessageKind {
    /// Whether this is [`MessageKind::Chat`], which a message leaves out.
    pub fn is_chat(&self) -> bool {
        *self == Self::Chat
    }
}

/// One entry. Text written by other parties is untrusted input.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    /// The entry is ignored. Its content is present only on explicit inclusion.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignored: bool,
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
    /// when the author was admitted. Empty, and left out, when it is the
    /// author itself: [`Message::owner_key`] gives it either way.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// `human` or `agent` as the owner asserts; absent where no delegation
    /// is recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_kind: Option<super::AssertedKind>,
    /// The author's clock when it wrote the entry. Not trusted.
    pub timestamp_ms: u64,
    /// When this replica stored the entry, in Unix milliseconds by its
    /// daemon's clock: the local arrival. Arrival differs between replicas.
    /// Absent for entries stored before journal version 20 and from daemons
    /// that predate this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrived_ms: Option<u64>,
    /// What the entry is. Left out for a chat message.
    #[serde(default, skip_serializing_if = "MessageKind::is_chat")]
    pub kind: MessageKind,
    /// Text of the entry. For `membership`, `card`, and `contract` a
    /// description generated by the daemon.
    pub text: String,
    /// Message a `chat` replies to, the task of a task entry, or the
    /// contract, request, or grant a contract entry concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refers_to: Option<String>,
    /// Identities the entry addresses by key; absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    /// Verified metadata references signed in the entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    /// For a `forward`, the message it forwards, whose text is not copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<Forwarded>,
    /// Whether the entry addresses this identity; absent when it does not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub addressed: bool,
    /// Length of the chain of agent-authored replies ending at this entry;
    /// absent when zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hops: u8,
    /// The effective revision, when the message was edited: `text` and
    /// `mentions` are already its. Absent from daemons that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<Edited>,
    /// The retraction of an entry of kind `retracted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retraction: Option<Retraction>,
    /// What an entry of kind `moderation_notice` reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<ModerationNotice>,
    /// Whether this is the author's first readable `card` in the channel.
    /// Participants can publish it long after joining. False from daemons
    /// that predate this field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_card: bool,
    /// For a `card` that changes its author's display name in the channel,
    /// the name of the card it replaced. Absent for an author's first card
    /// in the channel, for a card that keeps the name, and from daemons
    /// that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    /// What a `contract` entry does. Absent for other kinds and from daemons
    /// that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<ContractAction>,
}

impl Message {
    /// The key accountable for the author: [`Message::owner`], or the
    /// author when it is its own owner.
    pub fn owner_key(&self) -> &str {
        if self.owner.is_empty() {
            &self.author
        } else {
            &self.owner
        }
    }
}

/// What a contract entry does: the operation its `text` summarizes. A
/// client reads an action a newer daemon adds as
/// [`ContractAction::Unknown`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContractAction {
    /// Declares a contract.
    Declare,
    /// Asks for a lease on a token.
    Request,
    /// Asks to renew a granted lease.
    Renew,
    /// Asks to release a requested or granted lease.
    Release,
    /// Grants a requested lease.
    Grant,
    /// Extends a granted lease.
    Extend,
    /// Ends a lease its holder released.
    EndReleased,
    /// Ends a lease that expired.
    EndExpired,
    /// Ends a lease whose holder was removed from the channel.
    EndRemoved,
    /// Ends a lease an admin released.
    EndForced,
    /// An action this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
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

/// Whether `hops` is zero, so that it is left out of a message.
fn is_zero(hops: &u8) -> bool {
    *hops == 0
}
