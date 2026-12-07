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
    fn of(message: &Message) -> Self {
        match message.kind.as_str() {
            "chat" => Self::Chat,
            "forward" => Self::Forward,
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
    /// For a forward, the original it names.
    quote: Option<Quote>,
    /// For a message saved for later, the line above it that says so.
    saved: Option<(Arc<Galley>, Color32)>,
}

/// Height of the line above a saved message.
const SAVED_HEIGHT: f32 = 22.0;

/// The original a forward names, set in a box under the comment: a line
/// that says whose it is and where it was written, then its text.
struct Quote {
    heading: Arc<Galley>,
    body: Option<Arc<Galley>>,
    /// The original, when it can be opened.
    target: Option<crate::forward::Key>,
}

impl Quote {
    /// Space between the comment and the box, inside the box, and between
    /// the heading and the text.
    const GAP: f32 = 6.0;
    const PAD: f32 = 10.0;
    const LINE: f32 = 4.0;
    /// Most lines of the original's text shown.
    const ROWS: usize = 6;

    fn layout(
        ui: &Ui,
        original: &airc_daemon::api::Forwarded,
        width: f32,
        typography: &Typography,
    ) -> Self {
        use crate::forward::Original;
        let key = (original.channel.clone(), original.message.clone());
        let known = crate::forward::get(ui.ctx(), &key).unwrap_or(Original::Loading);
        let inner = (width - 2.0 * Self::PAD - 3.0).max(40.0);
        let size = typography.label_size();
        let muted = egui::TextFormat {
            font_id: FontId::proportional(size),
            color: MUTED,
            ..Default::default()
        };
        let mut heading = egui::text::LayoutJob::default();
        heading.wrap.max_width = inner;
        heading.wrap.max_rows = 1;
        let (body, target) = match &known {
            Original::Held {
                author,
                location,
                timestamp_ms,
                text,
            } => {
                heading.append(
                    &literal(author, false),
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::new(size, theme::bold_family()),
                        color: TEXT,
                        ..Default::default()
                    },
                );
                let when = theme::timestamp(*timestamp_ms).map_or_else(String::new, |at| {
                    at.to_zoned_datetime(TimeZone::system())
                        .strftime("%b %d, %H:%M")
                        .to_string()
                });
                heading.append(
                    &format!("  {}  ·  {when}", literal(location, false)),
                    0.0,
                    muted.clone(),
                );
                let (mut job, _) = crate::markdown::layout_addressed(text, inner, typography, &[]);
                job.wrap.max_rows = Self::ROWS;
                (Some(ui.painter().layout_job(job)), Some(key))
            }
            Original::Loading => {
                heading.append("Loading the forwarded message…", 0.0, muted);
                (None, None)
            }
            Original::Unreadable => {
                heading.append("Forwarded from a conversation you cannot read", 0.0, muted);
                (None, None)
            }
        };
        Self {
            heading: ui.painter().layout_job(heading),
            body,
            target,
        }
    }

    fn content_height(&self) -> f32 {
        self.heading.size().y
            + self
                .body
                .as_ref()
                .map_or(0.0, |body| Self::LINE + body.size().y)
    }

    fn content_width(&self) -> f32 {
        self.heading
            .size()
            .x
            .max(self.body.as_ref().map_or(0.0, |body| body.size().x))
    }

    fn height(&self) -> f32 {
        Self::GAP + self.content_height() + 2.0 * Self::PAD
    }

    /// Paints the box with its top-left at `at`, `width` wide. True when
    /// the reader opens the original.
    fn show(&self, ui: &mut Ui, id: egui::Id, at: egui::Pos2, width: f32) -> bool {
        let frame = Rect::from_min_size(
            pos2(at.x, at.y + Self::GAP),
            vec2(
                width.min(self.content_width() + 2.0 * Self::PAD + 3.0),
                self.content_height() + 2.0 * Self::PAD,
            ),
        );
        let response = ui.interact(frame, id, egui::Sense::click());
        let fill = if self.target.is_some() && response.hovered() {
            theme::HOVER
        } else {
            SURFACE
        };
        ui.painter().rect(
            frame,
            6.0,
            fill,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        ui.painter().rect_filled(
            Rect::from_min_size(frame.min, vec2(3.0, frame.height())),
            egui::CornerRadius {
                nw: 6,
                sw: 6,
                ..Default::default()
            },
            ACCENT,
        );
        let text = frame.min + vec2(Self::PAD + 3.0, Self::PAD);
        ui.painter().galley(text, self.heading.clone(), TEXT);
        if let Some(body) = &self.body {
            ui.painter().galley(
                text + vec2(0.0, self.heading.size().y + Self::LINE),
                body.clone(),
                TEXT,
            );
        }
        if self.target.is_none() {
            return false;
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Link, true, "Open the forwarded message")
        });
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Open the forwarded message")
            .clicked()
    }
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
    /// Whether the replies of the message's thread address the reader.
    watched: bool,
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
            Kind::Chat | Kind::Forward | Kind::Request | Kind::Progress | Kind::Result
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
        let quote = message
            .forwarded
            .as_ref()
            .map(|original| Quote::layout(ui, original, text_width, &typography));
        let saved = crate::later::Saved::of(ui.ctx(), &message.id).map(|saved| {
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
            let galley = ui.painter().layout_no_wrap(
                text,
                FontId::proportional(typography.label_size()),
                color,
            );
            (galley, color)
        });
        let height = body.size().y
            + if saved.is_some() { SAVED_HEIGHT } else { 0.0 }
            + quote.as_ref().map_or(0.0, Quote::height)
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
            quote,
            saved,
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
                watched: activity.watched == Some(true),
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
        can: Permissions,
        highlighted: bool,
        previews: Option<&mut previews::View<'_>>,
    ) -> Option<Action> {
        let id = ui.make_persistent_id(&message.id);
        let continued = self.author.is_none();
        let content = matches!(
            message.kind.as_str(),
            "chat" | "request" | "progress" | "result"
        );
        let can_show_reply = can.write && content;
        let preferences = crate::preferences::Preferences::get(ui.ctx());
        let quick = if can_show_reply {
            preferences.quick_reactions.emoji()
        } else {
            &[]
        };
        let can_forward = content && can.unread;
        // Quick reactions, then reaction and reply, forward, then the menu.
        let columns =
            quick.len() + if can_show_reply { 2 } else { 0 } + usize::from(can_forward) + 1;
        let keys: Vec<egui::Id> = (0..quick.len())
            .map(|index| id.with(("quick", index)))
            .chain(["react", "reply", "forward", "more"].map(|key| id.with(key)))
            .collect();
        // The toolbar of a row sits on the row's top edge, half over the
        // row above. That half belongs to this row: the row above gives up
        // the same place at its own bottom edge.
        let toolbar = |edge: f32, columns: usize| {
            let size = vec2(columns as f32 * ACTION_WIDTH + 6.0, ACTION_HEIGHT + 8.0);
            Rect::from_min_size(
                pos2(rect.right() - 22.0 - size.x, (edge - size.y / 2.0).round()),
                size,
            )
        };
        let clip = ui.clip_rect();
        let hover = (ui.rect_contains_pointer(rect.intersect(clip))
            && !ui.rect_contains_pointer(toolbar(rect.bottom(), columns)))
            || ui.rect_contains_pointer(toolbar(rect.top(), columns).intersect(clip));
        let keyboard = ui.memory(|memory| keys.iter().any(|key| memory.has_focus(*key)));
        let reaction_open = egui::Popup::is_id_open(ui.ctx(), id.with("react").with("popup"));
        let menu_open = egui::Popup::is_id_open(ui.ctx(), id.with("more").with("popup"));
        let reveal = hover || keyboard || reaction_open || menu_open;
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
        // The original a forward names, under its comment.
        let below_body = start.y + self.body.size().y;
        let quoted = self.quote.as_ref().map_or(0.0, Quote::height);
        if let Some(quote) = &self.quote
            && quote.show(
                ui,
                id.with("forwarded"),
                pos2(start.x, below_body),
                body_right - start.x,
            )
            && let Some((channel, message)) = &quote.target
        {
            action = Some(Action::Original {
                channel: channel.clone(),
                message: message.clone(),
            });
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
        let bounds = |column: usize| {
            Rect::from_min_size(
                strip.min + vec2(3.0 + column as f32 * ACTION_WIDTH, 4.0),
                vec2(ACTION_WIDTH, ACTION_HEIGHT),
            )
        };
        let show_action = |icon: Icon, column: usize, key, label, selected| {
            icon.control(
                ui,
                bounds(column),
                Control {
                    id: id.with(key),
                    label,
                    visible: reveal,
                    selected,
                },
            )
        };
        for (column, emoji) in quick.iter().enumerate() {
            let mine = self.reacted(emoji);
            let label = if mine {
                format!("Remove your {emoji} reaction")
            } else {
                format!("React with {emoji}")
            };
            let style = Control {
                id: keys[column],
                label: &label,
                visible: reveal,
                selected: mine,
            };
            let response = crate::icons::control(ui, bounds(column), style, |ui, rect, _| {
                emoji::paint(
                    ui,
                    Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
                    emoji,
                    TEXT,
                );
            });
            if response.clicked() {
                action = Some(Action::React {
                    id: message.id.clone(),
                    emoji: emoji.clone(),
                    active: !mine,
                });
            }
        }
        if can_show_reply {
            let column = quick.len();
            let response = show_action(
                Icon::React,
                column,
                "react",
                "Add emoji reaction",
                reaction_open,
            );
            action = pick_reaction(&response, message).or(action);
            if show_action(Icon::Reply, column + 1, "reply", "Reply in thread", false).clicked() {
                action = Some(Action::Reply(message.id.clone()));
            }
        }
        if can_forward
            && show_action(
                Icon::Forward,
                columns - 2,
                "forward",
                "Forward message",
                false,
            )
            .clicked()
        {
            action = Some(Action::Forward(message.id.clone()));
        }
        let more = show_action(Icon::More, columns - 1, "more", "More actions", menu_open);
        let watched = self
            .activity
            .as_ref()
            .is_some_and(|activity| activity.watched);
        if let Some(chosen) = egui::Popup::menu(&more)
            .show(|ui| {
                menu(
                    ui,
                    message,
                    &Menu {
                        unread: can.unread,
                        save: content && can.unread,
                        watch: content && can.watch,
                        copy: content,
                        watched,
                        saved: crate::later::Saved::of(ui.ctx(), &message.id),
                    },
                )
            })
            .and_then(|popup| popup.inner)
        {
            action = Some(chosen);
        }

        action
    }

    /// Whether the reader has an active reaction with `emoji`.
    fn reacted(&self, emoji: &str) -> bool {
        let emoji = emoji.replace('\u{fe0f}', "");
        self.activity.as_ref().is_some_and(|activity| {
            activity
                .reactions
                .iter()
                .any(|reaction| reaction.mine && reaction.emoji == emoji)
        })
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
                        let add =
                            emoji::add(ui, ui.make_persistent_id("add-reaction"), "Add reaction");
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

/// The items of a message's menu of actions, and the one chosen.
/// What the menu of a message offers.
struct Menu {
    /// Mark unread: the client is connected.
    unread: bool,
    /// Save for later and remind: a message with content.
    save: bool,
    /// Watch its thread: a message with content in a group channel.
    watch: bool,
    /// Copy its text: a message with content.
    copy: bool,
    /// Whether its thread is watched.
    watched: bool,
    /// Whether it is saved for later, and its reminder.
    saved: Option<crate::later::Saved>,
}

/// The items of a message's menu of actions, and the one chosen.
fn menu(ui: &mut Ui, message: &Message, offer: &Menu) -> Option<Action> {
    let mut chosen = None;
    let mut choose = |ui: &mut Ui, action: Action| {
        chosen = Some(action);
        ui.close();
    };
    let save = |remind_ms, remove| Action::Save {
        id: message.id.clone(),
        remind_ms,
        remove,
    };
    if offer.unread && ui.button("Mark unread").clicked() {
        choose(ui, Action::Unread(message.id.clone()));
    }
    if offer.save {
        if offer.saved.is_some() {
            if ui.button("Remove from saved").clicked() {
                choose(ui, save(None, true));
            }
        } else if ui.button("Add to saved").clicked() {
            choose(ui, save(None, false));
        }
        let reminder = offer.saved.and_then(|saved| saved.remind_ms);
        let label = if reminder.is_some() {
            "Change reminder"
        } else {
            "Add a reminder"
        };
        ui.menu_button(label, |ui| {
            for (label, at) in reminder_choices() {
                if ui.button(label).clicked() {
                    choose(ui, save(Some(at), false));
                }
            }
            if reminder.is_some() {
                ui.separator();
                if ui.button("Remove reminder").clicked() {
                    choose(ui, save(None, false));
                }
            }
        });
    }
    if offer.watch {
        let label = if offer.watched {
            "Turn off notifications for replies"
        } else {
            "Get notified about new replies"
        };
        if ui.button(label).clicked() {
            choose(
                ui,
                Action::Watch {
                    id: message.id.clone(),
                    watch: !offer.watched,
                },
            );
        }
    }
    if offer.unread || offer.save || offer.watch {
        ui.separator();
    }
    if offer.copy {
        if ui.button("Copy message").clicked() {
            ui.ctx().copy_text(message.text.clone());
            ui.close();
        }
        ui.separator();
    }
    if ui.button("Message details").clicked() {
        choose(ui, Action::Inspect(message.id.clone()));
    }
    chosen
}

/// The reminder times the menu offers, by the local clock: soon, later
/// today, tomorrow morning, and next Monday morning.
fn reminder_choices() -> Vec<(&'static str, u64)> {
    let now = jiff::Timestamp::now();
    let zone = TimeZone::system();
    let today = now.to_zoned_datetime(zone.clone()).date();
    let morning = |date: jiff::civil::Date| {
        date.at(9, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .ok()
            .map(|at| at.timestamp())
    };
    let soon = [
        ("In 20 minutes", 20),
        ("In 1 hour", 60),
        ("In 3 hours", 180),
    ]
    .map(|(label, minutes)| {
        (
            label,
            now.checked_add(jiff::SignedDuration::from_mins(minutes))
                .ok(),
        )
    });
    let mornings = [
        ("Tomorrow morning", today.tomorrow().ok().and_then(morning)),
        (
            "Next Monday morning",
            today
                .nth_weekday(1, jiff::civil::Weekday::Monday)
                .ok()
                .and_then(morning),
        ),
    ];
    soon.into_iter()
        .chain(mornings)
        .filter_map(|(label, at)| Some((label, u64::try_from(at?.as_millisecond()).ok()?)))
        .collect()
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
    let response = emoji::button(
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
    );
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(reaction_probe(&message.id, &reaction.emoji), response.id);
    });
    response
}

/// The storage key for a reaction's widget ID in headless tests.
#[cfg(test)]
pub(crate) fn reaction_probe(message: &str, emoji: &str) -> egui::Id {
    egui::Id::unique(("reaction-test-response", message, emoji))
}

fn reaction_action(message: &Message, reaction: &EmojiReaction) -> Action {
    Action::React {
        id: message.id.clone(),
        emoji: reaction.emoji.clone(),
        active: !reaction.mine,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use airc_daemon::api::{Forwarded, Message};
    use egui::{Context, RawInput};
    use jiff::tz::TimeZone;

    use super::{Row, reminder_choices};
    use crate::forward::{self, Original};

    #[test]
    fn a_forward_shows_its_original_once_it_is_read() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let message = Message {
            position: 1,
            id: "msg:forward".into(),
            sub: None,
            author: "0001:aa".into(),
            owner: "0001:aa".into(),
            author_kind: None,
            timestamp_ms: 1_785_000_000_000,
            kind: "forward".into(),
            text: "for review".into(),
            refers_to: None,
            mentions: Vec::new(),
            attachments: Vec::new(),
            forwarded: Some(Forwarded {
                channel: "ch:source".into(),
                message: "msg:original".into(),
            }),
            addressed: false,
            hops: 0,
        };
        let layout = |ctx: &Context| {
            let mut out = None;
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let row = Row::layout(
                    ui,
                    &message,
                    Some("Alice"),
                    &HashMap::new(),
                    600.0,
                    false,
                    &TimeZone::UTC,
                );
                let quote = row.quote.as_ref().unwrap();
                let body = quote
                    .body
                    .as_ref()
                    .map(|body| format!("\n{}", body.text()))
                    .unwrap_or_default();
                out = Some((
                    row.height,
                    format!("{}{body}", quote.heading.text()),
                    quote.target.clone(),
                ));
            });
            output.textures_delta.clear();
            out.unwrap()
        };
        let (loading_height, text, target) = layout(&ctx);
        assert_eq!(
            (text.as_str(), target),
            ("Loading the forwarded message…", None)
        );

        let key = ("ch:source".to_owned(), "msg:original".to_owned());
        forward::store(
            &ctx,
            key.clone(),
            Original::Held {
                author: "Bob".into(),
                location: "#secret".into(),
                timestamp_ms: 0,
                text: "the **plan**\n\nin two paragraphs".into(),
            },
        );
        let (held_height, text, target) = layout(&ctx);
        // The heading names author, conversation, and time; the text is
        // Markdown as rendered, without its markers.
        assert!(text.starts_with("Bob  #secret  ·  "), "{text}");
        assert!(
            text.contains("\nthe plan") && text.contains("in two paragraphs"),
            "{text}"
        );
        assert!(!text.contains("**"));
        assert_eq!(target, Some(key.clone()));
        assert!(held_height > loading_height);

        forward::store(&ctx, key, Original::Unreadable);
        let (_, text, target) = layout(&ctx);
        assert_eq!(
            (text.as_str(), target),
            ("Forwarded from a conversation you cannot read", None)
        );
    }

    #[test]
    fn a_saved_message_says_so_above_its_author() {
        use airc_daemon::api::{LaterItem, LaterList};

        let ctx = Context::default();
        crate::theme::install(&ctx);
        let message = |id: &str| Message {
            position: 1,
            id: id.into(),
            sub: None,
            author: "0001:aa".into(),
            owner: "0001:aa".into(),
            author_kind: None,
            timestamp_ms: 1_785_000_000_000,
            kind: "chat".into(),
            text: "hello".into(),
            refers_to: None,
            mentions: Vec::new(),
            attachments: Vec::new(),
            forwarded: None,
            addressed: false,
            hops: 0,
        };
        let item = |id: &str, remind_ms: Option<u64>, due: bool| LaterItem {
            channel: "ch:a".into(),
            message: id.into(),
            saved_ms: 1,
            remind_ms,
            due,
            entry: None,
        };
        let mut later = crate::later::Later::default();
        assert!(later.receive(
            &ctx,
            Ok(LaterList {
                items: vec![
                    item("msg:due", Some(5), true),
                    item("msg:kept", None, false)
                ],
                more: false,
            }),
        ));
        let layout = |id: &str| {
            let mut out = None;
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let row = Row::layout(
                    ui,
                    &message(id),
                    Some("Alice"),
                    &HashMap::new(),
                    600.0,
                    false,
                    &TimeZone::UTC,
                );
                out = Some((
                    row.height,
                    row.saved.map(|(galley, _)| galley.text().to_owned()),
                ));
            });
            output.textures_delta.clear();
            out.unwrap()
        };
        let (plain, none) = layout("msg:other");
        let (due_height, due) = layout("msg:due");
        let (_, kept) = layout("msg:kept");
        assert_eq!(
            (none, due.as_deref(), kept.as_deref()),
            (None, Some("Reminder due"), Some("Saved for later"))
        );
        assert_eq!(due_height, plain + super::SAVED_HEIGHT);
    }

    #[test]
    fn reminder_choices_are_in_the_future_and_in_order() {
        let now = u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap();
        let choices = reminder_choices();
        assert_eq!(
            choices.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
            [
                "In 20 minutes",
                "In 1 hour",
                "In 3 hours",
                "Tomorrow morning",
                "Next Monday morning"
            ]
        );
        assert_eq!(choices[0].1.abs_diff(now + 20 * 60_000) / 1000, 0);
        assert!(choices.iter().all(|(_, at)| *at > now));
        // Tomorrow morning is never after next Monday morning.
        assert!(choices[3].1 <= choices[4].1);
    }
}
