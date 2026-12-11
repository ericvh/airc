//! Message rows shared by the timeline and thread panes.

mod activity;
mod body;
mod details;
mod kind;
mod layout;
mod quote;
mod toolbar;

use std::sync::Arc;

use activity::Activity;
use body::BodyLayout;
use kind::{Kind, Presentation, RowStyle};
use layout::StaleLayout;
pub(crate) use layout::{LayoutUpdate, RowLayout};
use quote::Quote;
use toolbar::Toolbar;

use airc_api::api::Message;
use jiff::tz::TimeZone;

use crate::icons::Icon;
use crate::previews;
use crate::typography::Typography;
use egui::{Align2, Color32, FontId, Galley, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{
    self, BORDER, MESSAGE_HOVER, MESSAGE_TARGET, MUTED, SURFACE, TEXT, WARNING, accent, caption,
    message_mark, short,
};
#[cfg(test)]
pub(crate) use activity::reaction_probe;
pub(crate) use details::Details;
pub(crate) use kind::{REASONS, reason_label};

pub(crate) const INSET: f32 = 20.0;
const TEXT_LEFT: f32 = 66.0;
/// A card: where its label and its text start below the top of its frame,
/// the space kept below the frame, and the height all of it adds to a row.
const CARD_LABEL: f32 = 9.0;
const CARD_TEXT: f32 = 31.0;
const CARD_BELOW: f32 = 7.0;
const CARD_HEIGHT: f32 = CARD_TEXT + CARD_BELOW + 7.0;
/// The marker under the text of an edited message, which opens its edits.
pub(crate) const EDITED: &str = "(edited)";
/// The height of the line that holds [`EDITED`].
const EDITED_HEIGHT: f32 = 18.0;
/// The height of the line that links an entry to the one it refers to.
const REFERENCE_HEIGHT: f32 = 22.0;

/// The space between a card's frame and its text, left and right together.
const CARD_PADDING: f32 = 24.0;

/// Share of a row's usable width that its text fills.
const TEXT_SHARE: f32 = 0.9;

/// Width at which the text of a row `width` points wide wraps: 90% of what
/// is left beside the avatar and inside the insets, and inside the frame of
/// a card. The other 10% stays clear at the right.
pub(crate) fn text_width(width: f32, card: bool) -> f32 {
    let usable = width - TEXT_LEFT - INSET - if card { CARD_PADDING } else { 0.0 };
    (usable * TEXT_SHARE).max(40.0)
}
const AVATAR_OVERSHOOT: f32 = 1.0;
/// Cap height of the author font as a fraction of its size.
const CAP_HEIGHT: f32 = 0.72;

/// What the reader can do with the messages of a stream.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Permissions<'a> {
    /// Whether the reader can write in it: reply and react.
    pub write: bool,
    /// Whether its threads can be watched: a group channel has thread
    /// watching, a direct channel has none.
    pub watch: bool,
    /// Whether a message can be marked unread: the client is connected.
    pub unread: bool,
    /// Which edits and retractions the conversation allows.
    pub revising: Revising,
    /// The ignore rules when the app is ready to change them.
    pub ignores: Option<crate::ignores::InChannel<'a>>,
}

#[cfg(test)]
impl Permissions<'_> {
    /// A connected writer in a group channel that allows edits.
    pub(crate) const fn writer() -> Self {
        Self {
            write: true,
            watch: true,
            unread: true,
            ignores: None,
            revising: Revising {
                edit: true,
                retract: true,
                moderate: false,
            },
        }
    }
}

/// A chat message `id` by `author`, its own owner, at position 1, with no
/// text, for tests to fill in.
#[cfg(test)]
pub(crate) fn chat_message(id: &str, author: &str) -> Message {
    Message {
        ignored: false,
        position: 1,
        id: id.into(),
        sub: None,
        author: author.into(),
        owner: author.into(),
        author_kind: None,
        timestamp_ms: 1_785_000_000_000,
        kind: airc_api::api::MessageKind::Chat,
        text: String::new(),
        refers_to: None,
        mentions: Vec::new(),
        attachments: Vec::new(),
        forwarded: None,
        addressed: false,
        hops: 0,
        edited: None,
        retraction: None,
        notice: None,
        first_card: false,
        renamed_from: None,
    }
}

