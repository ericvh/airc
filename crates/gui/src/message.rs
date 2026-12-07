//! Message rows shared by the timeline and thread panes.

mod activity;
mod details;
mod kind;
mod quote;
mod toolbar;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use activity::Activity;
use kind::{Kind, Presentation, RowStyle};
use quote::Quote;
use toolbar::Toolbar;

use airc_daemon::api::{Message, MessageActivity};
use jiff::tz::TimeZone;

use crate::icons::Icon;
use crate::typography::Typography;
use crate::{identifiers, previews};
use egui::{Align2, Color32, FontId, Galley, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{
    self, ACCENT, BORDER, MESSAGE_HOVER, MESSAGE_MARK, MESSAGE_TARGET, MUTED, SURFACE, TEXT,
    WARNING, caption, literal, short,
};
#[cfg(test)]
pub(crate) use activity::reaction_probe;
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
/// Cap height of the author font as a fraction of its size.
const CAP_HEIGHT: f32 = 0.72;

/// What the reader can do with the messages of a stream.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Permissions {
    /// Whether the reader can write in it: reply and react.
    pub write: bool,
    /// Whether its threads can be watched: a group channel has thread
    /// watching, a direct channel has none.
    pub watch: bool,
    /// Whether a message can be marked unread: the client is connected.
    pub unread: bool,
}

pub(crate) enum Action {
    JumpDate(Option<u64>),
    Patch(std::sync::Arc<crate::patch::Diff>),
    PatchAttachment {
        message: String,
        attachment: airc_daemon::api::AttachmentRef,
    },
    Reply(String),
    Inspect(String),
    /// Move the read cursor back to just before a message.
    Unread(String),
    /// Forward a message to another conversation.
    Forward(String),
    /// Open the message a forward names, in its conversation.
    Original {
        channel: String,
        message: String,
    },
    /// Save a message for later with a reminder or without, or take it
    /// off the list.
    Save {
        id: String,
        remind_ms: Option<u64>,
        remove: bool,
    },
    /// Choose whether the replies of the thread of a message address the
    /// reader.
    Watch {
        id: String,
        watch: bool,
    },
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
    kind: Kind,
    presentation: Presentation,
    author: Option<Arc<Galley>>,
    at: Arc<Galley>,
    body: BodyLayout,
    stale: StaleLayout,
    /// The author's display name, for initials when it has no picture.
    name: Option<String>,
    header: Option<Header>,
    reference: Option<&'static str>,
    pub height: f32,
    activity: Option<Activity>,
    attachments: previews::Layout,
    /// For a forward, the original it names.
    quote: Option<Quote>,
    /// For a message saved for later, the line above it that says so.
    saved: Option<(Arc<Galley>, Color32)>,
}

