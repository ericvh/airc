use std::collections::{HashMap, hash_map::Entry};
use std::ops::Range;

use airc_daemon::api::{HistoryPage, Message, MessageActivity};
use egui::{Align2, FontId, Rect, ScrollArea, Stroke, Ui, vec2};
use jiff::{civil::Date, tz::TimeZone};

use crate::message::{Action, LayoutUpdate, Permissions, Row, RowLayout};
use crate::previews;
use crate::theme::{self, BORDER, MUTED};

const ESTIMATE: f32 = 77.0;
const GROUPED_ESTIMATE: f32 = 36.0;
const DAY_HEIGHT: f32 = 38.0;
const GROUP_GAP_MS: u64 = 5 * 60 * 1000;
const OVERSCAN: f32 = 160.0;

pub(crate) struct Timeline {
    pub page: Option<HistoryPage>,
    rows: HashMap<u64, Row>,
    activity: HashMap<String, MessageActivity>,
    chronology: Vec<Chronology>,
    zone: TimeZone,
    offsets: Vec<f32>,
    width: f32,
    fence_width: f32,
    max_fence_height: f32,
    scale: f32,
    next_offset: Option<f32>,
    state: Option<egui::scroll_area::State>,
    pub at_end: bool,
    jump: Option<Jump>,
    highlight: Option<String>,
    /// In a thread pane, the message the thread starts with. A reply to it
    /// shows no link back to it.
    pub thread_root: Option<String>,
    start_at_end: bool,
    /// Set when a new page arrives while the view is at the end: the next
    /// frame places the view at the new end before drawing, so rows that
    /// leave the top of the page do not shift it for a frame.
    pin_end: bool,
    #[cfg(test)]
    eager: bool,
    #[cfg(test)]
    builds: usize,
}

struct Chronology {
    divider: Option<String>,
    continued: bool,
}

impl Chronology {
    fn divider_height(&self) -> f32 {
        self.divider.as_ref().map_or(0.0, |_| DAY_HEIGHT)
    }
}

fn chronology(items: &[Message], zone: &TimeZone) -> Vec<Chronology> {
    let mut previous: Option<(&Message, Option<Date>)> = None;
    items
        .iter()
        .map(|item| {
            let day = theme::timestamp(item.timestamp_ms)
                .map(|time| time.to_zoned_datetime(zone.clone()).date());
            let divider = if previous.is_none_or(|(_, prior_day)| prior_day != day) {
                Some(day.map_or_else(
                    || "Date unavailable".into(),
                    |day| day.strftime("%A, %B %-d, %Y").to_string(),
                ))
            } else {
                None
            };
            let continued = previous.is_some_and(|(prior, prior_day)| {
                day.is_some()
                    && day == prior_day
                    && item.author == prior.author
                    && item.owner == prior.owner
                    && item.author_kind == prior.author_kind
                    && item
                        .timestamp_ms
                        .checked_sub(prior.timestamp_ms)
                        .is_some_and(|gap| gap <= GROUP_GAP_MS)
            });
            previous = Some((item, day));
            Chronology { divider, continued }
        })
        .collect()
}

enum Jump {
    End,
    Message(String),
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            page: None,
            rows: HashMap::new(),
            activity: HashMap::new(),
            chronology: Vec::new(),
            zone: TimeZone::system(),
            offsets: vec![0.0],
            width: 0.0,
            fence_width: 0.0,
            max_fence_height: 0.0,
            scale: 0.0,
            next_offset: None,
            state: None,
            at_end: true,
            jump: None,
            highlight: None,
            thread_root: None,
            start_at_end: true,
            pin_end: false,
            #[cfg(test)]
            eager: false,
            #[cfg(test)]
            builds: 0,
        }
    }
}

