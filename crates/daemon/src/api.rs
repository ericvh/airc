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

mod activity;
mod channels;
mod coordination;
mod messages;
mod profiles;
mod request;
mod runtime;
mod schema;

pub use activity::{
    ActivityCursor, ActivityItem, ActivityKind, ActivityPage, ActivityReaction, ActivityRead,
};
pub use channels::{Channel, History, Invite, Member, Retention, Role, Subchannel, Subscriptions};
pub use coordination::{
    Contract, Lease, LeaseRequest, LeaseToken, Quorum, QuorumCandidate, QuorumLease, QuorumOptions,
    QuorumProof, ReleaseReason, Threshold,
};
pub use messages::{
    Addressed, AttachmentData, AttachmentRef, EmojiReaction, Forwarded, HistoryPage, LaterItem,
    LaterList, LaterState, MentionHit, MentionResults, Message, MessageActivity, MessageAnchor,
    MessageAt, MessageContext, Messages, SearchHit, SearchResults, Task, TaskState, ThreadPage,
    ThreadWatch, TimelinePage, Written,
};
pub use profiles::{
    AvatarData, AvatarFormat, AvatarInfo, Card, Kind, MemberStatus, ProfileCard, ProfileState,
    StatusText,
};
pub use request::{Call, Request};
pub use runtime::{
    API_VERSION, Changes, Peer, PeerHint, PeerRelease, PeerState, PeerVersion, RotationOffer,
    Status, Sub, VersionLayer,
};
pub use schema::{RESULTS, schema};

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