/// Which edits and retractions a conversation allows the reader, as far
/// as the client knows. The daemon judges each request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Revising {
    /// Whether authors may edit their chat messages: the channel policy
    /// allows it, or the channel is direct.
    pub edit: bool,
    /// Whether the reader may retract its own chat messages.
    pub retract: bool,
    /// Whether the reader may retract other members' chat messages as a
    /// moderator: an admin, or an operator where the channel policy
    /// permits.
    pub moderate: bool,
}

impl Revising {
    /// What a conversation allows the reader. A direct channel (not
    /// `group`) has no channel policy: both members edit and retract their
    /// own once a policy read of a group channel answered (`revisions`),
    /// which shows that the daemon knows edits. A group channel allows
    /// nothing without its `policy`, which may be unread because its daemon
    /// predates edits or the read failed; with it, the reader's `role`
    /// decides moderation.
    pub(crate) fn of(
        group: bool,
        revisions: bool,
        policy: Option<&airc_api::api::ChannelPolicy>,
        role: Option<airc_api::api::Role>,
    ) -> Self {
        use airc_api::api::Role;
        if !group {
            return Self {
                edit: revisions,
                retract: revisions,
                moderate: false,
            };
        }
        let Some(policy) = policy else {
            return Self::default();
        };
        let moderate = match role {
            Some(Role::Admin) => true,
            Some(Role::Operator) => policy.operator_retraction,
            _ => false,
        };
        Self {
            edit: policy.edits,
            retract: true,
            moderate,
        }
    }
}

pub(crate) enum Action {
    JumpDate(Option<u64>),
    Patch(std::sync::Arc<crate::patch::Diff>),
    PatchAttachment {
        message: String,
        attachment: airc_api::api::AttachmentRef,
    },
    SaveAttachment {
        message: String,
        attachment: airc_api::api::AttachmentRef,
    },
    Reply(String),
    Inspect(String),
    CopyReference(String),
    ShowTask(String),
    /// Hides this thread or the author's chat in the selected scope.
    Ignore {
        id: String,
        identity: Option<String>,
        everywhere: bool,
    },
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
    Participant(String),
    /// Edit one of the reader's own chat messages.
    Edit(String),
    /// Retract a chat message: the reader's own, or as a moderator.
    Retract {
        id: String,
        moderation: bool,
    },
    /// Show the revisions of an edited message.
    Revisions(String),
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
    /// Whether the message was edited: a marker under its text.
    edited: bool,
    /// For the message of a countdown, when it ends in Unix milliseconds:
    /// a line under its text counts down to it.
    countdown: Option<u64>,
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

/// A link of `text` laid out from the left of `rect`, below a message's
/// text, with `hover` shown on hover.
fn inline_link(ui: &mut Ui, rect: Rect, text: RichText, hover: Option<&str>) -> egui::Response {
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(
            egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Min),
        ),
        |ui| {
            let link = ui.add(egui::Link::new(text));
            match hover {
                Some(hover) => link.on_hover_text(hover),
                None => link,
            }
        },
    )
    .inner
}

/// Offset of the first line's baseline from the top of the galley.
fn baseline(galley: &Galley, size: f32) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(0.8 * size)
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
            accent(),
        ),
        None => ("Saved for later".to_owned(), accent()),
    };
    let galley =
        ui.painter()
            .layout_no_wrap(text, FontId::proportional(typography.label_size()), color);
    Some((galley, color))
}

