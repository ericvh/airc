mod details;

use std::{collections::HashMap, sync::Arc};

use airc_daemon::api::{EmojiReaction, Message, MessageActivity};
use jiff::tz::TimeZone;

use crate::icons::{Control, Icon};
use crate::typography::Typography;
use crate::{emoji, identifiers, previews};
use egui::{Align2, Color32, FontId, Galley, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{
    self, ACCENT, BORDER, MESSAGE_HOVER, MESSAGE_MARK, MESSAGE_TARGET, MUTED, SURFACE, TEXT,
    TOOLBAR, WARNING, caption, literal, short,
};
pub(crate) use details::Details;

pub(crate) const INSET: f32 = 20.0;
const TEXT_LEFT: f32 = 66.0;
const ACTION_GUTTER: f32 = 96.0;
/// A card: where its label and its text start below the top of its frame,
/// the space kept below the frame, and the height all of it adds to a row.
const CARD_LABEL: f32 = 9.0;
const CARD_TEXT: f32 = 31.0;
const CARD_BELOW: f32 = 7.0;
const CARD_HEIGHT: f32 = CARD_TEXT + CARD_BELOW + 7.0;
/// The height of the line that links an entry to the one it refers to.
const REFERENCE_HEIGHT: f32 = 22.0;

/// The space kept clear at the right of a row's text. A wide row keeps
/// its text out from under the actions that appear on hover; a narrow one,
/// as in a thread pane, gives the width to the text.
fn gutter(width: f32) -> f32 {
    if width < 520.0 { 0.0 } else { ACTION_GUTTER }
}
const AVATAR_OVERSHOOT: f32 = 1.0;
const ACTION_WIDTH: f32 = 28.0;
const ACTION_HEIGHT: f32 = 25.0;
const FOOTER_HEIGHT: f32 = 29.0;
/// Cap height of the author font as a fraction of its size.
const CAP_HEIGHT: f32 = 0.72;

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
    /// Open the direct channel with the author of a message.
    Direct(String),
    /// Open the profile of the author of a message.
    Person(String),
    Reference {
        id: String,
    },
    React {
        id: String,
        emoji: String,
        active: bool,
    },
}

pub(crate) struct Row {
    presentation: Presentation,
    author: Option<Arc<Galley>>,
    at: Arc<Galley>,
    body: Arc<Galley>,
    /// Where the labels of the body's links are, relative to the body. A
    /// label that wraps has one rectangle per line.
    links: Vec<(Rect, crate::markdown::Link)>,
    /// The author's display name, for initials when it has no picture.
    name: Option<String>,
    header: Option<Header>,
    reference: Option<&'static str>,
    pub height: f32,
    activity: Option<RowActivity>,
    attachments: previews::Layout,
}

/// Vertical offsets of the author line, relative to the top of the row's
/// content. The avatar's top meets the author's cap height and its bottom
/// meets the baseline of the first line of a plain body.
#[derive(Clone, Copy)]
struct Header {
    at: f32,
    avatar: f32,
    size: f32,
}

impl Header {
    fn measure(ui: &Ui, author: &Galley, at: &Galley, typography: &Typography) -> Self {
        let mut probe = egui::text::LayoutJob::default();
        probe.append("x", 0.0, typography.body(TEXT));
        let probe = ui.painter().layout_job(probe);
        let author_size = typography.author_size();
        let author_baseline = baseline(author, author_size);
        let avatar = (author_baseline - CAP_HEIGHT * author_size).round();
        let body_baseline = typography.author_line() + baseline(&probe, typography.size);
        // The avatar reaches a point past the top of the name and past
        // the baseline of the text: its round corners make it look shorter
        // than the two lines.
        let size = (body_baseline - avatar).round() + 2.0 * AVATAR_OVERSHOOT;
        Self {
            at: author_baseline - baseline(at, typography.time_size()),
            avatar: avatar - AVATAR_OVERSHOOT,
            size,
        }
    }
}