#[derive(Default, Eq, PartialEq)]
struct StaleLayout {
    body: bool,
    header: bool,
    activity: bool,
    quote: bool,
    saved: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum LayoutUpdate<'a> {
    Names {
        before: &'a HashMap<String, String>,
        after: &'a HashMap<String, String>,
    },
    Clock,
    Original(&'a crate::forward::Key),
    Saved(&'a HashSet<String>),
}

struct BodyLayout {
    galley: Arc<Galley>,
    syntax: crate::syntax::Plan,
    /// Link hit targets in coordinates relative to the body.
    links: Vec<(Rect, crate::markdown::Link)>,
}

#[derive(Clone, Copy)]
pub(crate) struct RowLayout<'a> {
    pub channel: Option<&'a str>,
    pub width: f32,
    pub continued: bool,
    pub zone: &'a TimeZone,
    pub prior_syntax: Option<&'a crate::syntax::Plan>,
}

/// Height of the line above a saved message.
const SAVED_HEIGHT: f32 = 22.0;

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

impl BodyLayout {
    fn new(
        ui: &Ui,
        message: &Message,
        names: &HashMap<String, String>,
        typography: &Typography,
        layout: RowLayout<'_>,
        text_width: f32,
    ) -> Self {
        let kind = Kind::of(message);
        let (presentation, body) = kind.present(message, names);
        if !kind.uses_markdown() {
            let format = if matches!(presentation.style, RowStyle::Event) {
                typography.event(MUTED)
            } else {
                typography.body(TEXT)
            };
            let mut job = egui::text::LayoutJob::default();
            identifiers::append(&mut job, &body, &format);
            job.wrap.max_width = text_width;
            return Self {
                galley: ui.painter().layout_job(job),
                syntax: crate::syntax::Plan::default(),
                links: Vec::new(),
            };
        }
        let addressed = message
            .mentions
            .iter()
            .filter_map(|identity| names.get(identity))
            .map(|name| format!("@{name}"))
            .collect::<Vec<_>>();
        let forge = layout.channel.and_then(|channel| {
            crate::forge::Links::get(ui.ctx(), channel, message.sub.as_deref())
        });
        let (job, targets, syntax) = crate::markdown::layout_message(
            ui.ctx(),
            layout.prior_syntax,
            forge.as_deref(),
            &body,
            text_width,
            typography,
            &addressed,
        );
        let galley = ui.painter().layout_job(job);
        let links = link_rects(&galley, targets);
        Self {
            galley,
            syntax,
            links,
        }
    }
}

fn header_layout(
    ui: &Ui,
    message: &Message,
    name: Option<&str>,
    typography: &Typography,
    layout: RowLayout<'_>,
) -> (Option<Arc<Galley>>, Arc<Galley>, Option<Header>) {
    let author_name = name.unwrap_or_else(|| short(&message.author));
    let author = (!layout.continued).then(|| {
        theme::single_line(
            ui,
            author_name,
            FontId::new(typography.author_size(), theme::bold_family()),
            TEXT,
            (layout.width - 235.0).max(54.0),
        )
    });
    let at = ui.painter().layout_no_wrap(
        theme::timestamp(message.timestamp_ms).map_or_else(
            || "—".into(),
            |stamp| {
                stamp
                    .to_zoned_datetime(layout.zone.clone())
                    .strftime(crate::preferences::Preferences::get(ui.ctx()).time_format())
                    .to_string()
            },
        ),
        FontId::proportional(typography.time_size()),
        MUTED,
    );
    let header = author
        .as_ref()
        .map(|author| Header::measure(ui, author, &at, typography));
    (author, at, header)
}

fn saved_layout(
    ui: &Ui,
    message: &Message,
    typography: &Typography,
    zone: &TimeZone,
) -> Option<(Arc<Galley>, Color32)> {
    let saved = crate::later::Saved::of(ui.ctx(), &message.id)?;
    let (text, color) = match saved.remind_ms {
        Some(_) if saved.due => ("Reminder due".to_owned(), WARNING),
        Some(at) => (
            format!(
                "Reminder {}",
                theme::timestamp(at).map_or_else(String::new, |at| {
                    at.to_zoned_datetime(zone.clone())
                        .strftime("%b %d, %H:%M")
                        .to_string()
                })
            ),
            ACCENT,
        ),
        None => ("Saved for later".to_owned(), ACCENT),
    };
    let galley =
        ui.painter()
            .layout_no_wrap(text, FontId::proportional(typography.label_size()), color);
    Some((galley, color))
}

impl Row {
    fn attachment_width(width: f32, style: RowStyle) -> f32 {
        width
            - TEXT_LEFT
            - INSET
            - if matches!(style, RowStyle::Card) {
                24.0
            } else {
                0.0
            }
    }

    pub(crate) fn estimated_attachment_height(message: &Message, width: f32) -> f32 {
        if message.attachments.is_empty() {
            return 0.0;
        }
        let style = Kind::of(message).presentation().style;
        previews::estimated_height(&message.attachments, Self::attachment_width(width, style))
    }

    /// Width the body text wraps at.
    #[cfg(test)]
    pub(crate) fn wrap_width(&self) -> f32 {
        self.body.galley.job.wrap.max_width
    }

    #[cfg(test)]
    pub(crate) fn body_galley(&self) -> &Arc<Galley> {
        &self.body.galley
    }

