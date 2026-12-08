//! Activity list, paging, and seen state.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{AvatarInfo, SearchHit};

/// Category of an activity row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    /// An entry in a direct conversation.
    Direct,
    /// An explicit group mention.
    Mention,
    /// A reply in a watched thread.
    Thread,
    /// A task, lease, or vote update.
    Task,
    /// Active reactions to this identity's entry.
    Reaction,
}

mirror!(ActivityKind <=> airc_node::ActivityKind {
    Direct <=> Direct,
    Mention <=> Mention,
    Thread <=> Thread,
    Task <=> Task,
    Reaction <=> Reaction,
});

/// Position of a row in the activity feed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityCursor {
    /// Whether `timestamp_ms` is recorded by this replica.
    pub local: bool,
    /// Recorded local arrival, or the author's timestamp for earlier entries.
    pub timestamp_ms: u64,
    /// Source entry token, which breaks ties.
    pub event: String,
}

/// Summary of a group of active reactions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityReaction {
    /// Emoji shared by the group.
    pub emoji: String,
    /// Number of active reactors.
    pub count: usize,
}

/// An activity row and the message or notice it opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityItem {
    /// Row identity and position.
    pub cursor: ActivityCursor,
    /// Kind of event.
    pub kind: ActivityKind,
    /// Entry to open, with a readable excerpt and author.
    pub target: SearchHit,
    /// Identity accountable for the author.
    pub owner: String,
    /// Display name from a readable card in this channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    /// Display name of the author’s accountable owner, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    /// Avatar from the author's card, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<AvatarInfo>,
    /// Kind of participant asserted by the owner.
    pub participant_kind: Option<String>,
    /// Whether this identity still has the event unread.
    pub unread: bool,
    /// Reaction group, for this kind of row only.
    pub reaction: Option<ActivityReaction>,
}

/// One page of activity, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityPage {
    /// Rows of the page.
    pub items: Vec<ActivityItem>,
    /// Position for fetching the next page, when more rows match.
    pub next: Option<ActivityCursor>,
    /// Total unread activity, including events outside this page's filter.
    pub unread: usize,
}

/// Result of marking activity seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityRead {
    /// Number of rows newly marked seen.
    pub marked: usize,
}
