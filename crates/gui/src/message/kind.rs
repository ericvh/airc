//! Message kinds and their row presentation.

use std::borrow::Cow;
use std::collections::HashMap;

use airc_api::api::{Message, MessageKind, Reason, RetractionKind};
use egui::Color32;

use crate::theme::{MUTED, TEXT, WARNING, accent, literal, literal_text};

use super::details;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Chat,
    Forward,
    Request,
    Progress,
    Result,
    Cancel,
    Card,
    /// An author's first card in a channel.
    Joined,
    Membership,
    Contract,
    Quorum,
    Subchannel,
    Mention,
    Sealed,
    /// A retracted message: a placeholder names who retracted it.
    Retracted,
    /// A moderation notice whose retraction holds.
    ModerationNotice,
    Unknown,
}

impl Kind {
    pub(super) fn of(message: &Message) -> Self {
        match message.kind {
            MessageKind::Chat => Self::Chat,
            MessageKind::Forward => Self::Forward,
            MessageKind::Request => Self::Request,
            MessageKind::Progress => Self::Progress,
            MessageKind::Result => Self::Result,
            MessageKind::Cancel => Self::Cancel,
            MessageKind::Card if message.first_card => Self::Joined,
            MessageKind::Card => Self::Card,
            MessageKind::Membership => Self::Membership,
            MessageKind::Contract => Self::Contract,
            MessageKind::Quorum => Self::Quorum,
            MessageKind::Subchannel => Self::Subchannel,
            MessageKind::SubMention => Self::Mention,
            MessageKind::Sealed => Self::Sealed,
            MessageKind::Retracted => Self::Retracted,
            MessageKind::ModerationNotice => Self::ModerationNotice,
            MessageKind::Status
            | MessageKind::AttachmentPiece
            | MessageKind::Reaction
            | MessageKind::Unknown => Self::Unknown,
        }
    }

    pub(super) fn presentation(self) -> Presentation {
        match self {
            Self::Chat => Presentation::chat(),
            Self::Forward => Presentation {
                fallback: "Forwarded a message",
                ..Presentation::chat()
            },
            Self::Request => Presentation::card("Task request", accent(), "New task request"),
            Self::Progress => Presentation::card("Task progress", MUTED, "Progress reported"),
            Self::Result => Presentation::card("Task result", TEXT, "Result reported"),
            Self::Cancel => Presentation::card(
                "Task cancelled",
                WARNING,
                "The requester cancelled this task.",
            ),
            Self::Card => Presentation::event("Card", "Updated card"),
            Self::Joined => Presentation::event("Joined", "Joined the channel"),
            Self::Membership => Presentation::event("Membership", "Changed membership"),
            Self::Contract => Presentation::card("Lease activity", accent(), "Contract updated"),
            Self::Quorum => Presentation::card("Quorum activity", accent(), "Quorum state updated"),
            Self::Subchannel => Presentation::event("Sub-channel", "Updated a sub-channel"),
            Self::Mention => Presentation::card(
                "Sub-channel mention",
                accent(),
                "Open the source message in its sub-channel.",
            ),
            Self::Sealed => {
                Presentation::event("Encrypted entry", "Message content is unavailable")
            }
            Self::Retracted => Presentation::event("Retracted", "Message retracted"),
            Self::ModerationNotice => Presentation::card(
                "Moderation notice",
                WARNING,
                "A moderator retracted a message by you or your helper.",
            ),
            Self::Unknown => Presentation::event("Other entry", "Message content is unavailable"),
        }
    }

    pub(super) fn has_message_actions(self) -> bool {
        matches!(
            self,
            Self::Chat | Self::Request | Self::Progress | Self::Result
        )
    }

    pub(super) fn uses_markdown(self) -> bool {
        self.has_message_actions() || self == Self::Forward
    }