/// The area of each link's label in `galley`, one rectangle per line the
/// label is on.
fn link_rects(
    galley: &Galley,
    links: Vec<crate::markdown::Link>,
) -> Vec<(Rect, crate::markdown::Link)> {
    use egui::text::CCursor;
    let text = galley.text();
    let mut areas = Vec::new();
    for link in links {
        let Some(before) = text.get(..link.label.start) else {
            continue;
        };
        let Some(label) = text.get(link.label.clone()) else {
            continue;
        };
        let first = before.chars().count();
        let mut line: Option<Rect> = None;
        for index in first..first + label.chars().count() {
            let from = galley.pos_from_cursor(CCursor::new(index));
            let to = galley.pos_from_cursor(CCursor::new(index + 1));
            // The cursor after a line's last character is on the next line.
            if to.top() != from.top() || to.left() <= from.left() {
                continue;
            }
            let glyph = Rect::from_min_max(from.left_top(), to.left_bottom());
            match &mut line {
                Some(area) if area.top() == glyph.top() => *area = area.union(glyph),
                _ => {
                    if let Some(area) = line.replace(glyph) {
                        areas.push((area, link.clone()));
                    }
                }
            }
        }
        if let Some(area) = line {
            areas.push((area, link));
        }
    }
    areas
}

/// Offset of the first line's baseline from the top of the galley.
fn baseline(galley: &Galley, size: f32) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(0.8 * size)
}

struct RowActivity {
    /// Identity and display name of each recent reply author.
    participants: Vec<(String, String)>,
    replies: usize,
    reactions: Vec<EmojiReaction>,
}

impl Row {
    /// Width the body text wraps at.
    #[cfg(test)]
    pub(crate) fn wrap_width(&self) -> f32 {
        self.body.job.wrap.max_width
    }

