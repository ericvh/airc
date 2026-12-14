use super::{Challenge, LoginId, Offer};
use serde::{Deserialize, Serialize};

/// Maximum decoded request size in bytes.
pub const INPUT: usize = 64 * 1024;
/// Maximum encoded response size in bytes.
pub const OUTPUT: usize = 256 * 1024;
/// Maximum bytes of a chat message's text. The daemon checks that this
/// equals the protocol's limit.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;

/// The complete browser request grammar, including the wire version.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Version one.
    V1(Operation),
}

/// No identity or channel selectors are accepted after login.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Start ordinary login.
    Login {
        /// Previously assigned ID.
        id: LoginId,
    },
    /// Reserve a reader.
    Guest {
        /// Listed offer ID.
        id: LoginId,
    },
    /// Respond to this connection's only challenge.
    Proof {
        /// Supplied only for guest registration.
        key: Option<String>,
        /// Canonical base64url signature.
        signature: String,
    },
    /// Recheck the session.
    Status {},
    /// Fetch a bounded page of chat.
    Read {
        /// A visible message to page back from.
        before: Option<String>,
        /// A readable sub-channel, or the main stream.
        sub: Option<String>,
    },
    /// Watch a page until its visible contents change.
    Follow {
        /// Opaque fingerprint of the visible page.
        cursor: String,
        /// Visible anchor.
        before: Option<String>,
        /// Selected stream.
        sub: Option<String>,
    },
    /// Write chat under the bound identity.
    Send {
        /// Plain text.
        text: String,
        /// Client retry key.
        idem: LoginId,
        /// A readable message.
        reply: Option<String>,
        /// Selected stream.
        sub: Option<String>,
    },
    /// End just this connection.
    Logout {},
}

/// Versioned server frames.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    /// Version one.
    V1(Event),
}

/// Replies contain only public offers or the admitted view.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// Anonymous entry points for the approved origin.
    Offers(Vec<Offer>),
    /// Proof requested.
    Challenge(Challenge),
    /// Current access.
    Status(Status),
    /// Current page, also used for follow.
    Page(Page),
    /// The write was recorded.
    Sent,
    /// Operation refused without disclosing private errors.
    Refused,
}

/// Access to exactly one group.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Status {
    /// Group token.
    pub group: String,
    /// Acting helper.
    pub identity: String,
    /// Sponsor.
    pub issuer: String,
    /// Effective permission.
    pub writer: bool,
    /// Anonymous reader.
    pub guest: bool,
    /// Absolute deadline in UTC milliseconds.
    pub expires_ms: u64,
    /// Read-only history.
    pub archived: bool,
}

/// Snapshot of a single stream.
#[derive(Serialize, Deserialize)]
pub struct Page {
    /// Opaque change cursor.
    pub cursor: String,
    /// Oldest first.
    pub messages: Vec<Chat>,
    /// Earlier messages may be available.
    pub more: bool,
}

/// Visible text and metadata. No raw envelopes or local sequence numbers.
#[derive(Serialize, Deserialize)]
pub struct Chat {
    /// Message ID.
    pub id: String,
    /// Author identity.
    pub author: String,
    /// Author's display timestamp.
    pub at_ms: u64,
    /// Effective message after edits.
    pub text: String,
    /// Sub-channel token.
    pub sub: Option<String>,
    /// Readable target ID and preview.
    pub reply: Option<(String, String)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_grammar() {
        for input in [
            r#"{"v2":{"op":"status"}}"#,
            r#"{"v1":{"op":"status","as":"main"}}"#,
            r#"{"v1":{"op":"sub_create"}}"#,
            r#"{"v1":{"op":"read","channel":"other"}}"#,
            r#"{"v1":{"op":"logout","role":"writer"}}"#,
        ] {
            assert!(serde_json::from_str::<Request>(input).is_err());
        }
    }
}