impl Timeline {
    pub fn reset(&mut self, at_end: bool) {
        self.page = None;
        self.rows.clear();
        self.activity.clear();
        self.chronology.clear();
        self.reindex();
        self.next_offset = None;
        self.jump = None;
        self.highlight = None;
        self.state = None;
        self.start_at_end = at_end;
        self.at_end = at_end;
        self.pin_end = false;
    }

    pub fn item(&self, id: &str) -> Option<&Message> {
        self.page.as_ref()?.items.iter().find(|m| m.id == id)
    }

    #[cfg(test)]
    pub fn accept(&mut self, page: HistoryPage) {
        self.accept_with_activity(page, Vec::new());
    }

    pub fn accept_with_activity(&mut self, page: HistoryPage, activity: Vec<MessageActivity>) {
        let activity: HashMap<_, _> = activity
            .into_iter()
            .map(|item| (item.message.clone(), item))
            .collect();
        if self.page.as_ref() == Some(&page) && self.activity == activity {
            return;
        }
        let old_y = self
            .next_offset
            .unwrap_or_else(|| self.state.map_or(0.0, |s| s.unclamped_offset().y));
        let anchor = (!self.at_end)
            .then(|| {
                let old = self.page.as_ref()?;
                let index = self.index_at(old_y);
                Some((old.items.get(index)?.position, old_y - self.row_top(index)))
            })
            .flatten();
        let chronology = chronology(&page.items, &self.zone);
        if let Some(previous) = &self.page {
            self.rows.retain(|position, row| {
                let old = previous
                    .items
                    .binary_search_by_key(position, |message| message.position);
                let new = page
                    .items
                    .binary_search_by_key(position, |message| message.position);
                old.ok().zip(new.ok()).is_some_and(|(old, new)| {
                    if previous.items[old] != page.items[new]
                        || self.chronology[old].continued != chronology[new].continued
                    {
                        return false;
                    }
                    if self.activity.get(&previous.items[old].id)
                        != activity.get(&page.items[new].id)
                    {
                        row.mark_activity_changed();
                    }
                    true
                })
            });
        }
        self.page = Some(page);
        self.activity = activity;
        self.chronology = chronology;
        self.reindex();
        self.pin_end = self.at_end && self.jump.is_none();
        if let Some((position, intra)) = anchor {
            let index = self.page.as_ref().map_or(0, |page| {
                page.items.partition_point(|m| m.position < position)
            });
            self.next_offset = Some(self.row_top(index) + intra);
        }
    }

    /// Clears cached row geometry so visible messages are laid out again.
    pub(crate) fn invalidate_layout(&mut self) {
        self.rows.clear();
        self.reindex();
    }

    pub(crate) fn mark_layout(&mut self, update: LayoutUpdate<'_>) {
        if let Some(page) = &self.page {
            for message in &page.items {
                if let Some(row) = self.rows.get_mut(&message.position) {
                    row.mark_layout(message, self.activity.get(&message.id), update);
                }
            }
        }
    }

    pub(crate) fn menu_target(&self) -> Option<&str> {
        let page = self.page.as_ref()?;
        self.highlight
            .as_ref()
            .and_then(|id| page.items.iter().find(|item| &item.id == id))
            .filter(|item| {
                matches!(
                    item.kind.as_str(),
                    "chat" | "forward" | "request" | "progress" | "result"
                )
            })
            .or_else(|| {
                page.items.iter().rev().find(|item| {
                    matches!(
                        item.kind.as_str(),
                        "chat" | "forward" | "request" | "progress" | "result"
                    )
                })
            })
            .map(|item| item.id.as_str())
    }

    pub(crate) fn is_watched(&self, target: &str) -> bool {
        // The daemon omits activity for unwatched messages with no replies or reactions.
        self.activity
            .get(target)
            .is_some_and(|activity| activity.watched == Some(true))
    }

    pub fn jump_to(&mut self, id: String) {
        self.highlight = Some(id.clone());
        self.jump = Some(Jump::Message(id));
    }

