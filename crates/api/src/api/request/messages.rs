//! Arguments of the message, inbox, activity, ignore, and mute operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::MessageSend`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageSend {
    /// The channel.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the main channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Message text.
    pub text: String,
    /// Identities to address.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Message this one replies to.
    #[serde(default)]
    pub reply_to: Option<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageSendBatch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageSendBatch {
    /// The channel.
    pub channel: String,
    /// The messages, in the order they are written: at most
    /// [`MAX_BATCH_MESSAGES`].
    pub messages: Vec<BatchMessage>,
}

/// One message of a [`MessageSendBatch`], written in the main channel. A
/// field it does not name, as `sub`, is refused rather than ignored.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(deny_unknown_fields)]
pub struct BatchMessage {
    /// Message text.
    pub text: String,
    /// Identities to address.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Message this one replies to.
    #[serde(default)]
    pub reply_to: Option<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// Most messages one [`Request::MessageSendBatch`] writes.
pub const MAX_BATCH_MESSAGES: usize = 256;

/// The arguments of [`Request::MessagePending`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessagePending {
    /// The closed source channel.
    pub channel: String,
}

/// The arguments of [`Request::MessageResend`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageResend {
    /// The closed source channel.
    pub channel: String,
    /// Token of the pending entry.
    pub message: String,
}

/// The arguments of [`Request::MessageForward`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageForward {
    /// The channel to forward to.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the main channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Channel of the message forwarded.
    pub from: String,
    /// Token of the message forwarded.
    pub message: String,
    /// The comment.
    #[serde(default)]
    pub text: String,
    /// Identities the comment addresses.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageAttach`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageAttach {
    /// Channel token.
    pub channel: String,
    /// Sub-channel announcement token.
    #[serde(default)]
    pub sub: Option<String>,
    /// Message text.
    #[serde(default)]
    pub text: String,
    /// Message this one replies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// File content in hexadecimal.
    pub data: String,
    /// File media type. Defaults to `application/octet-stream`.
    #[serde(default)]
    pub media_type: Option<String>,
    /// Suggested display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::AttachmentGet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct AttachmentGet {
    /// Channel token.
    pub channel: String,
    /// Referring message token.
    pub message: String,
    /// Attachment token printed with the message.
    pub blob: String,
    /// Wait for missing pieces to sync. Defaults to five seconds.
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

/// The arguments of [`Request::MessageDm`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageDm {
    /// Contact token of the recipient.
    pub contact: String,
    /// Message text.
    pub text: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageFetch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageFetch {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Channel token.
    pub channel: String,
    /// Message token.
    pub message: String,
    /// Wait for a reachable peer to answer. Defaults to 5 seconds.
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

/// The arguments of [`Request::IgnoreSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IgnoreSet {
    /// What to ignore or restore.
    pub scope: super::IgnoreScope,
    /// Whether to keep this ignore.
    pub active: bool,
}

/// The arguments of [`Request::MuteSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MuteSet {
    /// Channel token or name.
    pub channel: String,
    /// Sub-channel announcement token. Absent to mute the entire channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Whether the rule is active.
    pub active: bool,
}

/// The arguments of [`Request::MessageRead`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageRead {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// The channel.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the main channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Return entries after this position. The read cursor when absent.
    #[serde(default)]
    pub after: Option<u64>,
    /// Largest number of entries to return. 100 when absent.
    #[serde(default)]
    pub limit: Option<usize>,
    /// When no entry is available, wait up to this long for one.
    #[serde(default)]
    pub wait_ms: u64,
    /// Move the read cursor to the last entry returned.
    #[serde(default)]
    pub ack: bool,
    /// Stop before the texts returned exceed this many bytes. At least
    /// one entry is returned.
    #[serde(default)]
    pub max_bytes: Option<u64>,
}

/// The arguments of [`Request::MessageHistory`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageHistory {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Channel token.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the main channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Exclusive upper position. Absent to read from the end.
    #[serde(default)]
    pub before: Option<u64>,
    /// Number of entries to return, from 1 through 100. Defaults to 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::MessageTimeline`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageTimeline {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Channel token.
    pub channel: String,
    /// Optional sub-channel token.
    #[serde(default)]
    pub sub: Option<String>,
    /// Exclusive upper read position.
    #[serde(default)]
    pub before: Option<u64>,
    /// Exclusive lower read position.
    #[serde(default)]
    pub after: Option<u64>,
    /// Maximum messages, 1 through 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::MessageThread`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageThread {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Channel token.
    pub channel: String,
    /// Root or reply token.
    pub message: String,
    /// Exclusive upper reply position.
    #[serde(default)]
    pub before: Option<u64>,
    /// Exclusive lower reply position.
    #[serde(default)]
    pub after: Option<u64>,
    /// Maximum replies, 1 through 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::MessageWatch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageWatch {
    /// Channel token.
    pub channel: String,
    /// Token of the thread's first message or of a reply in it.
    pub message: String,
    /// `true` to watch, `false` to stop, absent for the default.
    #[serde(default)]
    pub watch: Option<bool>,
}

