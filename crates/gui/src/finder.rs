use std::collections::HashMap;

use airc_api::api::{Channel, ChannelKind, SearchHit, SearchResults};
use egui::{
    Align2, Context, FontId, Id, Key, Modal, Modifiers, Rect, RichText, Role, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, vec2,
};

use crate::daemon::Target;
use crate::icons::{Duotone, Icon};
use crate::{panels, theme};
use theme::{BORDER, ERROR, HOVER, MUTED, SURFACE, TEXT, caption, literal, selected_fill, short};

#[derive(Default)]
pub(crate) struct Finder {
    pub open: bool,
    pub jump_error: Option<String>,
    focus: bool,
    text: String,
    search: Option<Search>,
}

const REFERENCE: &str = "airc:message:v1/";

pub(crate) fn reference(channel: &str, message: &str) -> String {
    format!("{REFERENCE}{channel}/{message}")
}

fn parse_reference(text: &str) -> Option<Target> {
    let (channel, message) = text.strip_prefix(REFERENCE)?.split_once('/')?;
    let channel = airc_api::text::channel(&airc_api::text::parse_channel(channel)?);
    let message = airc_api::text::message(&airc_api::text::parse_message(message)?);
    Some(Target {
        channel,
        message,
        fetch: false,
        activity: None,
    })
}

pub(crate) enum FinderAction {
    Close,
    Search(String),
    RevealIgnored(String),
    InvalidReference,
    Open(Target),
}

struct Search {
    query: String,
    include_ignored: bool,
    outcome: SearchOutcome,
}

enum SearchOutcome {
    Pending(u64),
    Finished(Result<Matches, String>),
}

struct Matches {
    rows: Vec<ResultRow>,
    more: bool,
    omitted: usize,
}

struct ResultRow {
    target: Target,
    location: String,
    preview: String,
    timestamp_ms: u64,
}

impl Finder {
    pub fn open(&mut self) {
        self.open = true;
        self.focus = true;
        self.jump_error = None;
    }

    /// Puts `text` in the search field.
    pub fn set_text(&mut self, text: &str) {
        text.clone_into(&mut self.text);
    }

    pub fn begin(&mut self, serial: u64, query: String, include_ignored: bool) {
        self.search = Some(Search {
            query,
            include_ignored,
            outcome: SearchOutcome::Pending(serial),
        });
        self.jump_error = None;
    }

    /// Drops a revealed query and any answer still on its way.
    pub fn hide_ignored(&mut self) {
        self.search.take_if(|search| search.include_ignored);
    }

    pub fn receive(
        &mut self,
        serial: u64,
        result: Result<SearchResults, String>,
        channels: &[Channel],
        dms: &HashMap<String, String>,
    ) {
        let Some(search) = self.search.as_mut().filter(
            |search| matches!(search.outcome, SearchOutcome::Pending(pending) if pending == serial),
        ) else {
            return;
        };
        search.outcome = SearchOutcome::Finished(result.map(|results| {
            Matches {
                more: results.more,
                omitted: results.omitted,
                rows: results
                    .items
                    .iter()
                    .map(|hit| ResultRow::from_hit(hit, channels, dms))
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
            ui.horizontal(|ui| {
                ui.label(RichText::new("Search messages").strong().size(19.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Icon::Close
                        .button(ui, Id::unique("close-search"), "Close", true, false)
                        .clicked()
                    {
                        return Some(FinderAction::Close);
                    }
                    None
                })
                .inner
            })
            .inner
            .or_else(|| self.search_content(ui, ctx, jumping))
        });
        let close = modal.should_close();
        modal.inner.or(close.then_some(FinderAction::Close))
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
                        .hint_text("Search across conversations or paste a reference…"),
                );
                if !ui.is_sizing_pass() && std::mem::take(&mut self.focus) {
                    field.request_focus();
                }
                let pressed = (field.has_focus() || field.lost_focus())
                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                let text = self.text.trim();
                let pending = self.search.as_ref().is_some_and(|search| {
                    search.query == text && matches!(search.outcome, SearchOutcome::Pending(_))
                });
                let enabled = !text.is_empty() && !pending && !jumping;
                let label = if text.starts_with(REFERENCE) {
                    "Open"
                } else {
                    "Search"
                };
                ui.add_enabled(enabled, theme::primary(label)).clicked() || (enabled && pressed)
            })
            .inner;
        if submit {
            let text = self.text.trim();
            return Some(if text.starts_with(REFERENCE) {
                parse_reference(text).map_or(FinderAction::InvalidReference, FinderAction::Open)
            } else {
                FinderAction::Search(text.to_owned())
            });
        }
        self.jump_status(ui, jumping);
        let search = self
            .search
            .as_ref()
            .filter(|search| self.text.trim() == search.query)?;
        let SearchOutcome::Finished(results) = &search.outcome else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(caption("Searching local history…"));
            });
            return None;
        };
        if let Ok(found) = results
            && found.omitted != 0
            && ui
                .link(format!("Show {} ignored matches", found.omitted))
                .clicked()
        {
            return Some(FinderAction::RevealIgnored(search.query.clone()));
        }
        match results {
            Ok(found) if found.rows.is_empty() => {
                ui.label(caption("No matching messages in local history."));
            }
            Ok(found) => {
                if found.more {
                    ui.label(caption(
                        "Showing the newest matches. Refine your search for more specific results.",
                    ));
                }
                return show_rows(ui, ctx, "search-results", &found.rows);
            }
            Err(error) => {
                ui.label(RichText::new(error).color(ERROR));
            }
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
    fn from_hit(hit: &SearchHit, channels: &[Channel], dms: &HashMap<String, String>) -> Self {
        let path = hit.sub_path.as_deref().or(hit.sub.as_deref().map(short));
        Self {
            location: location(channels, dms, &hit.channel, path),
            timestamp_ms: hit.timestamp_ms,
            target: Target {
                channel: hit.channel.clone(),
                message: hit.message.clone(),
                fetch: false,
                activity: None,
            },
            preview: if hit.ignored {
                format!("[Ignored] {}", literal(&hit.preview, false))
            } else {
                literal(&hit.preview, false)
            },
        }
    }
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
                    ui.painter().rect_filled(rect, 6.0, selected_fill());
                }
                let inner = rect.shrink2(vec2(8.0, 5.0));
                paint_line(
                    ui,
                    inner.min,
                    (inner.width() - 126.0).max(40.0),
                    &row.location,
                );
                let timestamp = crate::time::Local::of(ui.ctx())
                    .date_time(row.timestamp_ms)
                    .unwrap_or_default();
                ui.painter().text(
                    inner.right_top() + vec2(0.0, 2.0),
                    Align2::RIGHT_TOP,
                    timestamp,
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

pub(crate) fn location(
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
                .map(|item| {
                    if item.kind == ChannelKind::Group {
                        format!("#{}", panels::title(item))
                    } else {
                        panels::title(item)
                    }
                })
        })
        .unwrap_or_else(|| short(channel).to_owned());
    if let Some(sub) = sub {
        title.push_str(" / ");
        title.push_str(&literal(sub, false).replace('.', " / "));
    }
    title
}

pub(crate) fn search_button(ui: &mut Ui, bar: Rect) -> bool {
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
    Icon::Search.paint_duotone(
        ui.painter(),
        button.left_center() + vec2(17.0, 0.0),
        15.0,
        Duotone::on(MUTED, fill),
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
}