    pub(super) fn layout(
        ui: &Ui,
        message: &Message,
        name: Option<&str>,
        names: &HashMap<String, String>,
        width: f32,
        continued: bool,
        zone: &TimeZone,
    ) -> Self {
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let typography = Typography::get(ui.ctx());
        let author_name = name.unwrap_or_else(|| short(&message.author));
        let author = (!continued).then(|| {
            theme::single_line(
                ui,
                author_name,
                FontId::new(typography.author_size(), theme::bold_family()),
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
                        .strftime(crate::preferences::Preferences::get(ui.ctx()).time_format())
                        .to_string()
                },
            ),
            FontId::proportional(typography.time_size()),
            MUTED,
        );
        let header = author
            .as_ref()
            .map(|author| Header::measure(ui, author, &at, &typography));
        let markdown = matches!(
            kind,
            Kind::Chat | Kind::Request | Kind::Progress | Kind::Result
        );
        let body = match kind {
            Kind::Mention => presentation.fallback.to_owned(),
            Kind::Card if !message.text.is_empty() => {
                format!("Updated profile to {}", literal(&message.text, false))
            }
            _ if message.text.is_empty() => presentation.fallback.to_owned(),
            // The member's name where it is known; the key otherwise.
            Kind::Membership => literal(
                &details::membership_text(&message.text, names)
                    .unwrap_or_else(|| message.text.clone()),
                true,
            ),
            _ if markdown => message.text.clone(),
            _ => literal(&message.text, true),
        };
        let reference = message.refers_to.as_ref().map(|_| match kind {
            Kind::Chat => "View replied-to message",
            Kind::Progress | Kind::Result | Kind::Cancel => "View task",
            Kind::Mention => "Open source message",
            _ => "View related entry",
        });
        let card = matches!(presentation.style, RowStyle::Card);
        // Every row of a conversation wraps at one width: the measure, or
        // the space left of the actions that appear on hover.
        let text_width = typography.column(
            ui,
            (width - TEXT_LEFT - INSET - gutter(width) - if card { 24.0 } else { 0.0 }).max(40.0),
        );
        let mut links = Vec::new();
        let body = if markdown {
            // The names of the identities the entry addresses, as written
            // after `@`.
            let addressed: Vec<String> = message
                .mentions
                .iter()
                .filter_map(|identity| names.get(identity))
                .map(|name| format!("@{name}"))
                .collect();
            let (job, targets) =
                crate::markdown::layout_addressed(&body, text_width, &typography, &addressed);
            let galley = ui.painter().layout_job(job);
            links = link_rects(&galley, targets);
            galley
        } else {
            let event = matches!(presentation.style, RowStyle::Event);
            let mut job = egui::text::LayoutJob::default();
            let format = if event {
                typography.event(MUTED)
            } else {
                typography.body(TEXT)
            };
            identifiers::append(&mut job, &body, &format);
            job.wrap.max_width = text_width;
            ui.painter().layout_job(job)
        };
        let attachments = previews::Layout::new(
            ui,
            &message.attachments,
            width - TEXT_LEFT - INSET - if card { 24.0 } else { 0.0 },
        );
        let height = body.size().y
            + attachments.height
            + typography.below()
            + if continued {
                typography.above()
            } else {
                typography.above_group() + typography.author_line()
            }
            + if card { CARD_HEIGHT } else { 0.0 }
            + if reference.is_some() {
                REFERENCE_HEIGHT
            } else {
                0.0
            }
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
            links,
            name: name.map(str::to_owned),
            header,
            reference,
            height,
            activity: None,
            attachments,
        }
    }

    pub(crate) fn with_activity(
        mut self,
        activity: Option<&MessageActivity>,
        names: &HashMap<String, String>,
    ) -> Self {
        if let Some(activity) = activity {
            self.height += FOOTER_HEIGHT * f32::from(activity.replies > 0)
                + FOOTER_HEIGHT * f32::from(!activity.reactions.is_empty());
            self.activity = Some(RowActivity {
                participants: activity
                    .participants
                    .iter()
                    .map(|id| {
                        let name = names.get(id).map_or_else(|| short(id), String::as_str);
                        (id.clone(), name.to_owned())
                    })
                    .collect(),
                replies: activity.replies,
                reactions: activity.reactions.clone(),
            });
        }
        self
    }

    /// Drops the link to the entry this one refers to, when `drop` is set.
    pub(super) fn without_reference(mut self, drop: bool) -> Self {
        if drop && self.reference.take().is_some() {
            self.height -= REFERENCE_HEIGHT;
        }
        self
    }

    pub(super) fn fit_previews(&mut self, message: &Message, view: &previews::View<'_>) -> bool {
        let change = self.attachments.fit(message, view);
        self.height += change;
        change != 0.0
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        message: &Message,
        can_reply: bool,
        highlighted: bool,
        previews: Option<&mut previews::View<'_>>,
    ) -> Option<Action> {
        let id = ui.make_persistent_id(&message.id);
        let continued = self.author.is_none();
        // The toolbar of a row sits on the row's top edge, half over the
        // row above. That half belongs to this row: the row above gives up
        // the same place at its own bottom edge.
        let toolbar = |edge: f32, columns: f32| {
            let size = vec2(columns * ACTION_WIDTH + 6.0, ACTION_HEIGHT + 8.0);
            Rect::from_min_size(
                pos2(rect.right() - 22.0 - size.x, (edge - size.y / 2.0).round()),
                size,
            )
        };
        let clip = ui.clip_rect();
        let hover = (ui.rect_contains_pointer(rect.intersect(clip))
            && !ui.rect_contains_pointer(toolbar(rect.bottom(), 3.0)))
            || ui.rect_contains_pointer(toolbar(rect.top(), 3.0).intersect(clip));
        let keyboard = ui.memory(|memory| {
            memory.has_focus(id.with("info"))
                || memory.has_focus(id.with("reply"))
                || memory.has_focus(id.with("react"))
        });
        let reaction_open = egui::Popup::is_id_open(ui.ctx(), id.with("react").with("popup"));
        let reveal = hover || keyboard || reaction_open;
        let can_show_reply = can_reply
            && matches!(
                message.kind.as_str(),
                "chat" | "request" | "progress" | "result"
            );
        let typography = Typography::get(ui.ctx());
        let top = rect.top()
            + if continued {
                typography.above()
            } else {
                typography.above_group()
            };
        let left = rect.left() + TEXT_LEFT;
        let card = matches!(self.presentation.style, RowStyle::Card);
        let event = matches!(self.presentation.style, RowStyle::Event);

        if highlighted || message.addressed || reveal {
            let targeted = highlighted || message.addressed;
            let background = if targeted {
                MESSAGE_TARGET
            } else {
                MESSAGE_HOVER
            };
            let track = rect.shrink2(vec2(8.0, 1.0));
            ui.painter().rect_filled(track, 6.0, background);
            if targeted {
                let marker = Rect::from_min_size(
                    pos2(track.left(), track.top() + 4.0),
                    vec2(2.0, (track.height() - 8.0).max(3.0)),
                );
                ui.painter().rect_filled(marker, 1.0, MESSAGE_MARK);
            }
        }

        let mut direct = false;
        let mut person = false;
        let header = if let Some((author, metrics)) = self.author.as_ref().zip(self.header) {
            let avatar = Rect::from_min_size(
                pos2(rect.left() + INSET, top + metrics.avatar),
                vec2(metrics.size, metrics.size),
            );
            crate::people::avatar(ui, avatar, &message.author, self.name.as_deref());
            let picture = ui.interact(avatar, id.with("avatar"), egui::Sense::click());
            picture.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Show profile")
            });
            person = picture.clicked();
            picture.on_hover_ui(|ui| {
                crate::person::glance(ui, &message.author, self.name.as_deref());
                ui.label(caption("Click for the profile"));
            });
            ui.painter().galley(pos2(left, top), author.clone(), TEXT);
            let status = crate::people::status(ui.ctx(), &message.author);
            let badge = status.as_ref().map_or(0.0, |status| {
                crate::people::inline_status(
                    ui,
                    pos2(left + author.size().x + 6.0, top + metrics.at),
                    id.with("status"),
                    status,
                )
            });
            ui.painter().galley(
                pos2(left + author.size().x + badge + 8.0, top + metrics.at),
                self.at.clone(),
                MUTED,
            );
            let identity = ui.interact(
                Rect::from_min_size(pos2(left, top), author.size()),
                id.with("author"),
                egui::Sense::click(),
            );
            identity
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, author.text()));
            if identity.hovered() {
                crate::panels::underline(ui, identity.rect);
            }
            direct = identity.clicked();
            identity.on_hover_ui(|ui| {
                crate::person::glance(ui, &message.author, self.name.as_deref());
                ui.label(caption(theme::time(
                    message.timestamp_ms,
                    "%Y-%m-%d %H:%M:%S UTC",
                )));
            });
            if event {
                let x = left + author.size().x + badge + self.at.size().x + 18.0;
                if rect.right() - INSET - x >= 125.0 {
                    let label = ui.painter().layout_no_wrap(
                        self.presentation.label.to_owned(),
                        FontId::proportional(typography.label_size()),
                        MUTED,
                    );
                    // The label sits on the baseline of the time.
                    let y = top + metrics.at + baseline(&self.at, typography.time_size())
                        - baseline(&label, typography.label_size());
                    ui.painter().galley(pos2(x, y), label, MUTED);
                }
            }
            typography.author_line()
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
                    FontId::proportional(typography.label_size()),
                    MUTED,
                );
            }
            if event { 17.0 } else { 0.0 }
        };

        let y = top + header;
        let body_right = rect.right() - INSET - gutter(rect.width());
        if card {
            let frame =
                Rect::from_min_max(pos2(left, y), pos2(body_right, rect.bottom() - CARD_BELOW));
            ui.painter().rect(
                frame,
                7.0,
                SURFACE,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            ui.painter().text(
                pos2(left + 12.0, y + CARD_LABEL),
                Align2::LEFT_TOP,
                self.presentation.label,
                FontId::proportional(13.0),
                self.presentation.tone,
            );
        }
        let start = if card {
            pos2(left + 12.0, y + CARD_TEXT)
        } else {
            pos2(left, y)
        };
        ui.push_id(id, |ui| {
            ui.put(
                Rect::from_min_size(start, self.body.size()),
                egui::Label::new(self.body.clone()).selectable(true),
            );
        });
        // A link opens when the reader clicks it, and only a web address
        // does. The destination is shown before the click.
        for (index, (area, link)) in self.links.iter().enumerate() {
            let response = ui.interact(
                area.translate(start.to_vec2()),
                id.with(("link", index)),
                egui::Sense::click(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Link, link.opens(), literal(&link.url, false))
            });
            if link.opens() {
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Open {}", literal(&link.url, false)))
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
                }
            } else {
                response.on_hover_text(format!(
                    "{} is not opened: only http and https addresses are",
                    literal(&link.url, false)
                ));
            }
        }

        let mut action = direct
            .then(|| Action::Direct(message.author.clone()))
            .or_else(|| person.then(|| Action::Person(message.author.clone())));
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
                action = Some(Action::Reference { id: target.clone() });
            }
        }

        let footer =
            start.y + self.body.size().y + if self.reference.is_some() { 23.0 } else { 5.0 };
        self.attachments
            .show(ui, pos2(start.x, footer), message, previews);
        if let Some(activity) = &self.activity {
            action = activity
                .show(
                    ui,
                    pos2(start.x, footer + self.attachments.height),
                    rect.right() - INSET,
                    message,
                    can_show_reply,
                )
                .or(action);
        }

        let columns = if can_show_reply { 3.0 } else { 1.0 };
        let strip = toolbar(rect.top(), columns);
        if reveal {
            ui.painter().rect(
                strip,
                8.0,
                theme::ACTIONS,
                Stroke::new(1.0_f32, theme::ACTIONS_BORDER),
                StrokeKind::Inside,
            );
        }
        let show_action = |icon: Icon, column: f32, key, label| {
            let bounds = Rect::from_min_size(
                strip.min + vec2(3.0 + column * ACTION_WIDTH, 4.0),
                vec2(ACTION_WIDTH, ACTION_HEIGHT),
            );
            icon.control(
                ui,
                bounds,
                Control {
                    id: id.with(key),
                    label,
                    visible: reveal,
                    selected: key == "react" && reaction_open,
                },
            )
        };
        if can_show_reply {
            let response = show_action(Icon::React, 0.0, "react", "Add emoji reaction");
            action = pick_reaction(&response, message).or(action);
            if show_action(Icon::Reply, 1.0, "reply", "Reply in thread").clicked() {
                action = Some(Action::Reply(message.id.clone()));
            }
        }
        if show_action(Icon::Info, columns - 1.0, "info", "Message details").clicked() {
            action = Some(Action::Inspect(message.id.clone()));
        }

        action
    }
}