    pub fn jump_latest(&mut self) {
        self.highlight = None;
        self.jump = Some(Jump::End);
    }

    fn reindex(&mut self) {
        self.offsets.clear();
        self.offsets.push(0.0);
        if let Some(page) = &self.page {
            let mut sum = 0.0;
            for (item, calendar) in page.items.iter().zip(&self.chronology) {
                sum += calendar.divider_height()
                    + self.rows.get(&item.position).map_or_else(
                        || {
                            let estimate = if calendar.continued {
                                GROUPED_ESTIMATE
                            } else {
                                ESTIMATE
                            };
                            estimate + Row::estimated_attachment_height(item, self.width)
                        },
                        |row| row.height,
                    );
                self.offsets.push(sum);
            }
        }
    }

    /// Lays out the row at `index` if it has no layout yet, and fits its
    /// image previews. True if its height may have changed.
    fn measure(
        &mut self,
        ui: &Ui,
        index: usize,
        names: &HashMap<String, String>,
        previews: Option<&previews::View<'_>>,
    ) -> bool {
        let Some(page) = &self.page else {
            return false;
        };
        let message = &page.items[index];
        let layout = RowLayout {
            width: self.width,
            fence_width: self.fence_width,
            max_fence_height: self.max_fence_height,
            channel: previews.map(|view| view.channel),
            continued: self.chronology[index].continued,
            zone: &self.zone,
            prior_syntax: None,
        };
        let activity = self.activity.get(&message.id);
        let (row, mut measured) = match self.rows.entry(message.position) {
            Entry::Occupied(entry) => {
                let row = entry.into_mut();
                let changed = row.refresh_layout(ui, message, names, layout, activity);
                (row, changed)
            }
            Entry::Vacant(entry) => {
                let name = names.get(&message.author).map(String::as_str);
                let in_thread = self.thread_root.is_some() && message.refers_to == self.thread_root;
                let mut row =
                    Row::layout(ui, message, name, names, layout).without_reference(in_thread);
                row.set_activity(activity, names);
                #[cfg(test)]
                {
                    self.builds += 1;
                }
                (entry.insert(row), true)
            }
        };
        if let Some(view) = previews {
            measured |= row.fit_previews(message, view);
        }
        measured
    }

    /// Measures the rows a view pinned to the end shows, from the last
    /// upwards, so that the end it sticks to is exact before it moves.
    fn measure_end(
        &mut self,
        ui: &Ui,
        height: f32,
        names: &HashMap<String, String>,
        previews: Option<&previews::View<'_>>,
    ) {
        let count = self.page.as_ref().map_or(0, |page| page.items.len());
        let mut measured = false;
        let mut filled = 0.0;
        for index in (0..count).rev() {
            measured |= self.measure(ui, index, names, previews);
            filled += self.chronology[index].divider_height()
                + self
                    .page
                    .as_ref()
                    .and_then(|page| self.rows.get(&page.items[index].position))
                    .map_or(ESTIMATE, |row| row.height);
            if filled > height + OVERSCAN {
                break;
            }
        }
        if measured {
            let old_total = self.total();
            self.reindex();
            self.pin_end |= self.at_end && self.jump.is_none() && self.total() != old_total;
        }
    }

    fn visible_rows(&self, viewport: Rect, count: usize) -> Range<usize> {
        self.index_at((viewport.top() - OVERSCAN).max(0.0))
            .min(count)..(self.index_at(viewport.bottom() + OVERSCAN) + 1).min(count)
    }

