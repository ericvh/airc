//! The form of the forward dialog, and the body of a generated invitation.

use airc_api::api::{ChannelKind, Invite, Request, op};
use egui::Ui;

use crate::icons::Icon;
use crate::theme::{self, caption};
use crate::widgets;

use super::multiline;

/// Where to forward a message, and the comment that goes with it.
pub(crate) struct ForwardForm {
    /// Channel of the message forwarded.
    from: String,
    /// The message forwarded.
    message: String,
    /// The conversations it can go to: channel token, title and kind.
    choices: Vec<(String, String, ChannelKind)>,
    /// The index of the chosen conversation in `choices`.
    to: Option<usize>,
    text: String,
}

impl ForwardForm {
    pub fn new(from: String, message: String, choices: Vec<(String, String, ChannelKind)>) -> Self {
        Self {
            from,
            message,
            choices,
            to: None,
            text: String::new(),
        }
    }

    fn request(&self) -> Option<Request> {
        let (channel, _, _) = self.choices.get(self.to?)?;
        Some(Request::MessageForward(op::MessageForward {
            channel: channel.clone(),
            sub: None,
            from: self.from.clone(),
            message: self.message.clone(),
            text: self.text.trim().to_owned(),
            mentions: Vec::new(),
            idem: None,
        }))
    }

    /// Shows the form: the label of its action and the request it sends,
    /// once a conversation is chosen.
    pub fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label("To");
        let chosen = self
            .to
            .and_then(|index| self.choices.get(index))
            .map_or("Choose a conversation", |(_, title, _)| title.as_str());
        egui::ComboBox::from_id_salt("forward-to")
            .width(ui.available_width())
            .selected_text(chosen)
            .show_ui(ui, |ui| {
                let mixed = self
                    .choices
                    .iter()
                    .any(|(_, _, kind)| *kind == ChannelKind::Direct)
                    && self
                        .choices
                        .iter()
                        .any(|(_, _, kind)| *kind == ChannelKind::Group);
                for (index, (_, title, kind)) in self.choices.iter().enumerate() {
                    if mixed {
                        let icon = if *kind == ChannelKind::Direct {
                            Icon::Direct
                        } else {
                            Icon::Channel
                        };
                        ui.selectable_value(&mut self.to, Some(index), (icon.menu_glyph(), title));
                    } else {
                        ui.selectable_value(&mut self.to, Some(index), title);
                    }
                }
            });
        ui.label("Comment (optional)");
        multiline(ui, &mut self.text, "Add a message");
        ui.label(caption(
            "The forward names the original and does not copy it. Members who cannot \
             read its conversation see only that a message was forwarded.",
        ));
        ("Forward", self.request())
    }
}

/// The body of a generated invitation: the token, what it admits, and
/// when it expires.
pub(super) fn invitation(ui: &mut Ui, invite: &Invite) {
    ui.label(
        "Send this invitation to the people you are inviting. Whoever holds it \
         can join, so send it privately.",
    );
    ui.add_space(8.0);
    // The token on one line, cut with an ellipsis, in a box of its own.
    let margin = egui::Margin::symmetric(12, 10);
    widgets::key_box(ui, theme::BACKGROUND, margin, |ui| {
        let token = theme::single_line(
            ui,
            &invite.invite,
            egui::FontId::monospace(crate::typography::monospaced(14.0)),
            theme::TEXT,
            ui.available_width(),
        );
        ui.label(token);
    });
    ui.add_space(6.0);
    ui.label(caption(format!(
        "Admits {} · expires {}",
        if invite.uses == 1 {
            "one participant".to_owned()
        } else {
            format!("{} participants", invite.uses)
        },
        crate::time::utc_minute(invite.expires_ms)
    )));
    ui.add_space(8.0);
}