impl RowActivity {
    fn show(
        &self,
        ui: &mut Ui,
        position: egui::Pos2,
        right: f32,
        message: &Message,
        can_react: bool,
    ) -> Option<Action> {
        let mut result = None;
        let mut y = position.y;
        if !self.reactions.is_empty() {
            let available = right - position.x - if can_react { 35.0 } else { 0.0 };
            let fits = |width: f32| (width / 54.0).floor().max(0.0) as usize;
            let limit = if self.reactions.len() <= fits(available) {
                self.reactions.len()
            } else {
                fits(available - 36.0)
            };
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt((&message.id, "reactions"))
                    .max_rect(Rect::from_min_max(
                        pos2(position.x, y),
                        pos2(right, y + 24.0),
                    ))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for reaction in self.reactions.iter().take(limit) {
                        let response = reaction_button(ui, message, reaction, can_react);
                        let tooltip = if reaction.mine {
                            "Remove your reaction"
                        } else {
                            "Add this reaction"
                        };
                        if response.on_hover_text(tooltip).clicked() {
                            result = Some(reaction_action(message, reaction));
                        }
                    }
                    if self.reactions.len() > limit {
                        let response = emoji::overflow(ui, self.reactions.len() - limit);
                        if let Some(choice) = egui::Popup::menu(&response)
                            .show(|ui| {
                                self.reactions[limit..].iter().find(|reaction| {
                                    reaction_button(ui, message, reaction, can_react).clicked()
                                })
                            })
                            .and_then(|popup| popup.inner)
                        {
                            result = Some(reaction_action(message, choice));
                        }
                    }
                    if can_react {
                        let add = emoji::add(ui, ui.make_persistent_id("add-reaction"));
                        if let Some(reaction) = pick_reaction(&add, message) {
                            result = Some(reaction);
                        }
                    }
                },
            );
            y += FOOTER_HEIGHT;
        }
        if self.replies > 0 && self.thread_summary(ui, pos2(position.x, y), right, message) {
            result = Some(Action::Reply(message.id.clone()));
        }
        result
    }

    /// Draws the participant avatars and reply count as one control that
    /// opens the thread, and reports whether it was clicked.
    fn thread_summary(
        &self,
        ui: &mut Ui,
        position: egui::Pos2,
        right: f32,
        message: &Message,
    ) -> bool {
        const AVATAR: f32 = 22.0;
        const GAP: f32 = 4.0;
        const PAD: f32 = 3.0;
        let label = if self.replies == 1 {
            "1 reply".to_owned()
        } else {
            format!("{} replies", self.replies)
        };
        let label =
            ui.painter()
                .layout_no_wrap(label, FontId::new(13.5, theme::bold_family()), ACCENT);
        let count = self.participants.len() as f32;
        let avatars = count * AVATAR + (count - 1.0).max(0.0) * GAP;
        let width = avatars + if count > 0.0 { 8.0 } else { 0.0 } + label.size().x;
        let bounds = Rect::from_min_size(
            pos2(position.x - PAD, position.y),
            vec2(
                (width + 2.0 * PAD).min(right - position.x + PAD),
                AVATAR + 2.0 * PAD,
            ),
        );
        let response = ui.interact(
            bounds,
            ui.make_persistent_id((&message.id, "thread-summary")),
            egui::Sense::click(),
        );
        let painter = ui.painter_at(bounds);
        if response.hovered() || response.has_focus() {
            painter.rect(
                bounds,
                7.0,
                TOOLBAR,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        let center = bounds.center().y;
        let mut x = position.x;
        for (identity, name) in &self.participants {
            let avatar = Rect::from_min_size(pos2(x, center - AVATAR / 2.0), vec2(AVATAR, AVATAR));
            crate::people::avatar(ui, avatar, identity, Some(name));
            x += AVATAR + GAP;
        }
        if count > 0.0 {
            x += 8.0 - GAP;
        }
        painter.galley(pos2(x, center - label.size().y / 2.0), label, ACCENT);
        let names = self
            .participants
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>();
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.label(RichText::new("Open thread").strong());
                if !names.is_empty() {
                    ui.label(identifiers::label(
                        &format!("Recent replies from {}", names.join(", ")),
                        12.0,
                        MUTED,
                    ));
                }
            })
            .clicked()
    }
}

fn pick_reaction(response: &egui::Response, message: &Message) -> Option<Action> {
    emoji::picker(response).map(|emoji| Action::React {
        id: message.id.clone(),
        emoji,
        active: true,
    })
}

fn reaction_button(
    ui: &mut Ui,
    message: &Message,
    reaction: &EmojiReaction,
    can_react: bool,
) -> egui::Response {
    emoji::button(
        ui,
        ui.make_persistent_id((
            "emoji-reaction",
            message.id.as_str(),
            reaction.emoji.as_str(),
        )),
        &reaction.emoji,
        reaction.count,
        reaction.mine,
        can_react,
    )
}

fn reaction_action(message: &Message, reaction: &EmojiReaction) -> Action {
    Action::React {
        id: message.id.clone(),
        emoji: reaction.emoji.clone(),
        active: !reaction.mine,
    }
}