    pub(super) fn present<'a>(
        self,
        message: &'a Message,
        names: &HashMap<String, String>,
    ) -> (Presentation, Cow<'a, str>) {
        let presentation = self.presentation();
        let body = match self {
            Self::Mention => Cow::Borrowed(presentation.fallback),
            Self::Retracted => Cow::Owned(literal(&retracted_text(message, names), true)),
            Self::ModerationNotice => Cow::Owned(literal(&notice_text(message), true)),
            Self::Joined => Cow::Borrowed(presentation.fallback),
            Self::Card if !message.text.is_empty() => Cow::Owned(match &message.renamed_from {
                Some(earlier) => format!(
                    "Changed name from {} to {}",
                    literal(earlier, false),
                    literal(&message.text, false)
                ),
                None => format!("Published profile as {}", literal(&message.text, false)),
            }),
            _ if message.text.is_empty() => Cow::Borrowed(presentation.fallback),
            Self::Membership => {
                let named = details::membership_text(&message.text, names);
                Cow::Owned(literal(named.as_deref().unwrap_or(&message.text), true))
            }
            _ if self.uses_markdown() => Cow::Borrowed(message.text.as_str()),
            _ => literal_text(&message.text, true),
        };
        (presentation, body)
    }

    pub(super) fn reference_label(self) -> &'static str {
        match self {
            Self::Chat => "View replied-to message",
            Self::Progress | Self::Result | Self::Cancel => "View task",
            Self::Mention => "Open source message",
            Self::ModerationNotice => "Open retracted message",
            _ => "View related entry",
        }
    }
}

/// The placeholder of a retracted message: who retracted it, by display
/// name where one is known, how, and the public reason, if any. The name
/// and the reason are peer text; the caller escapes the result.
pub(crate) fn retracted_text(message: &Message, names: &HashMap<String, String>) -> String {
    let Some(retraction) = &message.retraction else {
        return "Message retracted".to_owned();
    };
    let by = names.get(&retraction.by).map_or_else(
        || crate::theme::short(&retraction.by).to_owned(),
        Clone::clone,
    );
    let mut text = match retraction.kind {
        RetractionKind::SelfRetraction if retraction.by == message.author => {
            format!("Retracted by {by}")
        }
        RetractionKind::SelfRetraction => format!("Retracted on behalf of the author by {by}"),
        RetractionKind::Moderation => format!("Removed by moderator {by}"),
    };
    if let Some(reason) = &retraction.reason {
        text.push_str(" · ");
        text.push_str(&reason_words(reason));
    }
    text
}

/// What a moderation notice reports, without its links. The reason is peer
/// text; the caller escapes the result.
pub(crate) fn notice_text(message: &Message) -> String {
    let Some(notice) = &message.notice else {
        return message.text.clone();
    };
    format!(
        "A moderator retracted a message by you or your helper. Reason: {}",
        reason_words(&notice.reason)
    )
}

/// A retraction reason in words: its [`reason_label`], then the
/// moderator's explanation, which is peer text.
fn reason_words(reason: &Reason) -> String {
    match &reason.text {
        Some(explanation) => format!("{}: {explanation}", reason_label(&reason.code)),
        None => reason_label(&reason.code).to_owned(),
    }
}

/// The retraction reason codes and their words, in the order a moderator
/// chooses among them.
pub(crate) const REASONS: [(&str, &str); 8] = [
    ("spam", "spam"),
    ("harassment", "harassment"),
    ("personal-data", "personal data"),
    ("credentials", "credentials"),
    ("illegal", "illegal content"),
    ("off-topic", "off topic"),
    ("legal-request", "legal request"),
    ("other", "other"),
];

/// A reason code in words. A code this build does not know is shown as
/// sent.
pub(crate) fn reason_label(code: &str) -> &str {
    REASONS
        .iter()
        .find(|(known, _)| *known == code)
        .map_or(code, |(_, words)| words)
}

#[derive(Clone, Copy)]
pub(super) struct Presentation {
    pub(super) label: &'static str,
    pub(super) tone: Color32,
    pub(super) fallback: &'static str,
    pub(super) style: RowStyle,
}

#[derive(Clone, Copy)]
pub(super) enum RowStyle {
    Chat,
    Card,
    Event,
}

impl Presentation {
    fn chat() -> Self {
        Self {
            label: "",
            tone: TEXT,
            fallback: "",
            style: RowStyle::Chat,
        }
    }

    fn card(label: &'static str, tone: Color32, fallback: &'static str) -> Self {
        Self {
            label,
            tone,
            fallback,
            style: RowStyle::Card,
        }
    }

    fn event(label: &'static str, fallback: &'static str) -> Self {
        Self {
            label,
            tone: MUTED,
            fallback,
            style: RowStyle::Event,
        }
    }
}