    /// Measures all rows in the corrected viewport before any of them paint.
    fn measure_viewport(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        names: &HashMap<String, String>,
        previews: Option<&previews::View<'_>>,
    ) -> (Range<usize>, f32) {
        let count = self.page.as_ref().map_or(0, |page| page.items.len());
        let mut visible = self.visible_rows(viewport, count);
        #[cfg(test)]
        if self.eager {
            self.rows.clear();
            visible = 0..count;
        }
        let anchor = self.index_at(viewport.top());
        let keep_anchor =
            anchor < count && viewport.top() >= 0.0 && !self.at_end && self.jump.is_none();
        let inset = viewport.top() - self.offsets[anchor];
        let mut measured = visible.start..visible.start;
        let mut shift = 0.0;
        loop {
            let mut changed = false;
            for index in (visible.start..measured.start).chain(measured.end..visible.end) {
                changed |= self.measure(ui, index, names, previews);
            }
            if !changed {
                break;
            }
            self.reindex();
            ui.request_repaint();
            if keep_anchor {
                let height = self.offsets[anchor + 1] - self.offsets[anchor];
                let max = (self.total() - viewport.height()).max(0.0);
                let y = (self.offsets[anchor] + inset.min(height)).clamp(0.0, max);
                shift = y - viewport.top();
            }
            let corrected = self.visible_rows(viewport.translate(vec2(0.0, shift)), count);
            if corrected.start >= visible.start && corrected.end <= visible.end {
                break;
            }
            measured = visible.clone();
            visible = visible.start.min(corrected.start)..visible.end.max(corrected.end);
        }
        (visible, shift)
    }

    fn row_top(&self, index: usize) -> f32 {
        self.offsets[index]
            + self
                .chronology
                .get(index)
                .map_or(0.0, Chronology::divider_height)
    }

    fn index_at(&self, y: f32) -> usize {
        self.offsets
            .partition_point(|&edge| edge <= y)
            .saturating_sub(1)
    }

