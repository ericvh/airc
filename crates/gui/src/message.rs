use std::sync::Arc;

use airc_daemon::api::Message;
use jiff::tz::TimeZone;

use crate::icons::{Control, Icon};
use egui::{Align2, Color32, FontId, Galley, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{
    self, ACCENT, BORDER, MUTED, SELECTED, SURFACE, TEXT, WARNING, caption, literal, short,
};

pub(crate) const INSET: f32 = 20.0;
const TEXT_LEFT: f32 = 60.0;
const ACTION_GUTTER: f32 = 64.0;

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
    author: Option<Arc<Galley>>,
    at: Arc<Galley>,
    body: Arc<Galley>,
    initial: Option<char>,
    reference: Option<&'static str>,
    pub height: f32,
}

impl Row {
    pub(super) fn layout(
        ui: &Ui,
        message: &Message,
        name: Option<&str>,
        width: f32,
        continued: bool,
        zone: &TimeZone,
    ) -> Self {
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let author_name = name.unwrap_or_else(|| short(&message.author));
        let initial = name
            .and_then(|name| name.chars().next())
            .map(|initial| initial.to_ascii_uppercase());
        let author = (!continued).then(|| {
            single_line(
                ui,
                author_name.to_owned(),
                14.0,
                TEXT,
                (width - 235.0).max(54.0),
            )
        });
        let at = ui.painter().layout_no_wrap(
            theme::timestamp(message.timestamp_ms).map_or_else(
                || "—".into(),
                |stamp| {
                    stamp
                        .to_zoned_datetime(zone.clone())
                        .strftime("%H:%M")
                        .to_string()
                },
            ),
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
            (width
                - TEXT_LEFT
                - INSET
                - if card { 24.0 } else { 0.0 }
                - if continued { ACTION_GUTTER } else { 0.0 })
            .max(40.0),
        );
        let height = body.size().y
            + if continued { 8.0 } else { 35.0 }
            + if card { 30.0 } else { 0.0 }
            + if reference.is_some() { 22.0 } else { 0.0 }
            + if continued && matches!(presentation.style, RowStyle::Event) {
                17.0
            } else {
                0.0
            };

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
        let continued = self.author.is_none();
        let hover = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
        let keyboard = ui.memory(|memory| {
            memory.has_focus(id.with("info")) || memory.has_focus(id.with("reply"))
        });
        let reveal = hover || keyboard;
        let can_show_reply = can_reply && message.kind != "sealed";
        let top = rect.top() + if continued { 3.0 } else { 9.0 };
        let left = rect.left() + TEXT_LEFT;
        let card = matches!(self.presentation.style, RowStyle::Card);
        let event = matches!(self.presentation.style, RowStyle::Event);

        if message.addressed {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(8.0, 2.0)), 6.0, SELECTED);
            ui.painter().rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 8.0, top),
                    vec2(2.0, (rect.bottom() - top - 4.0).max(3.0)),
                ),
                1.0,
                ACCENT,
            );
        } else if reveal {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(8.0, 2.0)), 6.0, SURFACE);
        }

        let header = if let Some(author) = &self.author {
            let avatar =
                Rect::from_min_size(pos2(rect.left() + INSET, top + 1.0), vec2(28.0, 28.0));
            ui.painter()
                .rect_filled(avatar, 7.0, if card { SELECTED } else { BORDER });
            let tone = if card { ACCENT } else { TEXT };
            if let Some(initial) = self.initial {
                ui.painter().text(
                    avatar.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    FontId::proportional(13.0),
                    tone,
                );
            } else {
                Icon::Person.paint(ui.painter(), avatar.center(), 17.0, tone);
            }
            ui.painter().galley(pos2(left, top), author.clone(), TEXT);
            ui.painter().galley(
                pos2(left + author.size().x + 9.0, top + 1.0),
                self.at.clone(),
                MUTED,
            );
            let identity = ui.interact(
                Rect::from_min_size(pos2(left, top), author.size()),
                id.with("author"),
                egui::Sense::hover(),
            );
            identity.on_hover_ui(|ui| {
                let kind = message.author_kind.as_deref().unwrap_or("unspecified");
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
                let x = left + author.size().x + self.at.size().x + 19.0;
                if rect.right() - INSET - x >= 125.0 {
                    ui.painter().text(
                        pos2(x, top + 1.0),
                        Align2::LEFT_TOP,
                        self.presentation.label,
                        FontId::proportional(11.5),
                        MUTED,
                    );
                }
            }
            21.0
        } else {
            if reveal {
                ui.painter().galley(
                    pos2(left - self.at.size().x - 9.0, top + 1.0),
                    self.at.clone(),
                    MUTED,
                );
            }
            if event {
                ui.painter().text(
                    pos2(left, top),
                    Align2::LEFT_TOP,
                    self.presentation.label,
                    FontId::proportional(11.5),
                    MUTED,
                );
            }
            if event { 17.0 } else { 0.0 }
        };

        let y = top + header;
        let body_right = rect.right() - INSET - if continued { ACTION_GUTTER } else { 0.0 };
        if card {
            let frame = Rect::from_min_max(pos2(left, y), pos2(body_right, rect.bottom() - 3.0));
            ui.painter().rect(
                frame,
                7.0,
                SURFACE,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            ui.painter().text(
                pos2(left + 11.0, y + 4.0),
                Align2::LEFT_TOP,
                self.presentation.label,
                FontId::proportional(13.0),
                self.presentation.tone,
            );
        }
        let start = if card {
            pos2(left + 11.0, y + 22.0)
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
            let pos = pos2(start.x, start.y + self.body.size().y + 1.0);
            let target_rect = Rect::from_min_size(pos, vec2((body_right - pos.x).min(160.0), 19.0));
            if ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(target_rect).layout(
                        egui::Layout::left_to_right(egui::Align::Center)
                            .with_main_align(egui::Align::Min),
                    ),
                    |ui| ui.add(egui::Link::new(RichText::new(label).small().color(ACCENT))),
                )
                .inner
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

        let right = rect.right() - INSET;
        let button_y = rect.top() + 2.0;
        let show_action = |icon: Icon, x, key, label| {
            let bounds = Rect::from_min_size(pos2(x, button_y), vec2(28.0, 21.0));
            icon.control(
                ui,
                bounds,
                Control {
                    id: id.with(key),
                    label,
                    visible: reveal,
                    selected: false,
                },
            )
        };
        if show_action(Icon::Info, right - 28.0, "info", "Message details").clicked() {
            action = Some(Action::Inspect(message.id.clone()));
        }
        if can_show_reply
            && show_action(
                Icon::Reply,
                right - 58.0,
                "reply",
                "Reply in this conversation",
            )
            .clicked()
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
