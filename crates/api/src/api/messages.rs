//! Messages, threads, attachments, and task results.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ChannelKind;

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
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// A chat message.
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
    /// A kind this build does not know. The daemon never sends it.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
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
    /// What the entry is.
    pub kind: MessageKind,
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
