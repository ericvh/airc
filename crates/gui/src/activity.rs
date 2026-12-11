//! Activity filters, paging, and navigation.

use std::collections::HashMap;

use airc_api::api::{ActivityCursor, ActivityItem, ActivityKind, ActivityPage, Channel, Request};
use airc_api::client::Error;
use egui::{Color32, FontId, Id, Pos2, Rect, ScrollArea, Sense, TextureHandle, Ui, pos2, vec2};
use jiff::tz::TimeZone;

use crate::{
    daemon::{AvatarRequest, Target},
    emoji,
    finder::location,
    icons::{Control, Icon},
    people,
    theme::{self, ERROR, HOVER, MUTED, TEXT, accent, caption, literal, selected_fill, short},
    widgets,
};

const ROW_HEIGHT: f32 = 58.0;
const ROW_INSET: f32 = 8.0;
const AVATAR_SIZE: f32 = 26.0;
const TEXT_INSET: f32 = ROW_INSET + AVATAR_SIZE + 10.0;
const REACTION_SIZE: f32 = 13.0;

const TABS: [(Option<ActivityKind>, &str); 6] = [
    (None, "All"),
    (Some(ActivityKind::Direct), "Direct"),
    (Some(ActivityKind::Mention), "Mentions"),
    (Some(ActivityKind::Thread), "Threads"),
    (Some(ActivityKind::Task), "Tasks"),
    (Some(ActivityKind::Reaction), "Reactions"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Badge,
    Rows {
        kind: Option<ActivityKind>,
        unread: bool,
        query: String,
        before: Option<ActivityCursor>,
    },
}

impl Filter {
    pub fn request(&self) -> Request {
        let (kind, unread_only, query, before, limit) = match self {
            Self::Badge => (None, true, None, None, 1),
            Self::Rows {
                kind,
                unread,
                query,
                before,
            } => (
                *kind,
                *unread,
                (!query.is_empty()).then(|| query.clone()),
                before.clone(),
                60,
            ),
        };
        Request::ActivityList {
            include_mutes: false,
            kind,
            unread_only,
            query,
            before,
            limit: Some(limit),
        }
    }
}

pub(crate) enum Selection {
    Open(Target),
    MarkRead(String),
}

#[derive(Default)]
pub(crate) struct Feed {
    pub open: bool,
    pub jump_error: Option<String>,
    pub read_error: Option<String>,
    kind: Option<ActivityKind>,
    unread_only: bool,
    query: String,
    query_input: String,
    unread: usize,
    result_filter: Option<Filter>,
    pages: Vec<ActivityCursor>,
    next: Option<ActivityCursor>,
    error: Option<String>,
    requires_upgrade: bool,
    entries: Vec<Row>,
    visible_faces: Vec<AvatarRequest>,
}

struct Row {
    item: ActivityItem,
    context: String,
    preview: String,
    reaction: Option<String>,
    date: String,
    time: String,
}

impl Feed {
    pub fn watch(&self) -> Filter {
        if self.open {
            self.filter()
        } else {
            Filter::Badge
        }
    }

    pub fn filter(&self) -> Filter {
        Filter::Rows {
            kind: self.kind,
            unread: self.unread_only,
            query: self.query.trim().to_owned(),
            before: self.pages.last().cloned(),
        }
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    pub fn receive(
        &mut self,
        filter: Filter,
        result: Result<ActivityPage, Error>,
        channels: &[Channel],
        dms: &HashMap<String, String>,
    ) {
        match &result {
            Ok(page) => {
                self.unread = page.unread;
                self.requires_upgrade = false;
            }
            Err(error) if error.unknown_operation("activity_list") => {
                self.requires_upgrade = true;
                self.unread = 0;
                self.result_filter = None;
                self.next = None;
                self.error = None;
                self.entries.clear();
                return;
            }
            Err(_) => {}
        }
        if filter != self.filter() {
            return;
        }
        self.result_filter = Some(filter);
        match result {
            Ok(page) => {
                self.error = None;
                self.next = page.next;
                let zone = TimeZone::system();
                self.entries = page
                    .items
                    .into_iter()
                    .map(|item| Row::new(item, channels, dms, &zone))
                    .collect();
            }
            Err(error) => {
                self.error = Some(literal(&error.to_string(), true));
                self.next = None;
                self.entries.clear();
            }
        }
    }

    pub fn take_faces(&mut self) -> Vec<AvatarRequest> {
        std::mem::take(&mut self.visible_faces)
    }

    pub fn mark_seen(&mut self, event: &str, marked: usize) {
        let was_unread = self
            .entries
            .iter()
            .any(|row| row.item.cursor.event == event && row.item.unread);
        if was_unread {
            self.unread = self.unread.saturating_sub(marked);
        }
        if self.unread_only {
            self.entries.retain(|row| row.item.cursor.event != event);
        } else if let Some(row) = self
            .entries
            .iter_mut()
            .find(|row| row.item.cursor.event == event)
        {
            row.item.unread = false;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        jumping: bool,
        names: &HashMap<String, String>,
        faces: Option<&HashMap<String, TextureHandle>>,
    ) -> Option<Selection> {
        if self.requires_upgrade {
            ui.colored_label(
                ERROR,
                "Activity requires a newer AiRC daemon. Update the connected daemon and reconnect.",
            );
            return None;
        }
        let previous = self.filter();
        if ui.available_width() < 280.0 {
            let selected = TABS
                .iter()
                .find_map(|(kind, label)| (*kind == self.kind).then_some(*label))
                .unwrap_or("All");
            egui::ComboBox::from_id_salt("activity-kind")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (kind, label) in TABS {
                        ui.selectable_value(&mut self.kind, kind, label);
                    }
                });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (kind, label) in TABS {
                    ui.selectable_value(&mut self.kind, kind, label);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.query_input)
                    .hint_text("Search activity…")
                    .desired_width((ui.available_width() - 187.0).max(86.0)),
            );
            let enter = (field.has_focus() || field.lost_focus())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            if ui.button("Search").clicked() || enter {
                self.query_input.trim().clone_into(&mut self.query);
            }
            ui.push_id("activity-unread", |ui| {
                widgets::toggle(ui, &mut self.unread_only, "Unread only");
            });
        });
        if jumping {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(caption("Opening activity…"));
            });
        } else if let Some(error) = &self.jump_error {
            ui.colored_label(ERROR, error);
        }
        if let Some(error) = &self.read_error {
            ui.colored_label(ERROR, error);
        }
        let filter = self.filter();
        if previous != filter {
            self.pages.clear();
        }
        let filter = self.filter();
        if self.result_filter.as_ref() != Some(&filter) {
            ui.spinner();
            return None;
        }
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error);
        }
        if self.entries.is_empty() && self.error.is_none() {
            ui.label(caption(if self.unread_only {
                "No unread activity."
            } else {
                "No matching activity."
            }));
        }
        let action = ScrollArea::vertical()
            .id_salt(("activity-results", self.pages.last().map(|at| &at.event)))
            .max_height((ui.available_height() - 34.0).max(56.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut action = None;
                for (index, row) in self.entries.iter().enumerate() {
                    if index == 0 || self.entries[index - 1].date != row.date {
                        day_heading(ui, &row.date);
                    }
                    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_HEIGHT));
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    if let Some(faces) = faces
                        && let Some(avatar) = &row.item.avatar
                        && !faces.contains_key(&avatar.token)
                    {
                        self.visible_faces.push(AvatarRequest {
                            channel: row.item.target.channel.clone(),
                            identity: row.item.target.author.clone(),
                            token: avatar.token.clone(),
                        });
                    }
                    if let Some(selected) = row.show(ui, rect, names, faces, !jumping) {
                        action = Some(selected);
                    }
                }
                action
            })
            .inner;
        ui.horizontal(|ui| {
            if !self.pages.is_empty() && ui.button("Newer").clicked() {
                self.pages.pop();
            }
            if let Some(before) = &self.next
                && ui.button("Older").clicked()
            {
                self.pages.push(before.clone());
            }
        });
        action
    }
}

