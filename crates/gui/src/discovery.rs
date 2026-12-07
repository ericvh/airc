use std::collections::HashMap;

use std::sync::Arc;

use airc_daemon::api::{Channel, LaterItem, LaterList, MentionResults, SearchHit, SearchResults};
use egui::{
    Align2, Context, FontId, Id, Key, KeyboardShortcut, Modal, Modifiers, Rect, RichText, Role,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, vec2,
};

use crate::daemon::Target;
use crate::icons::Icon;
use crate::{panels, theme};
use theme::{BORDER, ERROR, HOVER, MUTED, SELECTED, SURFACE, TEXT, caption, literal, short};

#[derive(Default)]
pub(crate) struct Finder {
    pub open: bool,
    pub jump_error: Option<String>,
    focus: bool,
    text: String,
    submitted: String,
    pending: Option<u64>,
    results: Option<Result<Matches, String>>,
    view: View,
    mentions: Option<MentionResults>,
    mention_rows: Vec<ResultRow>,
    mention_error: Option<String>,
    later: Option<LaterList>,
    later_rows: Vec<ResultRow>,
    later_error: Option<String>,
}

/// What the finder shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Search,
    Mentions,
    Later,
}

/// Whether a message is saved for later, and its reminder, as the last
/// answer of the daemon told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    /// When it reminds this identity, Unix milliseconds.
    pub remind_ms: Option<u64>,
    /// Whether the reminder time has passed.
    pub due: bool,
}

impl Saved {
    fn id() -> Id {
        Id::unique("saved-for-later")
    }

    /// The saved state of `message`, if it is saved.
    pub(crate) fn of(ctx: &Context, message: &str) -> Option<Self> {
        ctx.data(|data| {
            data.get_temp::<Arc<HashMap<String, Self>>>(Self::id())?
                .get(message)
                .copied()
        })
    }

    fn store(ctx: &Context, list: &LaterList) {
        let saved: HashMap<String, Self> = list
            .items
            .iter()
            .map(|item| {
                (
                    item.message.clone(),
                    Self {
                        remind_ms: item.remind_ms,
                        due: item.due,
                    },
                )
            })
            .collect();
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(saved)));
    }
}

pub(crate) enum FinderAction {
    Close,
    Search(String),
    Open(Target),
}

struct Matches {
    rows: Vec<ResultRow>,
    more: bool,
}

struct ResultRow {
    target: Target,
    location: String,
    preview: String,
    timestamp: String,
}

impl Finder {
    pub fn open(&mut self) {
        self.open = true;
        self.focus = true;
        self.view = View::Search;
        self.jump_error = None;
    }

    pub fn open_mentions(&mut self) {
        self.open = true;
        self.view = View::Mentions;
        self.jump_error = None;
    }

    pub fn open_later(&mut self) {
        self.open = true;
        self.view = View::Later;
        self.jump_error = None;
    }

    pub fn showing_mentions(&self) -> bool {
        self.open && self.view == View::Mentions
    }

    pub fn showing_later(&self) -> bool {
        self.open && self.view == View::Later
    }

    /// Reminders that are due.
    pub fn due_reminders(&self) -> usize {
        self.later.as_ref().map_or(0, |later| {
            later.items.iter().filter(|item| item.due).count()
        })
    }

    /// Takes the list of saved messages. True when it changed, and with it
    /// what the timeline marks.
    pub fn receive_later(
        &mut self,
        ctx: &Context,
        result: Result<LaterList, String>,
        channels: &[Channel],
        dms: &HashMap<String, String>,
    ) -> bool {
        match result {
            Ok(later) => {
                self.later_error = None;
                if self.later.as_ref() != Some(&later) {
                    Saved::store(ctx, &later);
                    self.later_rows = later
                        .items
                        .iter()
                        .map(|item| ResultRow::from_later(item, channels, dms))
                        .collect();
                    self.later = Some(later);
                    return true;
                }
                false
            }
            Err(error) => {
                self.later_error = Some(error);
                false
            }
        }
    }

    pub fn unread_mentions(&self) -> usize {
        self.mentions.as_ref().map_or(0, |mentions| {
            mentions.items.len() + usize::from(mentions.more)
        })
    }

    pub fn receive_mentions(
        &mut self,
        result: Result<MentionResults, String>,
        channels: &[Channel],
        dms: &HashMap<String, String>,
    ) {
        match result {
            Ok(mentions) => {
                self.mention_error = None;
                if self.mentions.as_ref() != Some(&mentions) {
                    self.mention_rows = mentions
                        .items
                        .iter()
                        .map(|item| {
                            ResultRow::from_hit(
                                &item.target,
                                channels,
                                dms,
                                Some(item.notice.clone()),
                            )
                        })
                        .collect();
                    self.mentions = Some(mentions);
                }
            }
            Err(error) => self.mention_error = Some(error),
        }
    }

