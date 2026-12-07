use airc_daemon::api::Message;
use egui::{Align, Frame, Id, Label, Layout, Margin, RichText, Stroke, Ui, text::LayoutJob, vec2};

use super::Kind;
use crate::icons::Icon;
use crate::theme::{self, ACCENT, BACKGROUND, BORDER, TEXT, caption, literal};

#[derive(Default)]
pub(crate) struct Details {
    full_ids: bool,
    copied: Option<(Id, f64)>,
}

impl Details {
    pub(crate) fn show(&mut self, ui: &mut Ui, message: &Message) {
        self.full_ids = crate::commands::full_ids(ui.ctx());
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let category = if presentation.label.is_empty() {
            "Chat"
        } else {
            presentation.label
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(category)
                    .family(theme::bold_family())
                    .size(12.0)
                    .color(presentation.tone),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(caption(theme::time(
                    message.timestamp_ms,
                    "%d %b %Y · %H:%M:%S UTC",
                )));
            });
        });

        let body = if message.text.is_empty() {
            presentation.fallback
        } else {
            &message.text
        };
        if !body.is_empty() {
            Frame::new()
                .fill(BACKGROUND)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    let width = ui.available_width();
                    ui.set_min_width(width);
                    if kind == Kind::Membership
                        && let Some((summary, subject)) = membership_subject(body)
                    {
                        ui.label(literal(summary, true));
                        ui.horizontal(|ui| self.key(ui, subject, "Copy member key"));
                    } else {
                        ui.add(
                            Label::new(crate::markdown::layout(
                                &literal(body, true),
                                width,
                                &crate::typography::Typography::get(ui.ctx()),
                            ))
                            .selectable(true)
                            .wrap(),
                        );
                    }
                });
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Identifiers")
                    .family(theme::bold_family())
                    .size(13.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.full_ids {
                    "Show short IDs"
                } else {
                    "Show full IDs"
                };
                if ui
                    .button(RichText::new(label).small().color(ACCENT))
                    .clicked()
                {
                    self.full_ids = !self.full_ids;
                    crate::commands::set_full_ids(ui.ctx(), self.full_ids);
                }
            });
        });
        identifier_group(ui, |ui| {
            self.identifier(ui, "Author", Some((&message.author, "Copy author key")));
            row_separator(ui);
            self.identifier(
                ui,
                "Accountable owner",
                (message.owner != message.author).then_some((&message.owner, "Copy owner key")),
            );
            row_separator(ui);
            self.identifier(ui, "Message ID", Some((&message.id, "Copy message ID")));
        });

        if let Some(kind) = &message.author_kind {
            ui.label(caption(format!("Owner claims {}", literal(kind, false))));
        }

        if !message.attachments.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Attachments")
                    .family(theme::bold_family())
                    .size(13.0),
            );
            identifier_group(ui, |ui| {
                for (index, attachment) in message.attachments.iter().enumerate() {
                    if index != 0 {
                        row_separator(ui);
                    }
                    ui.push_id(index, |ui| {
                        let name =
                            literal(attachment.name.as_deref().unwrap_or("Attachment"), false);
                        self.identifier(ui, &name, Some((&attachment.blob, "Copy attachment ID")));
                    });
                }
            });
        }
    }

    fn identifier(&mut self, ui: &mut Ui, name: &str, field: Option<(&str, &str)>) {
        Frame::new()
            .inner_margin(Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    column(ui, 110.0, Label::new(caption(name)).truncate());
                    if let Some((value, action)) = field {
                        self.key(ui, value, action);
                    } else {
                        column(
                            ui,
                            ui.available_width(),
                            Label::new(caption("Same as author")),
                        );
                    }
                });
            });
    }

    fn key(&mut self, ui: &mut Ui, value: &str, action: &str) {
        let width = ui.available_width() - 30.0 - ui.spacing().item_spacing.x;
        let safe_value = literal(value, false);
        let display = if self.full_ids {
            safe_value
        } else {
            abbreviated(&safe_value)
        };
        let mut job = LayoutJob::simple(
            display,
            egui::TextStyle::Monospace.resolve(ui.style()),
            TEXT,
            width,
        );
        job.wrap.break_anywhere = true;
        job.wrap.max_rows = if self.full_ids { usize::MAX } else { 1 };
        column(ui, width, Label::new(job).selectable(true).wrap());
        self.copy(ui, action, value);
    }

    fn copy(&mut self, ui: &mut Ui, action: &str, value: &str) {
        let id = ui.make_persistent_id(action);
        let now = ui.input(|input| input.time);
        let copied = self
            .copied
            .is_some_and(|(button, until)| button == id && now < until);
        let (icon, label) = if copied {
            (Icon::Check, "Copied")
        } else {
            (Icon::Copy, action)
        };
        if icon.button(ui, id, label, true, copied).clicked() {
            ui.ctx().copy_text(value.to_owned());
            self.copied = Some((id, now + 1.5));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(1500));
        }
    }
}

