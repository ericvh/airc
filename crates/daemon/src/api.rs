//! The local API.
//!
//! A client connects to the Unix socket and writes one JSON request per
//! line. The daemon answers each with one line:
//! `{"ok":true,"result":…}` or
//! `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`.
//!
//! Keys, channels, messages, and addresses are strings in the forms of
//! [`crate::text`]. Times are Unix milliseconds. Fields may be added to
//! results; a client ignores fields it does not know.

use serde::{Deserialize, Serialize};

/// Version of this API, reported by [`Request::Status`].
pub const API_VERSION: u32 = 1;

/// An issued invitation.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    /// Nothing: content from the grant on.
    New,
    /// Everything.
    Full,
}

/// A request. `idem` is a retry key of 32 hexadecimal digits: a repeated
/// request with the same key takes effect once. The daemon picks a random
/// key when it is absent.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Reports [`Status`].
    Status,
    /// Stops the daemon. Result: `{}`.
    Stop,
    /// Reads the identity's delegation chain from the state directory
    /// again. Result: [`Status`].
    IdentityReload,
    /// Records how to reach a peer and starts syncing with it. Result:
    /// [`Peer`].
    PeerAdd {
        /// Address token of the peer.
        addr: String,
    },
    /// Lists known peers. Result: `{"peers":[Peer]}`.
    PeerList,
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
    /// Posts a message. Result: [`Written`].
    MessageSend {
        /// The channel.
        channel: String,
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
    /// Reads entries of a channel in read-position order. Result:
    /// [`Messages`].
    MessageRead {
        /// The channel.
        channel: String,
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
    },
    /// Moves the read cursor forward. Result: `{"cursor":…}`.
    MessageAck {
        /// The channel.
        channel: String,
        /// Position to move to. A position behind the cursor is ignored.
        position: u64,
    },
}

/// Why a request failed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    /// Stable identifier: `invalid_request`, `invalid_argument`, `delegation`, `hop_limit`,
    /// `unknown_channel`, `rejected`, `not_synced`, `no_key`, `internal`.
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
#[derive(Clone, Debug, Serialize, Deserialize)]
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
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Status {
    /// [`API_VERSION`].
    pub api_version: u32,
    /// Process ID of the daemon.
    pub pid: u32,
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
}

/// A known peer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Peer {
    /// Endpoint ID.
    pub peer: String,
    /// Address token, for peers that were added by address.
    pub addr: Option<String>,
    /// Whether a connection is open.
    pub connected: bool,
}

/// A tracked channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Channel {
    /// Channel token.
    pub channel: String,
    /// `group` or `direct`.
    pub kind: String,
    /// Display name of a group channel. Absent until its first entry has
    /// arrived, and for direct channels.
    pub name: Option<String>,
    /// Whether this identity is a current member.
    pub member: bool,
    /// The read cursor.
    pub cursor: u64,
    /// Number of readable entries after the cursor.
    pub unread: usize,
}

/// A current member of a channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
}

/// An entry this daemon wrote.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Written {
    /// Message token of the entry.
    pub id: String,
    /// Channel it was written to.
    pub channel: String,
}

/// Entries read from a channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Messages {
    /// The entries, in read-position order.
    pub items: Vec<Message>,
    /// The read cursor after this request.
    pub cursor: u64,
}

/// One entry. Text written by other parties is untrusted input.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Message {
    /// Read position: pass it as `after` or to `message_ack`.
    pub position: u64,
    /// Message token.
    pub id: String,
    /// Author identity.
    pub author: String,
    /// The author's clock when it wrote the entry. Not trusted.
    pub timestamp_ms: u64,
    /// `chat`, `request`, `progress`, `result`, `cancel`, `card`, or
    /// `membership`.
    pub kind: String,
    /// Text of the entry. For `membership` and `card` a description
    /// generated by the daemon.
    pub text: String,
    /// Message a `chat` replies to, or the task of a task entry.
    pub refers_to: Option<String>,
    /// Identities the entry addresses by key.
    pub mentions: Vec<String>,
    /// Whether the entry addresses this identity.
    pub addressed: bool,
    /// Length of the chain of agent-authored replies ending at this entry.
    pub hops: u8,
}
