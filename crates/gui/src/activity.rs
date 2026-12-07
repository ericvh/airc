//! Activity filters, paging, and read-only presentation.

use std::collections::HashMap;

use airc_daemon::api::{
    ActivityCursor, ActivityItem, ActivityKind, ActivityPage, Channel, Request,
};
use airc_daemon::client::Error;
use egui::{Align2, FontId, Id, Pos2, Rect, ScrollArea, Sense, TextureHandle, Ui, vec2};
use jiff::tz::TimeZone;

use crate::{
    daemon::{AvatarRequest, Target},
    discovery::location,
    icons::Icon,
    people,
    theme::{self, ACCENT, ERROR, MUTED, SELECTED, TEXT, caption, literal, short},
};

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
            kind,
            unread_only,
            query,
            before,
            limit: Some(limit),
        }
    }
}

#[derive(Default)]
pub(crate) struct Feed {
    pub open: bool,
    pub jump_error: Option<String>,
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
    location: String,
    preview: String,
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
    ) -> Option<Target> {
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
                self.query = self.query_input.trim().to_owned();
            }
            ui.push_id("activity-unread", |ui| {
                ui.checkbox(&mut self.unread_only, "Unread only");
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
            .show_rows(ui, 62.0, self.entries.len(), |ui, range| {
                let mut action = None;
                for index in range {
                    let row = &self.entries[index];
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
                    let starts_day = index == 0 || self.entries[index - 1].date != row.date;
                    if row.show(ui, names, faces, starts_day, !jumping) {
                        action = Some(Target {
                            channel: row.item.target.channel.clone(),
                            message: row.item.target.message.clone(),
                            fetch: true,
                            activity: Some(row.item.cursor.event.clone()),
                        });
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
        let location = match item.kind {
            ActivityKind::Direct => "Direct".to_owned(),
            ActivityKind::Thread => {
                format!(
                    "{} · thread",
                    location(channels, dms, &item.target.channel, sub)
                )
            }
            _ => location(channels, dms, &item.target.channel, sub),
        };
        let preview = item.reaction.as_ref().map_or_else(
            || literal(&item.target.preview, false),
            |group| {
                format!(
                    "{} · {}",
                    literal(&group.emoji, false),
                    literal(&item.target.preview, false)
                )
            },
        );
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
            location,
            preview,
            date,
            time,
        }
    }

    fn show(
        &self,
        ui: &mut Ui,
        names: &HashMap<String, String>,
        faces: Option<&HashMap<String, TextureHandle>>,
        starts_day: bool,
        enabled: bool,
    ) -> bool {
        let (_, cell) = ui.allocate_space(vec2(ui.available_width(), 62.0));
        if starts_day {
            ui.painter().text(
                cell.left_top() + vec2(7.0, 0.0),
                Align2::LEFT_TOP,
                &self.date,
                FontId::proportional(11.0),
                MUTED,
            );
            ui.painter()
                .hline(cell.x_range(), cell.top() + 15.0, (1.0, theme::BORDER));
        }
        let rect = Rect::from_min_max(cell.min + vec2(0.0, 17.0), cell.max);
        let response = ui.interact(
            rect,
            Id::unique(("activity-results", self.item.cursor.event.as_str())),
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
        let mut author_label =
            name.map_or_else(|| short(author).to_owned(), |name| literal(name, false));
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
        if let Some(group) = self.item.reaction.as_ref().filter(|group| group.count > 1) {
            author_label.push_str(&format!(" + {}", group.count - 1));
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled,
                format!("{author_label} · {} · {}", self.location, self.preview),
            )
        });
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 6.0, SELECTED);
        }
        if self.item.unread {
            ui.painter()
                .circle_filled(rect.left_center() + vec2(5.0, 0.0), 2.4, ACCENT);
        }
        let face = self
            .item
            .avatar
            .as_ref()
            .and_then(|avatar| faces?.get(&avatar.token));
        let safe_name = name.map(|name| literal(name, false));
        people::paint(
            ui,
            Rect::from_center_size(rect.left_center() + vec2(26.0, 0.0), vec2(26.0, 26.0)),
            face,
            author,
            safe_name.as_deref(),
        );
        let icon = match self.item.kind {
            ActivityKind::Direct => Icon::Direct,
            ActivityKind::Mention => Icon::Mention,
            ActivityKind::Thread => Icon::Reply,
            ActivityKind::Task => Icon::Check,
            ActivityKind::Reaction => Icon::React,
        };
        icon.paint(
            ui.painter(),
            rect.left_center() + vec2(52.0, 8.0),
            14.0,
            MUTED,
        );
        let start = rect.min + vec2(64.0, 3.0);
        let main_width = (rect.width() - 64.0).max(0.0);
        let tail_width = (main_width * 0.44).min(220.0);
        let meta = format!("{} · {}", self.location, self.time);
        paint(
            ui,
            start,
            &author_label,
            main_width - tail_width - 8.0,
            TEXT,
        );
        let galley = theme::single_line(ui, &meta, FontId::proportional(11.0), MUTED, tail_width);
        ui.painter().galley(
            Pos2::new(rect.right() - galley.size().x - 5.0, start.y),
            galley,
            MUTED,
        );
        paint(
            ui,
            start + vec2(0.0, 18.0),
            &self.preview,
            main_width - 5.0,
            TEXT,
        );
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&self.preview)
            .clicked()
    }
}

fn paint(ui: &Ui, start: Pos2, text: &str, width: f32, color: egui::Color32) {
    let galley = theme::single_line(ui, text, FontId::proportional(12.0), color, width.max(1.0));
    ui.painter().galley(start, galley, color);
}
