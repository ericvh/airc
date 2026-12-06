use std::sync::Arc;

use airc_daemon::api::Message;
use egui::{Align2, Color32, FontId, Galley, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{
    self, ACCENT, BORDER, MUTED, SELECTED, SURFACE, TEXT, WARNING, caption, literal, short,
};

pub(crate) const INSET: f32 = 20.0;
const TEXT_LEFT: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Chat,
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
    fn of(message: &Message) -> Self {
        match message.kind.as_str() {
            "chat" => Self::Chat,
            "request" => Self::Request,
            "progress" => Self::Progress,
            "result" => Self::Result,
            "cancel" => Self::Cancel,
            "card" => Self::Card,
            "membership" => Self::Membership,
            "contract" => Self::Contract,
            "quorum" => Self::Quorum,
            "subchannel" => Self::Subchannel,
            "sub_mention" => Self::Mention,
            "sealed" => Self::Sealed,
            _ => Self::Unknown,
        }
    }

    fn presentation(self) -> Presentation {
        match self {
            Self::Chat => Presentation::chat(),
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
}

#[derive(Clone, Copy)]
struct Presentation {
    label: &'static str,
    tone: Color32,
    fallback: &'static str,
    style: RowStyle,
}

#[derive(Clone, Copy)]
enum RowStyle {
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

pub(crate) enum Action {
    Reply(String),
    Inspect(String),
    Reference { sub: Option<String>, id: String },
}

pub(crate) struct Row {
    presentation: Presentation,
    author: Arc<Galley>,
    at: Arc<Galley>,
    body: Arc<Galley>,
    initial: char,
    reference: Option<&'static str>,
    pub height: f32,
}

impl Row {
    pub(super) fn layout(ui: &Ui, message: &Message, name: Option<&str>, width: f32) -> Self {
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let author_name = name.unwrap_or_else(|| short(&message.author));
        let initial = author_name
            .chars()
            .next()
            .unwrap_or('?')
            .to_ascii_uppercase();
        let author = single_line(
            ui,
            author_name.to_owned(),
            13.5,
            TEXT,
            (width - 235.0).max(54.0),
        );
        let at = ui.painter().layout_no_wrap(
            theme::time(message.timestamp_ms, "%d %b, %H:%M"),
            FontId::proportional(11.5),
            MUTED,
        );
        let body = match kind {
            Kind::Mention => presentation.fallback.to_owned(),
            Kind::Card if !message.text.is_empty() => {
                format!("Updated profile to {}", literal(&message.text, false))
            }
            _ if message.text.is_empty() => presentation.fallback.to_owned(),
            _ => literal(&message.text, true),
        };
        let reference = message.refers_to.as_ref().map(|_| match kind {
            Kind::Chat => "View replied-to message",
            Kind::Progress | Kind::Result | Kind::Cancel => "View task",
            Kind::Mention => "Open source message",
            _ => "View related entry",
        });
        let card = matches!(presentation.style, RowStyle::Card);
        let body = ui.painter().layout(
            body,
            FontId::proportional(if matches!(presentation.style, RowStyle::Event) {
                13.0
            } else {
                14.0
            }),
            if matches!(presentation.style, RowStyle::Event) {
                MUTED
            } else {
                TEXT
            },
            (width - TEXT_LEFT - INSET - if card { 24.0 } else { 0.0 }).max(40.0),
        );
        let height = (34.0
            + body.size().y
            + if card { 33.0 } else { 0.0 }
            + if reference.is_some() { 27.0 } else { 0.0 })
        .max(54.0);
        Self {
            presentation,
            author,
            at,
            body,
            initial,
            reference,
            height,
        }
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        message: &Message,
        can_reply: bool,
    ) -> Option<Action> {
        let id = ui.make_persistent_id(&message.id);
        let hover = ui.rect_contains_pointer(rect);
        let can_show_reply = can_reply && message.kind != "sealed";
        let top = rect.top() + 8.0;
        let left = rect.left() + TEXT_LEFT;
        let card = matches!(self.presentation.style, RowStyle::Card);
        let event = matches!(self.presentation.style, RowStyle::Event);

        if message.addressed {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(8.0, 2.0)), 6.0, SELECTED);
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(rect.left() + 8.0, top), vec2(2.0, self.height - 16.0)),
                1.0,
                ACCENT,
            );
        } else if hover {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(8.0, 2.0)), 6.0, SURFACE);
        }

        let avatar = Rect::from_min_size(pos2(rect.left() + INSET, top + 1.0), vec2(28.0, 28.0));
        ui.painter()
            .rect_filled(avatar, 7.0, if card { SELECTED } else { BORDER });
        ui.painter().text(
            avatar.center(),
            Align2::CENTER_CENTER,
            self.initial,
            FontId::proportional(13.0),
            if card { ACCENT } else { TEXT },
        );
        ui.painter()
            .galley(pos2(left, top), self.author.clone(), TEXT);
        ui.painter().galley(
            pos2(left + self.author.size().x + 9.0, top + 1.0),
            self.at.clone(),
            MUTED,
        );
        let kind = message.author_kind.as_deref().unwrap_or("unspecified");
        let identity = ui.interact(
            Rect::from_min_size(pos2(left, top), self.author.size()),
            id.with("author"),
            egui::Sense::hover(),
        );
        identity.on_hover_ui(|ui| {
            ui.label(RichText::new("Author").strong());
            ui.monospace(&message.author);
            ui.label(RichText::new("Accountable owner").strong());
            ui.monospace(&message.owner);
            ui.label(format!("Kind asserted by owner · {}", literal(kind, false)));
            ui.label(caption(theme::time(
                message.timestamp_ms,
                "%Y-%m-%d %H:%M:%S UTC",
            )));
        });

        if event {
            let position = pos2(
                left + self.author.size().x + self.at.size().x + 19.0,
                top + 1.0,
            );
            let available = rect.right() - INSET - position.x;
            if available >= 80.0 {
                ui.painter().text(
                    position,
                    Align2::LEFT_TOP,
                    self.presentation.label,
                    FontId::proportional(11.5),
                    MUTED,
                );
            }
        }

        let y = top + 20.0;
        if card {
            let frame = Rect::from_min_max(
                pos2(left, y),
                pos2(rect.right() - INSET, rect.bottom() - 6.0),
            );
            ui.painter().rect(
                frame,
                7.0,
                theme::BACKGROUND,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            ui.painter().text(
                pos2(left + 12.0, y + 8.0),
                Align2::LEFT_TOP,
                self.presentation.label,
                FontId::proportional(13.0),
                self.presentation.tone,
            );
        }
        let start = if card {
            pos2(left + 12.0, y + 29.0)
        } else {
            pos2(left, y)
        };
        ui.push_id(id, |ui| {
            ui.put(
                Rect::from_min_size(start, self.body.size()),
                egui::Label::new(self.body.clone()).selectable(true),
            );
        });

        let mut action = None;
        if let Some((label, target)) = self.reference.zip(message.refers_to.as_ref()) {
            let link = Rect::from_min_size(
                pos2(start.x, start.y + self.body.size().y + 1.0),
                vec2(158.0, 24.0),
            );
            if ui
                .put(
                    link,
                    egui::Button::new(RichText::new(label).small().color(ACCENT)).frame(false),
                )
                .clicked()
            {
                action = Some(Action::Reference {
                    sub: (message.kind == "sub_mention")
                        .then(|| message.sub.clone())
                        .flatten(),
                    id: target.clone(),
                });
            }
        }

        // Paint controls on hover or focus, with stable keyboard targets.
        let right = rect.right() - INSET;
        let show_action = |ui: &mut Ui, x, label, description| {
            let bounds = Rect::from_min_size(pos2(x, top - 3.0), vec2(48.0, 23.0));
            let response = ui.interact(bounds, id.with(label), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), description)
            });
            if hover || response.has_focus() {
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(bounds, 5.0, theme::HOVER);
                }
                ui.painter().text(
                    bounds.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(12.0),
                    MUTED,
                );
            }
            response.on_hover_text(description)
        };
        if show_action(ui, right - 48.0, "Info", "Message details").clicked() {
            action = Some(Action::Inspect(message.id.clone()));
        }
        if can_show_reply
            && show_action(ui, right - 100.0, "Reply", "Reply in this conversation").clicked()
        {
            action = Some(Action::Reply(message.id.clone()));
        }
        action
    }
}

fn single_line(ui: &Ui, text: String, size: f32, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

pub(crate) fn inspect(ui: &mut Ui, message: &Message) {
    let presentation = Kind::of(message).presentation();
    if !presentation.label.is_empty() {
        ui.label(
            RichText::new(presentation.label)
                .strong()
                .color(presentation.tone),
        );
    }
    ui.label(caption(theme::time(
        message.timestamp_ms,
        "%Y-%m-%d %H:%M:%S UTC",
    )));
    ui.label(caption("Author"));
    ui.monospace(&message.author);
    ui.label(caption("Accountable owner"));
    ui.monospace(&message.owner);
    if let Some(kind) = &message.author_kind {
        ui.label(caption(format!("Owner claims {}", literal(kind, false))));
    }
    ui.separator();
    ui.label(literal(&message.text, true));
    if ui.button("Copy message ID").clicked() {
        ui.ctx().copy_text(message.id.clone());
    }
}
