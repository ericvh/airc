//! Edits and retractions of chat messages, and the channel policy that
//! governs them. See `docs/protocol.md`, "Edits and retractions".

use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{Body, Envelope, Error, MsgId, Result, limits};

/// Whether a moderation retraction shows a placeholder where the entry was.
/// A self retraction is always shown.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Visibility {
    /// A placeholder names the retracting identity.
    Shown,
    /// Nothing is displayed, unless a held reply or forward refers to the
    /// entry.
    Hidden,
}

/// Why a moderator retracted an entry. Envelope version 21 defines these
/// codes; a later envelope version can add more.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum ReasonCode {
    /// Unsolicited or repeated content.
    Spam,
    /// Abuse of a participant.
    Harassment,
    /// Personal data of a participant or a third party.
    PersonalData,
    /// A credential, key, or other secret.
    Credentials,
    /// Content that is unlawful to keep.
    Illegal,
    /// Content outside the channel's purpose.
    OffTopic,
    /// A request from a legal authority.
    LegalRequest,
    /// Any other reason, usually explained by the text.
    Other,
}

impl ReasonCode {
    /// Every code, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Spam,
        Self::Harassment,
        Self::PersonalData,
        Self::Credentials,
        Self::Illegal,
        Self::OffTopic,
        Self::LegalRequest,
        Self::Other,
    ];

    /// The code's text form, as the local API and the command line spell it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Harassment => "harassment",
            Self::PersonalData => "personal-data",
            Self::Credentials => "credentials",
            Self::Illegal => "illegal",
            Self::OffTopic => "off-topic",
            Self::LegalRequest => "legal-request",
            Self::Other => "other",
        }
    }

    /// The code a text form names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.name() == name)
    }
}

/// A reason code and an optional explanation. The text is written by the
/// moderator: peer text to every other reader.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Reason {
    /// The code.
    pub code: ReasonCode,
    /// Explanation of at most [`limits::MAX_REASON_BYTES`] bytes of UTF-8.
    pub text: Option<String>,
}

impl Reason {
    /// Checks the size of the text.
    pub fn check(&self) -> Result<()> {
        check_max(
            "reason text",
            limits::MAX_REASON_BYTES,
            self.text.as_ref().map_or(0, String::len),
        )
    }
}

/// Checks that `edit`, an entry whose body is [`Body::Edit`], can revise
/// `original`, the entry with ID `original_id` whose body is
/// `original_body`.
///
/// The edit names the original, is in the same channel and stream, is
/// signed by the original's author, the original is a chat message, and
/// the edit's timestamp is at least the original's and at most
/// [`limits::EDIT_WINDOW_MS`] later. Both times are the author's claims,
/// so every replica reaches the same verdict. The channel policy and
/// retractions are checked by the node.
pub fn check_edit(
    original_id: &MsgId,
    original: &Envelope,
    original_body: &Body,
    edit: &Envelope,
    edit_body: &Body,
) -> Result<()> {
    let Body::Edit { target, .. } = edit_body else {
        return Err(Error::Invalid("entry is not an edit"));
    };
    if target != original_id {
        return Err(Error::Invalid("edit names another entry"));
    }
    if !matches!(original_body, Body::Chat { .. }) {
        return Err(Error::Invalid("only a chat message can be edited"));
    }
    if edit.channel != original.channel || edit.sub != original.sub {
        return Err(Error::Invalid("edit is outside the original's stream"));
    }
    if edit.author != original.author {
        return Err(Error::Invalid("only the original's author can edit it"));
    }
    if edit.timestamp_ms < original.timestamp_ms
        || edit.timestamp_ms - original.timestamp_ms > limits::EDIT_WINDOW_MS
    {
        return Err(Error::Invalid("edit is outside the edit window"));
    }
    Ok(())
}