    fn total(&self) -> f32 {
        self.offsets.last().copied().unwrap_or_default()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        names: &HashMap<String, String>,
        can: Permissions,
        composer_inset: i8,
        mut previews: Option<previews::View<'_>>,
    ) -> Option<Action> {
        let pane_width = ui.available_width();
        let width = pane_width.floor().max(160.0);
        let fence_width = Row::fence_width(pane_width, composer_inset);
        let scale = ui.ctx().pixels_per_point();
        if self.width != width || self.fence_width != fence_width || self.scale != scale {
            self.width = width;
            self.fence_width = fence_width;
            self.scale = scale;
            self.invalidate_layout();
        }
        let viewport_height = ui.available_height();
        self.max_fence_height = (viewport_height / 3.0).floor();
        if (self.at_end && self.jump.is_none()) || self.start_at_end {
            self.measure_end(ui, viewport_height, names, previews.as_ref());
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("timeline")
            .auto_shrink([false, false])
            .stick_to_bottom(self.at_end && self.jump.is_none())
            .animated(true);
        if self.state.is_none() || (self.start_at_end && self.page.is_some()) {
            let offset = if self.start_at_end {
                (self.total() - viewport_height).max(0.0)
            } else {
                0.0
            };
            scroll = scroll.vertical_scroll_offset(offset);
            self.start_at_end = self.page.is_none();
            self.pin_end = false;
        } else if std::mem::take(&mut self.pin_end) {
            self.next_offset = None;
            scroll = scroll.vertical_scroll_offset((self.total() - viewport_height).max(0.0));
        } else if let Some(offset) = self.next_offset.take() {
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        let mut correction = None;
        let output = scroll.show_viewport(ui, |ui, viewport| {
            let (visible, shift) = self.measure_viewport(ui, viewport, names, previews.as_ref());
            let origin = ui.min_rect().min - vec2(0.0, shift);
            if shift != 0.0 {
                correction = Some((viewport.top(), viewport.top() + shift));
            }
            ui.set_min_size(vec2(width, self.total()));
            let mut action = None;
            if let Some(page) = &self.page {
                for index in visible {
                    let item = &page.items[index];
                    if let Some(day) = &self.chronology[index].divider {
                        let bounds = Rect::from_min_size(
                            origin + vec2(0.0, self.offsets[index]),
                            vec2(width, DAY_HEIGHT),
                        );
                        if bounds.intersects(ui.clip_rect()) {
                            let button = self.thread_root.is_none().then(|| {
                                let date = theme::timestamp(item.timestamp_ms)
                                    .map(|at| at.to_zoned_datetime(self.zone.clone()).date());
                                (ui.scope_id().with(("jump-date", item.id.as_str())), date)
                            });
                            if let Some(response) =
                                day_divider(ui, bounds, day, button.map(|(id, _)| id))
                                && let Some(choice) = crate::date_jump::show(
                                    &response,
                                    &self.zone,
                                    button.and_then(|(_, date)| date),
                                )
                            {
                                action = Some(Action::JumpDate(choice));
                            }
                        }
                    }
                    let top_left = origin + vec2(0.0, self.row_top(index));
                    let row = &self.rows[&item.position];
                    let rect = Rect::from_min_size(top_left, vec2(width, row.height));
                    if rect.intersects(ui.clip_rect()) {
                        let highlighted = self.highlight.as_ref() == Some(&item.id);
                        action = row
                            .show(ui, rect, item, can, highlighted, previews.as_mut())
                            .or(action);
                    }
                }
            }
            // Set the timeline's scroll delta after the nested fence areas
            // have finished, so they cannot consume its jump.
            if let Some(jump) = self.jump.as_ref() {
                let max = (self.total() - viewport.height()).max(0.0);
                let target = match jump {
                    Jump::End => Some(max),
                    Jump::Message(id) => self.page.as_ref().and_then(|page| {
                        page.items
                            .iter()
                            .position(|item| item.id == *id)
                            .map(|index| {
                                ((self.row_top(index) + self.offsets[index + 1]
                                    - viewport.height())
                                    * 0.5)
                                    .clamp(0.0, max)
                            })
                    }),
                };
                let remaining = target.unwrap_or(viewport.top()) - viewport.top();
                let wheel = ui.rect_contains_pointer(ui.clip_rect())
                    && ui.input(|input| {
                        input.smooth_scroll_delta().y != 0.0 || input.is_scrolling()
                    });
                if remaining.abs() < 1.0 || wheel {
                    if self.page.is_some() {
                        self.jump = None;
                    }
                } else {
                    ui.scroll_with_delta(vec2(0.0, -remaining));
                }
            }
            action
        });
        let max = (self.total() - output.inner_rect.height()).max(0.0);
        let offset = output.state.unclamped_offset().y;
        // egui handles wheel and scrollbar movement after painting. Carry
        // that movement forward from the corrected position.
        self.next_offset = correction.map(|(before, after)| {
            let movement = offset - before.clamp(0.0, max);
            (after + movement).clamp(0.0, max)
        });
        self.state = Some(output.state);
        self.at_end = self.next_offset.unwrap_or(offset) >= max - 2.0;
        output.inner
    }
}

fn day_divider(
    ui: &Ui,
    rect: Rect,
    label: &str,
    button: Option<egui::Id>,
) -> Option<egui::Response> {
    let painter = ui.painter();
    let line = rect.shrink2(vec2(crate::message::INSET, 0.0));
    painter.hline(
        line.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, BORDER),
    );
    let text = painter.layout_no_wrap(label.to_owned(), FontId::proportional(11.5), MUTED);
    let text_rect = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
    // The date sits in a pill on the line.
    let pill = text_rect.expand2(vec2(12.0, 5.0));
    let response = button.map(|id| {
        let response = ui.interact(pill, id, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        response.on_hover_text("Jump to a date")
    });
    painter.rect(
        pill,
        pill.height() / 2.0,
        if response.as_ref().is_some_and(egui::Response::hovered) {
            theme::HOVER
        } else {
            theme::BACKGROUND
        },
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );
    painter.galley(text_rect.min, text, MUTED);
    response
}

#[cfg(test)]
mod tests;