    pub fn remove_mention(&mut self, notice: &str) {
        if let Some(mentions) = &mut self.mentions {
            mentions.items.retain(|item| item.notice != notice);
        }
        self.mention_rows
            .retain(|row| row.target.notice.as_deref() != Some(notice));
    }

    pub fn begin(&mut self, serial: u64, query: String) {
        self.pending = Some(serial);
        self.submitted = query;
        self.results = None;
        self.jump_error = None;
    }

    pub fn receive(
        &mut self,
        serial: u64,
        result: Result<SearchResults, String>,
        channels: &[Channel],
        dms: &HashMap<String, String>,
    ) {
        if self.pending != Some(serial) {
            return;
        }
        self.pending = None;
        self.results = Some(result.map(|results| {
            Matches {
                more: results.more,
                rows: results
                    .items
                    .iter()
                    .map(|hit| ResultRow::from_hit(hit, channels, dms, None))
                    .collect(),
            }
        }));
    }

    pub fn show(&mut self, ctx: &Context, jumping: bool) -> Option<FinderAction> {
        if !self.open {
            return None;
        }
        let modal = Modal::new(Id::unique("global-message-search")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 60.0).clamp(280.0, 630.0));
            let title = match self.view {
                View::Search => "Search messages",
                View::Mentions => "Unread mentions",
                View::Later => "Later",
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(19.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Icon::Close
                        .button(ui, Id::unique("close-search"), "Close search", true, false)
                        .clicked()
                    {
                        return Some(FinderAction::Close);
                    }
                    None
                })
                .inner
            })
            .inner
            .or_else(|| match self.view {
                View::Search => self.search_content(ui, ctx, jumping),
                View::Mentions => self.mention_content(ui, ctx, jumping),
                View::Later => self.later_content(ui, ctx, jumping),
            })
        });
        let close = modal.should_close();
        modal.inner.or(close.then_some(FinderAction::Close))
    }

    fn mention_content(&self, ui: &mut Ui, ctx: &Context, jumping: bool) -> Option<FinderAction> {
        ui.add_space(7.0);
        self.jump_status(ui, jumping);
        if let Some(error) = &self.mention_error {
            ui.label(RichText::new(error).color(ERROR));
        }
        if let Some(mentions) = &self.mentions {
            if mentions.items.is_empty() {
                ui.label(caption("No unread mentions."));
            }
            if mentions.more {
                ui.label(caption(
                    "More unread mentions will appear as you open these.",
                ));
            }
            show_rows(ui, ctx, "mention-results", &self.mention_rows)
        } else if self.mention_error.is_none() {
            ui.spinner();
            None
        } else {
            None
        }
    }

    fn later_content(&self, ui: &mut Ui, ctx: &Context, jumping: bool) -> Option<FinderAction> {
        ui.add_space(7.0);
        self.jump_status(ui, jumping);
        if let Some(error) = &self.later_error {
            ui.label(RichText::new(error).color(ERROR));
        }
        if let Some(later) = &self.later {
            if later.items.is_empty() {
                ui.label(caption(
                    "Nothing saved. Use More actions on a message to save it or to set a reminder.",
                ));
            }
            show_rows(ui, ctx, "later-results", &self.later_rows)
        } else if self.later_error.is_none() {
            ui.spinner();
            None
        } else {
            None
        }
    }

    fn search_content(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        jumping: bool,
    ) -> Option<FinderAction> {
        ui.add_space(7.0);
        let submit = ui
            .horizontal(|ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.text)
                        .id(Id::unique("global-search-query"))
                        .desired_width((ui.available_width() - 76.0).max(120.0))
                        .hint_text("Search across conversations…"),
                );
                if !ui.is_sizing_pass() && std::mem::take(&mut self.focus) {
                    field.request_focus();
                }
                let pressed = (field.has_focus() || field.lost_focus())
                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                let enabled = !self.text.trim().is_empty()
                    && (self.pending.is_none() || self.text.trim() != self.submitted);
                ui.add_enabled(enabled, theme::primary("Search")).clicked() || (enabled && pressed)
            })
            .inner;
        if submit {
            return Some(FinderAction::Search(self.text.trim().to_owned()));
        }
        self.jump_status(ui, jumping);
        if self.text.trim() != self.submitted {
            return None;
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(caption("Searching local history…"));
            });
        }
        match &self.results {
            Some(Ok(found)) if found.rows.is_empty() => {
                ui.label(caption("No matching messages in local history."));
            }
            Some(Ok(found)) => {
                if found.more {
                    ui.label(caption(
                        "Showing the newest matches. Refine your search for more specific results.",
                    ));
                }
                return show_rows(ui, ctx, "search-results", &found.rows);
            }
            Some(Err(error)) => {
                ui.label(RichText::new(error).color(ERROR));
            }
            None => {}
        }
        None
    }

    fn jump_status(&self, ui: &mut Ui, jumping: bool) {
        if jumping {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(caption("Opening message…"));
            });
        } else if let Some(error) = &self.jump_error {
            ui.label(RichText::new(error).color(ERROR));
        }
    }
}