impl Row {
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        message: &Message,
        can: Permissions<'_>,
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
                ui.painter().rect_filled(marker, 1.0, message_mark());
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
        let mut participant = false;
        let header = if let Some((author, metrics)) = self.author.as_ref().zip(self.header) {
            let avatar = Rect::from_min_size(
                pos2(rect.left() + INSET, top + metrics.avatar),
                vec2(metrics.size, metrics.size),
            );
            crate::people::avatar(ui, avatar, &message.author, self.name.as_deref());
            let picture = ui.interact(avatar, id.with("avatar"), egui::Sense::click());
            picture.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Show participant")
            });
            participant = picture.clicked();
            picture.on_hover_ui(|ui| {
                crate::participant::glance(ui, &message.author, self.name.as_deref());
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
                crate::participant::glance(ui, &message.author, self.name.as_deref());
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
        let body_right =
            left + text_width(rect.width(), card) + if card { CARD_PADDING } else { 0.0 };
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
        let mut patch_action = self
            .body
            .show(ui, id, start, &message.id)
            .map(Action::Patch);

        let mut action = direct
            .then(|| Action::Direct(message.author.clone()))
            .or_else(|| participant.then(|| Action::Participant(message.author.clone())));
        // The original a forward names, under its comment.
        let below_body = start.y + self.body.height;
        let mut quoted = self.quote.as_ref().map_or(0.0, Quote::height);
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
        if let Some(at_ms) = self.countdown {
            let now_ms = airc_api::text::now_ms();
            let line = crate::countdown::line(ui.ctx(), at_ms, now_ms);
            let rect = Rect::from_min_size(
                pos2(start.x, below_body + quoted),
                vec2(body_right - start.x, EDITED_HEIGHT),
            );
            let color = if at_ms > now_ms { accent() } else { MUTED };
            // An hourglass before the line marks it as a countdown.
            Icon::Hourglass.paint(
                ui.painter(),
                pos2(rect.left() + 6.0, rect.center().y),
                12.0,
                color,
            );
            let rect = rect.with_min_x(rect.left() + 16.0);
            // Derived from the text and the clock: not part of the message.
            ui.put(
                rect,
                egui::Label::new(RichText::new(line).small().color(color))
                    .selectable(false)
                    .truncate(),
            );
            if let Some(left_ms) = at_ms.checked_sub(now_ms) {
                // The line shows seconds in the last hour, else minutes.
                let step = if left_ms < 3_600_000 { 1000 } else { 30_000 };
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(step.min(left_ms + 1)));
            }
            quoted += EDITED_HEIGHT;
        }
        if self.edited {
            let marker = Rect::from_min_size(
                pos2(start.x, below_body + quoted),
                vec2((body_right - start.x).min(80.0), EDITED_HEIGHT),
            );
            let shown = inline_link(
                ui,
                marker,
                RichText::new(EDITED).small().color(MUTED),
                Some("Show edits"),
            );
            if shown.clicked() {
                action = Some(Action::Revisions(message.id.clone()));
            }
            quoted += EDITED_HEIGHT;
        }
        if let Some(label) = self.reference {
            let pos = pos2(start.x, below_body + quoted + 1.0);
            let target_rect = Rect::from_min_size(pos, vec2((body_right - pos.x).min(160.0), 19.0));
            if inline_link(
                ui,
                target_rect,
                RichText::new(label).small().color(accent()),
                None,
            )
            .clicked()
            {
                // A moderation notice links to the retracted message in
                // its channel; other entries to the entry they refer to.
                action = match (&message.notice, &message.refers_to) {
                    (Some(notice), _) => Some(Action::Original {
                        channel: notice.channel.clone(),
                        message: notice.message.clone(),
                    }),
                    (None, Some(target)) => Some(Action::Reference { id: target.clone() }),
                    (None, None) => action,
                };
            }
        }

        let footer = below_body + quoted + if self.reference.is_some() { 23.0 } else { 5.0 };
        if let Some(attachment) =
            self.attachments
                .show(ui, pos2(start.x, footer), message, previews)
        {
            patch_action = Some(match attachment {
                crate::previews::AttachmentAction::Patch(attachment) => Action::PatchAttachment {
                    message: message.id.clone(),
                    attachment,
                },
                crate::previews::AttachmentAction::Save(attachment) => Action::SaveAttachment {
                    message: message.id.clone(),
                    attachment,
                },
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
