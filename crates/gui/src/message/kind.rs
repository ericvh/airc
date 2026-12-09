//! Message kinds and their row presentation.

use std::borrow::Cow;
use std::collections::HashMap;

use airc_api::api::{Message, MessageKind};
use egui::Color32;

use crate::theme::{ACCENT, MUTED, TEXT, WARNING, literal};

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
    Membership,
    Contract,
    Quorum,
    Subchannel,
    Mention,
    Sealed,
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
            MessageKind::Card => Self::Card,
            MessageKind::Membership => Self::Membership,
            MessageKind::Contract => Self::Contract,
            MessageKind::Quorum => Self::Quorum,
            MessageKind::Subchannel => Self::Subchannel,
            MessageKind::SubMention => Self::Mention,
            MessageKind::Sealed => Self::Sealed,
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
            Self::Request => Presentation::card("Task request", ACCENT, "New task request"),
            Self::Progress => Presentation::card("Task progress", MUTED, "Progress reported"),
            Self::Result => Presentation::card("Task result", TEXT, "Result reported"),
            Self::Cancel => Presentation::card(
                "Task cancelled",
                WARNING,
                "The requester cancelled this task.",
            ),
            Self::Card => Presentation::event("Profile", "Updated participant profile"),
            Self::Membership => Presentation::event("Membership", "Changed membership"),
            Self::Contract => Presentation::card("Lease activity", ACCENT, "Contract updated"),
            Self::Quorum => Presentation::card("Quorum activity", ACCENT, "Quorum state updated"),
            Self::Subchannel => Presentation::event("Sub-channel", "Updated a sub-channel"),
            Self::Mention => Presentation::card(
                "Sub-channel mention",
                ACCENT,
                "Open the source message in its sub-channel.",
            ),
            Self::Sealed => {
                Presentation::event("Encrypted entry", "Message content is unavailable")
            }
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
            Self::Card if !message.text.is_empty() => Cow::Owned(format!(
                "Updated profile to {}",
                literal(&message.text, false)
            )),
            _ if message.text.is_empty() => Cow::Borrowed(presentation.fallback),
            Self::Membership => {
                let named = details::membership_text(&message.text, names);
                Cow::Owned(literal(named.as_deref().unwrap_or(&message.text), true))
            }
            _ if self.uses_markdown() => Cow::Borrowed(message.text.as_str()),
            _ => Cow::Owned(literal(&message.text, true)),
        };
        (presentation, body)
    }

    pub(super) fn reference_label(self) -> &'static str {
        match self {
            Self::Chat => "View replied-to message",
            Self::Progress | Self::Result | Self::Cancel => "View task",
            Self::Mention => "Open source message",
            _ => "View related entry",
        }
    }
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