/// The arguments of [`Request::MessageReact`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageReact {
    /// Channel token.
    pub channel: String,
    /// Message token.
    pub message: String,
    /// One Unicode emoji grapheme.
    pub emoji: String,
    /// True to add it and false to remove it.
    pub active: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageEdit`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageEdit {
    /// Channel token.
    pub channel: String,
    /// Message token of the chat message.
    pub message: String,
    /// The new text.
    pub text: String,
    /// Identity tokens the new text addresses.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageRetract`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageRetract {
    /// Channel token.
    pub channel: String,
    /// Message token of the chat message.
    pub message: String,
    /// Whether a moderation retraction shows a placeholder. A self
    /// retraction is always shown.
    #[serde(default)]
    pub visibility: Visibility,
    /// Reason code of a moderation retraction: `spam`, `harassment`,
    /// `personal-data`, `credentials`, `illegal`, `off-topic`,
    /// `legal-request`, or `other`. `other` when absent.
    #[serde(default)]
    pub reason: Option<String>,
    /// Explanation, at most 512 bytes.
    #[serde(default)]
    pub reason_text: Option<String>,
    /// Whether the reason is written in the retraction for every member
    /// to read. The author is told in any case.
    #[serde(default)]
    pub public: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageRevisions`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageRevisions {
    /// Channel token.
    pub channel: String,
    /// Message token of the chat message.
    pub message: String,
}

/// The arguments of [`Request::ChannelPolicy`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelPolicy {
    /// Group channel token.
    pub channel: String,
}

/// The arguments of [`Request::ChannelPolicySet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelPolicySet {
    /// Group channel token.
    pub channel: String,
    /// Whether authors may edit; unchanged when absent.
    #[serde(default)]
    pub edits: Option<bool>,
    /// Whether operators may retract the messages of readers, writers,
    /// and their helpers; unchanged when absent.
    #[serde(default)]
    pub operator_retraction: Option<bool>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MessageSearch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageSearch {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Trimmed, case-insensitive literal text to find.
    pub query: String,
    /// Number of matches to return, from 1 through 100. Defaults to 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::MessageAt`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageAt {
    /// Channel token.
    pub channel: String,
    /// Optional sub-channel announcement token.
    #[serde(default)]
    pub sub: Option<String>,
    /// Unix milliseconds. Absent selects the first readable position.
    #[serde(default)]
    pub at_ms: Option<u64>,
}

/// The arguments of [`Request::MessageContext`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageContext {
    /// Include ignored chat, marked as ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_ignored: bool,
    /// Channel token.
    pub channel: String,
    /// Message token. The original main or sub-channel stream is inferred.
    pub message: String,
    /// Number of neighbors on each side, from 0 through 49. Defaults to 20.
    #[serde(default)]
    pub radius: Option<usize>,
}

/// The arguments of [`Request::MessageWait`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageWait {
    /// When there is none, wait up to this long for one.
    #[serde(default)]
    pub wait_ms: u64,
    /// Largest number of entries to return. 100 when absent.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::InboxRead`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct InboxRead {
    /// Maximum number of references, from 1 through 100. Defaults to 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::InboxArrival`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct InboxArrival {
    /// Stable channel token.
    pub channel: String,
    /// Full signing identity of the sender.
    pub author: String,
}

/// The arguments of [`Request::InboxWait`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct InboxWait {
    /// Revision returned by `inbox_read` or a previous `inbox_wait`.
    pub revision: String,
    /// Maximum wait in milliseconds, capped at 300,000. Zero checks at once.
    #[serde(default)]
    pub wait_ms: u64,
}

/// The arguments of [`Request::ActivityList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ActivityList {
    /// Include the acting identity and notification mutes sampled with the page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_mutes: bool,
    /// A single category, or every category when absent.
    #[serde(default)]
    pub kind: Option<ActivityKind>,
    /// Return only unseen activity.
    #[serde(default)]
    pub unread_only: bool,
    /// Find text in activity excerpts.
    #[serde(default)]
    pub query: Option<String>,
    /// Position after which to continue paging towards older rows.
    #[serde(default)]
    pub before: Option<ActivityCursor>,
    /// Number of rows to return, from 1 through 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::ActivityRead`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ActivityRead {
    /// Source entry token of one activity row.
    #[serde(default)]
    pub event: Option<String>,
    /// Mark rows at or before this position instead of a single row.
    #[serde(default)]
    pub through: Option<ActivityCursor>,
}

/// The arguments of [`Request::MessageMentions`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageMentions {
    /// Number of notices to return, from 1 through 100. Defaults to 100.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The arguments of [`Request::MessageMentionRead`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageMentionRead {
    /// Group channel token.
    pub channel: String,
    /// Token of the unread mention or the main-stream notice for a sub-channel mention.
    pub notice: String,
}

/// The arguments of [`Request::MessageAck`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageAck {
    /// The channel.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the main channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Position to move to. A position behind the cursor is ignored.
    pub position: u64,
}

/// The arguments of [`Request::MessageUnread`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageUnread {
    /// The channel.
    pub channel: String,
    /// Message token.
    pub message: String,
}

/// The arguments of [`Request::MessageSave`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageSave {
    /// The channel.
    pub channel: String,
    /// Message token.
    pub message: String,
    /// When to remind, Unix milliseconds by the daemon's clock. Absent:
    /// no reminder, and one set before is cleared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_ms: Option<u64>,
    /// Take the message off the list instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// The arguments of [`Request::MessageLater`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MessageLater {
    /// At most this many, 1 to 100. Default 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}
