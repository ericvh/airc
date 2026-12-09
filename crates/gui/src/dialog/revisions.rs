//! Editing and retracting chat messages, and the list of a message's
//! revisions (ADR 0035).

use airc_api::api::{Request, Revisions, Visibility};
use egui::{RichText, Ui};

use crate::theme::{self, MUTED, TEXT, caption, literal};

use super::multiline;

/// The reason codes of a moderation retraction, in the order offered.
pub(crate) const REASONS: [&str; 8] = [
    "spam",
    "harassment",
    "personal-data",
    "credentials",
    "illegal",
    "off-topic",
    "legal-request",
    "other",
];

/// The most bytes a moderator's explanation holds.
const REASON_TEXT: usize = 512;

/// A new text for one of the reader's own chat messages.
pub(crate) struct EditForm {
    pub channel: String,
    pub message: String,
    pub text: String,
    /// The members the text can address, for its mentions.
    pub people: Vec<(String, String)>,
}

impl EditForm {
    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(caption(
            "Readers see the new text and an edited marker. Earlier text stays in the \
             channel's history: retract a message that holds something sensitive.",
        ));
        multiline(ui, &mut self.text, "Message");
        let text = self.text.trim_end();
        (
            "Save edit",
            (!text.trim().is_empty()).then(|| Request::MessageEdit {
                channel: self.channel.clone(),
                message: self.message.clone(),
                text: text.to_owned(),
                mentions: crate::mention::mentioned(text, &self.people),
                idem: None,
            }),
        )
    }
}

/// A retraction of a chat message: the reader's own, or one a moderator
/// removes with a reason.
pub(crate) struct RetractForm {
    pub channel: String,
    pub message: String,
    pub moderation: bool,
    pub visibility: Visibility,
    pub reason: &'static str,
    pub reason_text: String,
    pub public: bool,
}

impl RetractForm {
    pub(crate) fn new(channel: String, message: String, moderation: bool) -> Self {
        Self {
            channel,
            message,
            moderation,
            visibility: Visibility::Shown,
            reason: "other",
            reason_text: String::new(),
            public: false,
        }
    }

    pub(super) fn title(&self) -> &'static str {
        if self.moderation {
            "Remove message"
        } else {
            "Retract message"
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(caption(
            "Peers that hold the retraction discard the message's content, edits, \
             attachments, and reactions. Copies already read are not recalled.",
        ));
        if !self.moderation {
            return (
                "Retract",
                Some(Request::MessageRetract {
                    channel: self.channel.clone(),
                    message: self.message.clone(),
                    visibility: Visibility::Shown,
                    reason: None,
                    reason_text: None,
                    public: false,
                    idem: None,
                }),
            );
        }
        ui.label("Placeholder");
        logicraft_ui::segments(
            ui,
            &mut self.visibility,
            &[
                (Visibility::Shown, "Shown", ""),
                (Visibility::Hidden, "Hidden", ""),
            ],
        );
        ui.label(caption(match self.visibility {
            Visibility::Shown => "Members see a placeholder that names you.",
            Visibility::Hidden => {
                "Nothing is shown, unless a reply or forward refers to the message."
            }
        }));
        ui.label("Reason");
        egui::ComboBox::from_id_salt("retract-reason")
            .selected_text(crate::message::reason_label(self.reason))
            .show_ui(ui, |ui| {
                for code in REASONS {
                    ui.selectable_value(&mut self.reason, code, crate::message::reason_label(code));
                }
            });
        multiline(ui, &mut self.reason_text, "Explanation (optional)");
        let long = self.reason_text.trim().len() > REASON_TEXT;
        if long {
            ui.label(
                RichText::new(format!(
                    "The explanation holds at most {REASON_TEXT} bytes."
                ))
                .color(theme::ERROR),
            );
        }
        crate::widgets::toggle(ui, &mut self.public, "Show the reason to every member");
        ui.label(caption(
            "The author is told the reason in your direct channel in any case.",
        ));
        let text = self.reason_text.trim();
        (
            "Remove",
            (!long).then(|| Request::MessageRetract {
                channel: self.channel.clone(),
                message: self.message.clone(),
                visibility: self.visibility,
                reason: Some(self.reason.to_owned()),
                reason_text: (!text.is_empty()).then(|| text.to_owned()),
                public: self.public,
                idem: None,
            }),
        )
    }
}

/// The revisions of a message, oldest first: the original, then each edit.
pub(super) fn revisions(ui: &mut Ui, revisions: &Revisions) {
    let last = revisions.items.len().saturating_sub(1);
    for (index, revision) in revisions.items.iter().enumerate() {
        let when = theme::time(revision.timestamp_ms, "%Y-%m-%d %H:%M:%S UTC");
        let label = match index {
            0 => format!("Original · {when}"),
            index if index == last => format!("Edit {index}, in force · {when}"),
            index => format!("Edit {index} · {when}"),
        };
        ui.label(RichText::new(label).small().color(MUTED));
        ui.label(RichText::new(literal(&revision.text, true)).color(TEXT));
        ui.add_space(6.0);
    }
}