fn column(ui: &mut Ui, width: f32, label: Label) {
    ui.allocate_ui_with_layout(
        vec2(width, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(label.halign(Align::Min));
        },
    );
}

/// The text of a membership entry with the display name of its subject in
/// place of the key, when `names` holds one.
pub(super) fn membership_text(
    body: &str,
    names: &std::collections::HashMap<String, String>,
) -> Option<String> {
    let (summary, subject) = membership_subject(body)?;
    Some(format!("{summary} {}", names.get(subject)?))
}

pub(super) fn membership_subject(body: &str) -> Option<(&str, &str)> {
    let (summary, subject) = body.rsplit_once(' ')?;
    let (suite, key) = subject.split_once(':')?;
    (suite.len() == 4 && key.len() >= 64 && airc_daemon::text::parse_identity(subject).is_some())
        .then_some((summary, subject))
}

fn identifier_group(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) {
    Frame::new()
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            rows(ui);
        });
}

fn row_separator(ui: &mut Ui) {
    let width = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(width, 1.0));
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, BORDER),
    );
}

fn abbreviated(value: &str) -> String {
    if value.len() > 26
        && let (Some(start), Some(end)) = (value.get(..16), value.get(value.len() - 8..))
    {
        format!("{start}…{end}")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, Modifiers, OutputCommand, PointerButton, RawInput};

    #[test]
    fn identifier_preview_keeps_the_prefix_and_suffix() {
        assert_eq!(
            abbreviated("0001:8df7bd84a30b767c724b786afc6cb807178cf4c3bce18729348dec563c53e9c4"),
            "0001:8df7bd84a30…3c53e9c4"
        );
        assert_eq!(abbreviated("msg:1234"), "msg:1234");
    }

    #[test]
    fn copy_control_returns_the_full_identifier() {
        let mut details = Details::default();
        let ctx = Context::default();
        let value = format!("msg:01{}", "abc123".repeat(11));
        let mut frame = |events| {
            let mut id = Id::NULL;
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        id = ui.make_persistent_id("Copy message ID");
                        details.copy(ui, "Copy message ID", &value);
                    });
                },
            );
            output.textures_delta.clear();
            (id, output.platform_output.commands)
        };
        let (id, _) = frame(Vec::new());
        let pos = ctx.read_response(id).unwrap().rect.center();
        let pointer = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };

        frame(vec![Event::PointerMoved(pos), pointer(true)]);
        let (_, commands) = frame(vec![pointer(false)]);
        assert_eq!(commands, [OutputCommand::CopyText(value)]);
        assert!(details.copied.is_some());
    }

    #[test]
    fn membership_subject_separates_only_a_trailing_key() {
        let key = format!("0001:{}", "ab".repeat(32));
        assert_eq!(
            membership_subject(&format!("granted writer with full history to {key}")),
            Some(("granted writer with full history to", key.as_str()))
        );
        assert_eq!(membership_subject("changed keys"), None);
        let names = std::collections::HashMap::from([(key.clone(), "Sam".to_owned())]);
        assert_eq!(
            membership_text(&format!("removed {key}"), &names).as_deref(),
            Some("removed Sam")
        );
        assert_eq!(
            membership_text(&format!("removed {key}"), &std::collections::HashMap::new()),
            None
        );
        assert_eq!(
            membership_subject(&format!("created channel '{key}'")),
            None
        );
    }
}