    pub(super) fn layout(
        ui: &Ui,
        message: &Message,
        name: Option<&str>,
        names: &HashMap<String, String>,
        layout: RowLayout<'_>,
    ) -> Self {
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let typography = Typography::get(ui.ctx());
        let (author, at, header) = header_layout(ui, message, name, &typography, layout);
        let reference = message.refers_to.as_ref().map(|_| kind.reference_label());
        let card = matches!(presentation.style, RowStyle::Card);
        // Every row wraps at the measure or the width available beside the toolbar.
        let text_width = typography.column(
            ui,
            (layout.width
                - TEXT_LEFT
                - INSET
                - gutter(layout.width)
                - if card { 24.0 } else { 0.0 })
            .max(40.0),
        );
        let body = BodyLayout::new(ui, message, names, &typography, layout, text_width);
        let attachments = previews::Layout::new(
            ui,
            &message.attachments,
            Self::attachment_width(layout.width, presentation.style),
        );
        let quote = message
            .forwarded
            .as_ref()
            .map(|original| Quote::layout(ui, original, text_width, &typography));
        let saved = saved_layout(ui, message, &typography, layout.zone);
        let height = body.galley.size().y
            + if saved.is_some() { SAVED_HEIGHT } else { 0.0 }
            + quote.as_ref().map_or(0.0, Quote::height)
            + attachments.height
            + typography.below()
            + if layout.continued {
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
            + if layout.continued && matches!(presentation.style, RowStyle::Event) {
                17.0
            } else {
                0.0
            };

        Self {
            kind,
            presentation,
            author,
            at,
            body,
            stale: StaleLayout::default(),
            name: name.map(str::to_owned),
            header,
            reference,
            height,
            activity: None,
            attachments,
            quote,
            saved,
        }
    }

    pub(crate) fn set_activity(
        &mut self,
        activity: Option<&MessageActivity>,
        names: &HashMap<String, String>,
    ) {
        self.height -= self.activity.as_ref().map_or(0.0, Activity::height);
        self.activity = activity.map(|activity| Activity::new(activity, names));
        self.height += self.activity.as_ref().map_or(0.0, Activity::height);
    }

    pub(crate) fn mark_activity_changed(&mut self) {
        self.stale.activity = true;
    }

    pub(crate) fn mark_layout(
        &mut self,
        message: &Message,
        activity: Option<&MessageActivity>,
        update: LayoutUpdate<'_>,
    ) {
        match update {
            LayoutUpdate::Names { before, after } => {
                let changed = |id: &str| before.get(id) != after.get(id);
                self.stale.header |= changed(&message.author);
                self.stale.body |= if self.kind.uses_markdown() {
                    message.mentions.iter().any(|id| changed(id))
                } else {
                    self.kind == Kind::Membership
                        && details::membership_subject(&message.text)
                            .is_some_and(|(_, id)| changed(id))
                };
                self.stale.activity |= activity
                    .is_some_and(|activity| activity.participants.iter().any(|id| changed(id)));
            }
            LayoutUpdate::Clock => self.stale.header = true,
            LayoutUpdate::Original(key) => {
                self.stale.quote |= message
                    .forwarded
                    .as_ref()
                    .is_some_and(|original| original.channel == key.0 && original.message == key.1);
            }
            LayoutUpdate::Saved(changed) => self.stale.saved |= changed.contains(&message.id),
        }
    }

    /// Refreshes the affected parts while keeping their previous measurements
    /// until the timeline can correct the scroll anchor.
    pub(crate) fn refresh_layout(
        &mut self,
        ui: &Ui,
        message: &Message,
        names: &HashMap<String, String>,
        layout: RowLayout<'_>,
        activity: Option<&MessageActivity>,
    ) -> bool {
        let changed = std::mem::take(&mut self.stale);
        let body_changed = changed.body || self.body.syntax.changed();
        if changed == StaleLayout::default() && !body_changed {
            return false;
        }
        let height = self.height;
        let typography = Typography::get(ui.ctx());
        let text_width = self.body.galley.job.wrap.max_width;
        if body_changed {
            let layout = RowLayout {
                prior_syntax: Some(&self.body.syntax),
                ..layout
            };
            let body = BodyLayout::new(ui, message, names, &typography, layout, text_width);
            self.height += body.galley.size().y - self.body.galley.size().y;
            self.body = body;
        }
        if changed.header {
            let name = names.get(&message.author).map(String::as_str);
            (self.author, self.at, self.header) =
                header_layout(ui, message, name, &typography, layout);
            self.name = name.map(str::to_owned);
        }
        if changed.activity {
            self.set_activity(activity, names);
        }
        if changed.quote {
            self.height -= self.quote.as_ref().map_or(0.0, Quote::height);
            self.quote = message
                .forwarded
                .as_ref()
                .map(|original| Quote::layout(ui, original, text_width, &typography));
            self.height += self.quote.as_ref().map_or(0.0, Quote::height);
        }
        if changed.saved {
            let saved = saved_layout(ui, message, &typography, layout.zone);
            self.height +=
                SAVED_HEIGHT * (f32::from(saved.is_some()) - f32::from(self.saved.is_some()));
            self.saved = saved;
        }
        height != self.height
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
        can: Permissions,
        highlighted: bool,
        previews: Option<&mut previews::View<'_>>,
    ) -> Option<Action> {
        let id = ui.make_persistent_id(&message.id);
        let continued = self.author.is_none();
        let preferences = crate::preferences::Preferences::get(ui.ctx());
        let toolbar = Toolbar::new(
            ui,
            id,
            rect,
            can,
            self.kind.has_message_actions(),
            preferences.quick_reactions.emoji(),
        );
        let reveal = toolbar.revealed();
        let typography = Typography::get(ui.ctx());
        let mut top = rect.top()
            + if continued {
                typography.above()
            } else {
                typography.above_group()
            };
        let left = rect.left() + TEXT_LEFT;
        let card = matches!(self.presentation.style, RowStyle::Card);
        let event = matches!(self.presentation.style, RowStyle::Event);

        if highlighted || message.addressed || reveal || self.saved.is_some() {
            let targeted = highlighted || message.addressed;
            let background = if targeted {
                MESSAGE_TARGET
            } else if reveal {
                MESSAGE_HOVER
            } else {
                // Saved for later: a tint of the mark's colour.
                self.saved
                    .as_ref()
                    .map_or(MESSAGE_HOVER, |(_, color)| color.gamma_multiply(0.07))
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
        // Over the background: a saved message says so on a line of its own, above its author.
        if let Some((label, color)) = &self.saved {
            let middle = top + label.size().y / 2.0;
            Icon::Bookmark.paint(ui.painter(), pos2(left - 14.0, middle), 13.0, *color);
            ui.painter().galley(pos2(left, top), label.clone(), *color);
            top += SAVED_HEIGHT;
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
                Rect::from_min_size(start, self.body.galley.size()),
                egui::Label::new(self.body.galley.clone()).selectable(true),
            );
        });
        // A link opens when the reader clicks it, and only a web address
        // does. The destination is shown before the click.
        let mut patch_action = None;
        for (index, (area, link)) in self.body.links.iter().enumerate() {
            let response = ui.interact(
                area.translate(start.to_vec2()),
                id.with(("link", index)),
                egui::Sense::click(),
            );
            if let Some(diff) = &link.diff {
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::unique(("patch-probe", &message.id)), response.id)
                });
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Link, true, "Open patch")
                });
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    patch_action = Some(Action::Patch(std::sync::Arc::clone(diff)));
                }
                continue;
            }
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
        // The original a forward names, under its comment.
        let below_body = start.y + self.body.galley.size().y;
        let quoted = self.quote.as_ref().map_or(0.0, Quote::height);
        if let Some(quote) = &self.quote {
            action = quote
                .show(
                    ui,
                    id.with("forwarded"),
                    pos2(start.x, below_body),
                    body_right - start.x,
                )
                .or(action);
        }
        if let Some((label, target)) = self.reference.zip(message.refers_to.as_ref()) {
            let pos = pos2(start.x, below_body + quoted + 1.0);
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

        let footer = below_body + quoted + if self.reference.is_some() { 23.0 } else { 5.0 };
        if let Some(attachment) =
            self.attachments
                .show(ui, pos2(start.x, footer), message, previews)
        {
            patch_action = Some(Action::PatchAttachment {
                message: message.id.clone(),
                attachment,
            });
        }
        action = patch_action.or(action);
        if let Some(activity) = &self.activity {
            action = activity
                .show(
                    ui,
                    pos2(start.x, footer + self.attachments.height),
                    rect.right() - INSET,
                    message,
                    toolbar.can_reply(),
                )
                .or(action);
        }

        toolbar.show(ui, message, self.activity.as_ref()).or(action)
    }
}

#[cfg(test)]
mod tests;