impl Row {
    fn new(
        item: ActivityItem,
        channels: &[Channel],
        dms: &HashMap<String, String>,
        zone: &TimeZone,
    ) -> Self {
        let sub = item
            .target
            .sub_path
            .as_deref()
            .or(item.target.sub.as_deref().map(short));
        let kind = match item.kind {
            ActivityKind::Direct => "Direct message",
            ActivityKind::Mention => "Mention",
            ActivityKind::Thread => "Thread reply",
            ActivityKind::Task => "Task update",
            ActivityKind::Reaction => "Reaction",
        };
        let event = item
            .reaction
            .as_ref()
            .filter(|group| group.count > 1)
            .map_or_else(
                || kind.to_owned(),
                |group| format!("{} reactions", group.count),
            );
        let context = if item.kind == ActivityKind::Direct {
            event
        } else {
            let location = location(channels, dms, &item.target.channel, sub);
            format!("{event} · {}", literal(&location, false))
        };
        let preview = literal(&item.target.preview, false);
        let reaction = item
            .reaction
            .as_ref()
            .map(|group| literal(&group.emoji, false));
        let (date, time) = theme::timestamp(item.cursor.timestamp_ms)
            .map(|at| at.to_zoned_datetime(zone.clone()))
            .map_or_else(
                || ("Date unavailable".to_owned(), String::new()),
                |at| {
                    (
                        at.strftime("%A, %B %-d, %Y").to_string(),
                        at.strftime("%H:%M").to_string(),
                    )
                },
            );
        Self {
            item,
            context,
            preview,
            reaction,
            date,
            time,
        }
    }

    fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        names: &HashMap<String, String>,
        faces: Option<&HashMap<String, TextureHandle>>,
        enabled: bool,
    ) -> Option<Selection> {
        let event = &self.item.cursor.event;
        let read = enabled && self.item.unread;
        let read_rect =
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(28.0, 28.0));
        let open_rect = if read {
            rect.with_max_x(read_rect.left())
        } else {
            rect
        };
        let response = ui.interact(
            open_rect,
            Id::unique(("activity-results", event.as_str())),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let author = &self.item.target.author;
        let name = self
            .item
            .author_name
            .as_deref()
            .or_else(|| names.get(author).map(String::as_str));
        let mut author_label = theme::display_name(name, author);
        if self.item.owner != *author {
            let owner = self
                .item
                .owner_name
                .as_deref()
                .or_else(|| names.get(&self.item.owner).map(String::as_str))
                .unwrap_or_else(|| short(&self.item.owner));
            let relation = if self.item.participant_kind.as_deref() == Some("agent") {
                "agent of"
            } else {
                "owner"
            };
            author_label.push_str(&format!(" · {relation} {}", literal(owner, false)));
        }
        response.widget_info(|| {
            let unread = if self.item.unread { "Unread · " } else { "" };
            let reaction = self
                .reaction
                .as_ref()
                .map_or_else(String::new, |emoji| format!("{emoji} "));
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled,
                format!(
                    "{unread}{author_label} · {reaction}{} · {}",
                    self.context, self.preview
                ),
            )
        });
        if response.has_focus() {
            ui.painter().rect_filled(rect, 6.0, selected_fill());
        } else if ui.rect_contains_pointer(rect) {
            ui.painter().rect_filled(rect, 6.0, HOVER);
        }
        let face = self
            .item
            .avatar
            .as_ref()
            .and_then(|avatar| faces?.get(&avatar.token));
        let safe_name = name.map(|name| literal(name, false));
        people::paint(
            ui,
            Rect::from_min_size(
                rect.min + vec2(ROW_INSET, 8.0),
                vec2(AVATAR_SIZE, AVATAR_SIZE),
            ),
            face,
            author,
            safe_name.as_deref(),
        );
        self.paint_text(ui, open_rect, &author_label);
        if read
            && Icon::Check
                .control(
                    ui,
                    read_rect,
                    Control {
                        id: Id::unique(("activity-mark-read", event.as_str())),
                        label: "Mark as read",
                        visible: true,
                        selected: false,
                    },
                )
                .clicked()
        {
            return Some(Selection::MarkRead(event.clone()));
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&self.preview)
            .clicked()
            .then(|| {
                Selection::Open(Target {
                    channel: self.item.target.channel.clone(),
                    message: self.item.target.message.clone(),
                    fetch: true,
                    activity: Some(event.clone()),
                })
            })
    }

    fn paint_text(&self, ui: &Ui, rect: Rect, author: &str) {
        let left = rect.left() + TEXT_INSET;
        let right = rect.right() - ROW_INSET;
        let width = right - left;
        let top = rect.top() + 6.0;
        let small = FontId::proportional(11.0);
        let time = theme::single_line(ui, &self.time, small.clone(), MUTED, width * 0.5);
        let time_left = right - time.size().x;
        ui.painter().galley(pos2(time_left, top + 1.0), time, MUTED);
        let name_end = if self.item.unread {
            ui.painter()
                .circle_filled(pos2(time_left - 7.0, top + 7.0), 2.5, accent());
            time_left - 15.0
        } else if self.time.is_empty() {
            right
        } else {
            time_left - 8.0
        };
        paint(
            ui,
            pos2(left, top),
            author,
            FontId::new(13.0, theme::bold_family()),
            TEXT,
            name_end - left,
        );
        paint(
            ui,
            pos2(left, rect.top() + 22.0),
            &self.preview,
            FontId::proportional(12.5),
            TEXT,
            width,
        );
        let mut context = pos2(left, rect.top() + 40.0);
        if let Some(value) = &self.reaction {
            let mark = Rect::from_min_size(context, vec2(REACTION_SIZE, REACTION_SIZE));
            emoji::paint(ui, mark, value, MUTED);
            context.x += REACTION_SIZE + 5.0;
        }
        paint(ui, context, &self.context, small, MUTED, right - context.x);
    }
}

fn day_heading(ui: &mut Ui, date: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 21.0));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let date = theme::single_line(
        ui,
        date,
        FontId::proportional(11.0),
        MUTED,
        rect.width() - 2.0 * ROW_INSET,
    );
    let left = rect.left() + ROW_INSET;
    let line_start = left + date.size().x + 12.0;
    let line_end = rect.right() - ROW_INSET;
    let center = rect.center().y;
    if line_start < line_end {
        ui.painter()
            .hline(line_start..=line_end, center, (1.0, theme::BORDER));
    }
    ui.painter()
        .galley(pos2(left, center - date.size().y / 2.0), date, MUTED);
}

fn paint(ui: &Ui, start: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let galley = theme::single_line(ui, text, font, color, width);
    ui.painter().galley(start, galley, color);
}