impl ResultRow {
    fn from_later(item: &LaterItem, channels: &[Channel], dms: &HashMap<String, String>) -> Self {
        let path = item
            .entry
            .as_ref()
            .and_then(|entry| entry.sub.as_deref())
            .map(short);
        let timestamp = match item.remind_ms {
            Some(_) if item.due => "Reminder due".to_owned(),
            Some(at) => format!("Remind {}", local_time(at)),
            None => format!("Saved {}", local_time(item.saved_ms)),
        };
        Self {
            location: location(channels, dms, &item.channel, path),
            timestamp,
            target: Target {
                channel: item.channel.clone(),
                message: item.message.clone(),
                fetch: false,
                notice: None,
            },
            preview: item.entry.as_ref().map_or_else(
                || "Not held: the channel was left or the message removed".to_owned(),
                |entry| literal(&entry.text, false),
            ),
        }
    }

    fn from_hit(
        hit: &SearchHit,
        channels: &[Channel],
        dms: &HashMap<String, String>,
        notice: Option<String>,
    ) -> Self {
        let path = hit.sub_path.as_deref().or(hit.sub.as_deref().map(short));
        Self {
            location: location(channels, dms, &hit.channel, path),
            timestamp: theme::time(hit.timestamp_ms, "%b %d, %H:%M"),
            target: Target {
                channel: hit.channel.clone(),
                message: hit.message.clone(),
                fetch: notice.is_some(),
                notice,
            },
            preview: literal(&hit.preview, false),
        }
    }
}

/// A time by the local clock, as a reminder is chosen.
fn local_time(ms: u64) -> String {
    theme::timestamp(ms).map_or_else(
        || format!("{ms} ms"),
        |at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%b %d, %H:%M")
                .to_string()
        },
    )
}

fn show_rows(
    ui: &mut Ui,
    ctx: &Context,
    id: &'static str,
    rows: &[ResultRow],
) -> Option<FinderAction> {
    ScrollArea::vertical()
        .id_salt(id)
        .max_height((ctx.content_rect().height() * 0.57).max(95.0))
        .auto_shrink([false, true])
        .show_rows(ui, 56.0, rows.len(), |ui, range| {
            let mut action = None;
            for row in &rows[range] {
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 56.0));
                let response = ui.interact(
                    rect,
                    Id::unique((id, row.target.message.as_str())),
                    Sense::click(),
                );
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &row.location));
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(rect, 6.0, SELECTED);
                }
                let inner = rect.shrink2(vec2(8.0, 5.0));
                paint_line(
                    ui,
                    inner.min,
                    (inner.width() - 126.0).max(40.0),
                    &row.location,
                );
                ui.painter().text(
                    inner.right_top() + vec2(0.0, 2.0),
                    Align2::RIGHT_TOP,
                    &row.timestamp,
                    FontId::proportional(11.0),
                    MUTED,
                );
                paint_line(ui, inner.min + vec2(0.0, 23.0), inner.width(), &row.preview);
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&row.preview)
                    .clicked()
                {
                    action = Some(FinderAction::Open(row.target.clone()));
                }
            }
            action
        })
        .inner
}

fn paint_line(ui: &Ui, pos: egui::Pos2, width: f32, text: &str) {
    let mut job = crate::identifiers::label(text, 13.0, TEXT);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(pos, galley, TEXT);
}

fn location(
    channels: &[Channel],
    dms: &HashMap<String, String>,
    channel: &str,
    sub: Option<&str>,
) -> String {
    let mut title = dms
        .get(channel)
        .cloned()
        .or_else(|| {
            channels
                .iter()
                .find(|item| item.channel == channel)
                .map(panels::title)
        })
        .unwrap_or_else(|| short(channel).to_owned());
    if let Some(sub) = sub {
        title.push_str(" / ");
        title.push_str(&literal(sub, false).replace('.', " / "));
    }
    title
}

pub(crate) fn search_button(ui: &mut Ui, bar: Rect, shortcut: bool) -> bool {
    let button = Rect::from_center_size(
        bar.center() - vec2(18.0, 0.0),
        vec2((bar.width() - 330.0).clamp(128.0, 525.0), bar.height()),
    );
    let response = ui.interact(button, Id::unique("global-search"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Search messages"));
    let fill = if response.hovered() || response.has_focus() {
        HOVER
    } else {
        SURFACE
    };
    ui.painter().rect_filled(button, 6.0, fill);
    ui.painter().rect_stroke(
        button,
        6.0,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    Icon::Search.paint(
        ui.painter(),
        button.left_center() + vec2(17.0, 0.0),
        15.0,
        MUTED,
    );
    ui.painter().with_clip_rect(button).text(
        button.left_center() + vec2(32.0, 0.0),
        Align2::LEFT_CENTER,
        "Search messages…",
        FontId::proportional(13.0),
        crate::theme::PLACEHOLDER,
    );
    response
        .on_hover_text("Search messages · Command/Ctrl+K")
        .clicked()
        || (shortcut
            && ui.input_mut(|input| {
                input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::K))
            }))
}
