use std::collections::{HashMap, hash_map::Entry};
use std::ops::Range;
use std::time::Duration;

use airc_api::api::{HistoryPage, Message, MessageActivity, MessageKind};
use egui::{Align2, FontId, Rangef, Rect, ScrollArea, Stroke, Ui, vec2};
use jiff::tz::TimeZone;

mod chronology;
mod history;
pub(crate) use chronology::has_row;
pub(crate) use history::Edge;

use crate::message::{Action, LayoutUpdate, Permissions, Row, RowLayout};
use crate::previews;
use crate::theme::{self, BORDER, MUTED};
use chronology::{
    Change, Chronology, Snapshot, by_message, change, chronology, display_order, first_new,
};

const ESTIMATE: f32 = 77.0;
const GROUPED_ESTIMATE: f32 = 36.0;
const DAY_HEIGHT: f32 = 38.0;
const PAGE_LINK_HEIGHT: f32 = 34.0;
const NEW_HEIGHT: f32 = 30.0;
const OVERSCAN: f32 = 160.0;
const HIGHLIGHT: Duration = Duration::from_secs(2);

pub(crate) struct Timeline {
    /// The page as received, used for paging and acknowledgements.
    pub page: Option<HistoryPage>,
    /// There are newer messages outside the retained window.
    pub newer: bool,
    pub history: history::Window,
    rows: HashMap<u64, Row>,
    activity: HashMap<String, MessageActivity>,
    /// Page indices in the order they're drawn.
    order: Vec<usize>,
    chronology: Vec<Chronology>,
    zone: TimeZone,
    offsets: Vec<f32>,
    width: f32,
    fence_width: f32,
    viewport_height: f32,
    scale: f32,
    /// The palette generation the cached layouts were coloured with.
    palette: u64,
    next_offset: Option<f32>,
    pending_anchor: Option<(String, f32)>,
    state: Option<egui::scroll_area::State>,
    pub at_end: bool,
    pub painted_end: bool,
    /// Whether the newest message of the page lies wholly below the view.
    pub below: bool,
    jump: Option<Jump>,
    /// The destination remains the menu target after its tint expires.
    target: Option<String>,
    /// Keep expired deadlines until the row leaves the page so a refresh
    /// or a second scroll past the same message cannot restart its tint.
    highlight_until: HashMap<String, f64>,
    /// In a thread pane, the message the thread starts with. A reply to it
    /// shows no link back to it.
    pub thread_root: Option<String>,
    docked_thread: bool,
    start_at_end: bool,
    /// Set when a new page arrives while the view is at the end: the next
    /// frame places the view at the new end before drawing, so rows that
    /// leave the top of the page do not shift it for a frame.
    pin_end: bool,
    /// Whether the reader is at the end of the latest page in a focused
    /// window, where arriving messages are read as they are drawn. The
    /// owner sets it each frame.
    pub watched: bool,
    /// The read cursor when messages not read yet last arrived unwatched,
    /// or when it last moved back: the new-messages line is drawn past it.
    /// It stays as the cursor advances, until the conversation changes.
    new_after: Option<u64>,
    /// Whether everything displayed has been read since the line was placed.
    caught_up: bool,
    #[cfg(test)]
    painted_top: f32,
    #[cfg(test)]
    eager: bool,
    #[cfg(test)]
    builds: usize,
}

impl Chronology {
    fn day_height(&self) -> f32 {
        self.divider.as_ref().map_or(0.0, |_| DAY_HEIGHT)
    }

    fn divider_height(&self) -> f32 {
        self.day_height() + if self.new { NEW_HEIGHT } else { 0.0 }
    }
}

enum Jump {
    End,
    Message(String),
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            page: None,
            newer: false,
            history: history::Window::default(),
            rows: HashMap::new(),
            activity: HashMap::new(),
            order: Vec::new(),
            chronology: Vec::new(),
            zone: TimeZone::system(),
            offsets: vec![0.0],
            width: 0.0,
            fence_width: 0.0,
            viewport_height: 0.0,
            scale: 0.0,
            palette: crate::theme::generation(),
            next_offset: None,
            pending_anchor: None,
            state: None,
            at_end: true,
            painted_end: false,
            below: false,
            jump: None,
            target: None,
            highlight_until: HashMap::new(),
            thread_root: None,
            docked_thread: false,
            start_at_end: true,
            pin_end: false,
            watched: false,
            new_after: None,
            caught_up: true,
            #[cfg(test)]
            painted_top: 0.0,
            #[cfg(test)]
            eager: false,
            #[cfg(test)]
            builds: 0,
        }
    }
}

impl Timeline {
    /// The reveal control appears only while the page omits chat or ignore rules are bypassed.
    pub fn ignored_chat_control(&self, showing: bool) -> Option<(crate::icons::Icon, String)> {
        use crate::icons::Icon;
        if showing {
            return Some((Icon::Eye, "Hide ignored chat".into()));
        }
        let omitted = self.page.as_ref()?.omitted;
        (omitted > 0).then(|| (Icon::EyeOff, format!("Show ignored chat ({omitted})")))
    }

    /// Removes temporarily revealed rows while the daemon loads a filtered page.
    pub(crate) fn hide_ignored(&mut self) {
        if let Some(page) = &self.page
            && page.items.iter().any(|item| item.ignored)
        {
            let mut filtered = page.clone();
            filtered.items.retain(|item| !item.ignored);
            filtered.omitted += page.items.len() - filtered.items.len();
            let activity = self.activity.values().cloned().collect();
            self.accept_with_activity(filtered, activity);
        }
    }

    pub fn reset(&mut self, at_end: bool) {
        self.page = None;
        self.newer = false;
        self.history = history::Window::default();
        self.rows.clear();
        self.activity.clear();
        self.order.clear();
        self.chronology.clear();
        self.reindex();
        self.next_offset = None;
        self.pending_anchor = None;
        self.jump = None;
        self.target = None;
        self.highlight_until.clear();
        self.state = None;
        self.below = false;
        self.start_at_end = at_end;
        self.at_end = at_end;
        self.painted_end = false;
        self.pin_end = false;
        self.new_after = None;
        self.caught_up = true;
    }

    /// Places the new-messages line for `page`, whose displayed messages
    /// are `order`. A thread has no read cursor of its own and no line.
    fn place_new(&mut self, page: &HistoryPage, order: &[usize]) {
        if self.thread_root.is_some() {
            return;
        }
        let latest = order.iter().map(|&index| page.items[index].position).max();
        if latest.is_none_or(|latest| latest <= page.cursor) {
            self.caught_up = true;
            return;
        }
        let previous = self.page.as_ref().map(|page| page.cursor);
        let moved_back = previous.is_some_and(|cursor| page.cursor < cursor);
        let watched = self.watched && previous.is_some();
        if moved_back || (self.caught_up && !watched) {
            self.new_after = Some(page.cursor);
            self.caught_up = false;
        }
    }

    /// A first load establishes the baseline for subsequent live updates.
    pub fn advances(&self, last: Option<&Message>) -> bool {
        self.page
            .as_ref()
            .and_then(|page| page.items.last())
            .zip(last)
            .is_some_and(|(old, new)| old.position < new.position)
    }

    pub fn item(&self, id: &str) -> Option<&Message> {
        self.page.as_ref()?.items.iter().find(|m| m.id == id)
    }

    #[cfg(test)]
    pub fn accept(&mut self, page: HistoryPage) {
        self.accept_with_activity(page, Vec::new());
    }

    pub fn accept_with_activity(&mut self, page: HistoryPage, activity: Vec<MessageActivity>) {
        let activity = by_message(activity);
        if self.page.as_ref() == Some(&page) && self.activity == activity {
            return;
        }
        let old_y = self
            .next_offset
            .unwrap_or_else(|| self.state.map_or(0.0, |s| s.unclamped_offset().y));
        let anchor = self
            .page
            .as_ref()
            .filter(|_| !self.at_end || self.history.preserve)
            .and_then(|old| {
                let start = self.index_at(old_y);
                let end = (self.index_at(old_y + self.viewport_height) + 1).min(self.order.len());
                self.order
                    .get(start..end)?
                    .iter()
                    .copied()
                    .enumerate()
                    .find_map(|(offset, item)| {
                        let id = &old.items[item].id;
                        page.items
                            .iter()
                            .any(|message| &message.id == id)
                            .then(|| (id.clone(), old_y - self.row_top(start + offset)))
                    })
            });
        let order = display_order(&page.items, self.thread_root.as_deref());
        self.place_new(&page, &order);
        let new = first_new(&page.items, &order, self.new_after, page.older);
        let chronology = chronology(&page.items, &self.zone, &order, new);
        if let Some(previous) = &self.page {
            let before = Snapshot {
                items: &previous.items,
                chronology: &self.chronology,
                activity: &self.activity,
            };
            let after = Snapshot {
                items: &page.items,
                chronology: &chronology,
                activity: &activity,
            };
            self.rows
                .retain(|&position, row| match change(&before, &after, position) {
                    Change::Gone => false,
                    Change::Same => true,
                    Change::Activity => {
                        row.mark_activity_changed();
                        true
                    }
                });
        }
        let next_anchor = anchor.and_then(|(id, inset)| {
            order
                .iter()
                .position(|&source| page.items[source].id == id)
                .map(|index| (index, id, inset))
        });
        self.highlight_until
            .retain(|id, _| page.items.iter().any(|item| item.id == *id));
        self.page = Some(page);
        self.activity = activity;
        self.order = order;
        self.chronology = chronology;
        self.reindex();
        self.pin_end = self.at_end && self.jump.is_none() && !self.history.preserve;
        if let Some((index, id, intra)) = next_anchor {
            self.next_offset = Some(self.row_top(index) + intra);
            self.pending_anchor = Some((id, intra));
        }
    }

    /// Clears cached row geometry so visible messages are laid out again.
    pub(crate) fn invalidate_layout(&mut self) {
        self.rows.clear();
        self.reindex();
    }

    /// Moving a thread to or from the side pane changes wrapping even
    /// when the two containers have the same width.
    pub(crate) fn set_docked_thread(&mut self, docked: bool) {
        if self.docked_thread != docked {
            self.docked_thread = docked;
            self.invalidate_layout();
        }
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
        self.target
            .as_ref()
            .and_then(|id| page.items.iter().find(|item| &item.id == id))
            .filter(|item| {
                matches!(
                    item.kind,
                    MessageKind::Chat
                        | MessageKind::Forward
                        | MessageKind::Request
                        | MessageKind::Progress
                        | MessageKind::Result
                )
            })
            .or_else(|| {
                self.order
                    .iter()
                    .rev()
                    .map(|&index| &page.items[index])
                    .find(|item| {
                        matches!(
                            item.kind,
                            MessageKind::Chat
                                | MessageKind::Forward
                                | MessageKind::Request
                                | MessageKind::Progress
                                | MessageKind::Result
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
        self.highlight_until.remove(&id);
        self.target = Some(id.clone());
        self.jump = Some(Jump::Message(id));
    }

    pub fn jump_latest(&mut self) {
        self.target = None;
        self.jump = Some(Jump::End);
    }

    fn reindex(&mut self) {
        self.offsets.clear();
        let mut sum = 0.0;
        self.offsets.push(sum);
        if let Some(page) = &self.page {
            for &index in &self.order {
                let (item, calendar) = (&page.items[index], &self.chronology[index]);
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
        visible_frame: Option<u64>,
    ) -> bool {
        let Some(page) = &self.page else {
            return false;
        };
        let source_index = self.order[index];
        let message = &page.items[source_index];
        let channel = previews.map(|view| view.channel);
        let lease = crate::message::Lease::read(ui.ctx(), channel, &page.items, message, names);
        let layout = RowLayout {
            width: self.width,
            docked_thread: self.docked_thread,
            fence_width: self.fence_width,
            max_fence_height: (self.viewport_height / 3.0).floor(),
            channel,
            lease: lease.as_ref(),
            continued: self.chronology[source_index].continued,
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
            measured |= row.fit_previews(message, view, visible_frame);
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
        let mut measured = false;
        let mut filled = 0.0;
        let viewport = Rangef::new((self.total() - height).max(0.0), self.total());
        let frame = ui.ctx().cumulative_frame_nr();
        for index in (0..self.order.len()).rev() {
            let visible = self.visible_frame(index, viewport, frame);
            measured |= self.measure(ui, index, names, previews, visible);
            let source_index = self.order[index];
            filled += self.chronology[source_index].divider_height()
                + self
                    .page
                    .as_ref()
                    .and_then(|page| self.rows.get(&page.items[source_index].position))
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

    fn visible_frame(&self, index: usize, viewport: Rangef, frame: u64) -> Option<u64> {
        (self.row_top(index) < viewport.max && self.offsets[index + 1] > viewport.min)
            .then_some(frame)
    }

    /// Measures all rows in the corrected viewport before any of them paint.
    fn measure_viewport(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        names: &HashMap<String, String>,
        previews: Option<&previews::View<'_>>,
        placed: Option<(usize, f32)>,
    ) -> (Range<usize>, f32) {
        let count = self.order.len();
        let corrected = |timeline: &Self, index: usize, inset: f32| {
            let max = (timeline.total() - viewport.height()).max(0.0);
            (timeline.row_top(index) + inset).clamp(0.0, max) - viewport.top()
        };
        let mut shift = placed.map_or(0.0, |(index, inset)| corrected(self, index, inset));
        let mut visible = self.visible_rows(viewport.translate(vec2(0.0, shift)), count);
        #[cfg(test)]
        if self.eager {
            self.rows.clear();
            visible = 0..count;
        }
        let anchor = self.index_at(viewport.top());
        let keep_anchor = anchor < count
            && viewport.top() >= 0.0
            && (!self.at_end || self.history.preserve)
            && self.jump.is_none();
        let inset = viewport.top() - self.offsets[anchor];
        let mut measured = visible.start..visible.start;
        let frame = ui.ctx().cumulative_frame_nr();
        loop {
            let mut changed = false;
            let viewport_y = Rangef::new(viewport.top() + shift, viewport.bottom() + shift);
            for index in (visible.start..measured.start).chain(measured.end..visible.end) {
                let visible = self.visible_frame(index, viewport_y, frame);
                changed |= self.measure(ui, index, names, previews, visible);
            }
            if !changed {
                break;
            }
            self.reindex();
            ui.request_repaint();
            if let Some((index, inset)) = placed {
                shift = corrected(self, index, inset);
            } else if keep_anchor {
                let height = self.offsets[anchor + 1] - self.offsets[anchor];
                let max = (self.total() - viewport.height()).max(0.0);
                let y = (self.offsets[anchor] + inset.min(height)).clamp(0.0, max);
                shift = y - viewport.top();
            }
            let adjusted_rows = self.visible_rows(viewport.translate(vec2(0.0, shift)), count);
            if adjusted_rows.start >= visible.start && adjusted_rows.end <= visible.end {
                break;
            }
            measured = visible.clone();
            visible = visible.start.min(adjusted_rows.start)..visible.end.max(adjusted_rows.end);
        }
        (visible, shift)
    }

    fn row_top(&self, index: usize) -> f32 {
        self.offsets[index]
            + self
                .order
                .get(index)
                .map_or(0.0, |&source| self.chronology[source].divider_height())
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
        can: Permissions<'_>,
        composer_inset: i8,
        mut previews: Option<previews::View<'_>>,
    ) -> Option<Action> {
        let pane_width = ui.available_width();
        let width = pane_width.floor().max(160.0);
        let fence_width = Row::fence_width(pane_width, composer_inset);
        let scale = ui.ctx().pixels_per_point();
        let palette = crate::theme::generation();
        if self.width != width
            || self.fence_width != fence_width
            || self.scale != scale
            || self.palette != palette
        {
            self.width = width;
            self.fence_width = fence_width;
            self.scale = scale;
            self.palette = palette;
            self.invalidate_layout();
        }
        let viewport_height = ui.available_height();
        let previous_top = self
            .next_offset
            .or_else(|| self.state.map(|state| state.unclamped_offset().y));
        let user_end = self.jump.is_none()
            && !self.start_at_end
            && self.next_offset.is_none()
            && !self.pin_end
            && self.viewport_height == viewport_height;
        let pane = ui.available_rect_before_wrap();
        let focus = ui.interact(
            pane,
            ui.make_persistent_id("timeline-keyboard"),
            egui::Sense::focusable_noninteractive(),
        );
        focus.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ScrollView, true, "Conversation history")
        });
        let pointer_here = ui.rect_contains_pointer(pane);
        let keyboard = if focus.has_focus()
            || pointer_here && ui.memory(|memory| memory.focused().is_none())
        {
            ui.input(|input| {
                use egui::Key;
                if input.key_pressed(Key::PageDown) {
                    -viewport_height * 0.9
                } else if input.key_pressed(Key::PageUp) {
                    viewport_height * 0.9
                } else if input.key_pressed(Key::ArrowDown) {
                    -36.0
                } else if input.key_pressed(Key::ArrowUp) {
                    36.0
                } else {
                    0.0
                }
            })
        } else {
            0.0
        };
        let wheel = if pointer_here {
            ui.input(|input| input.smooth_scroll_delta().y)
        } else {
            0.0
        };
        let scroll_down = wheel < 0.0 || keyboard < 0.0;
        let scroll_up = wheel > 0.0 || keyboard > 0.0;
        // The composer can claim space after the first frame. Pin before
        // painting so the last row and its hit targets move together.
        if self.viewport_height != viewport_height {
            self.viewport_height = viewport_height;
            self.pin_end |= self.at_end && self.jump.is_none() && !self.history.preserve;
        }
        if (self.at_end && self.jump.is_none() && !self.history.preserve) || self.start_at_end {
            self.measure_end(ui, viewport_height, names, previews.as_ref());
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("timeline")
            .auto_shrink([false, false])
            .stick_to_bottom(self.at_end && self.jump.is_none() && !self.history.preserve)
            .animated(true);
        let placed = self.pending_anchor.take().and_then(|(id, inset)| {
            let items = &self.page.as_ref()?.items;
            let index = self
                .order
                .iter()
                .position(|&source| items[source].id == id)?;
            Some((index, inset))
        });
        let position = if self.state.is_none() || (self.start_at_end && self.page.is_some()) {
            let offset = if self.start_at_end {
                self.total() - viewport_height
            } else {
                0.0
            };
            self.start_at_end = self.page.is_none();
            self.pin_end = false;
            Some(offset)
        } else if std::mem::take(&mut self.pin_end) {
            self.next_offset = None;
            Some(self.total() - viewport_height)
        } else {
            let offset = self.next_offset.take();
            placed
                .map(|(index, inset)| self.row_top(index) + inset)
                .or(offset)
        };
        if let Some(offset) = position {
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        // egui tests the new offset against the previous frame's bounds.
        // Placing a longer page at its end must not launch a spring back
        // to the old end. Leave ordinary scroll frames and momentum alone.
        let placing = position.is_some() && ui.spacing().scroll.kinetic.rubber_band;
        if placing {
            ui.spacing_mut().scroll.kinetic.rubber_band = false;
        }
        let mut correction = None;
        let mut painted_bottom = 0.0;
        let output = scroll.show_viewport(ui, |ui, viewport| {
            let (visible, shift) =
                self.measure_viewport(ui, viewport, names, previews.as_ref(), placed);
            let origin = ui.min_rect().min - vec2(0.0, shift);
            painted_bottom = viewport.bottom() + shift;
            #[cfg(test)]
            {
                self.painted_top = viewport.top() + shift;
            }
            if shift != 0.0 {
                correction = Some((viewport.top(), viewport.top() + shift));
            }
            ui.set_min_size(vec2(width, self.total()));
            let mut action = None;
            if let Some(page) = &self.page {
                for index in visible {
                    let source_index = self.order[index];
                    let item = &page.items[source_index];
                    if let Some(day) = &self.chronology[source_index].divider {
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
                    if self.chronology[source_index].new {
                        let top = self.offsets[index] + self.chronology[source_index].day_height();
                        let bounds =
                            Rect::from_min_size(origin + vec2(0.0, top), vec2(width, NEW_HEIGHT));
                        if bounds.intersects(ui.clip_rect()) {
                            new_divider(ui, bounds);
                        }
                    }
                    let top_left = origin + vec2(0.0, self.row_top(index));
                    let row = &self.rows[&item.position];
                    let rect = Rect::from_min_size(top_left, vec2(width, row.height));
                    if rect.intersects(ui.clip_rect()) {
                        let targeted = self.target.as_ref() == Some(&item.id)
                            || (item.addressed && item.position > page.cursor);
                        let highlighted =
                            targeted && highlight_visible(ui, &mut self.highlight_until, &item.id);
                        action = row
                            .show(ui, rect, item, can, highlighted, previews.as_mut())
                            .or(action);
                    }
                }
                for (edge, edge_top) in [
                    (Edge::Earlier, 0.0),
                    (
                        Edge::Newer,
                        (self.total() - PAGE_LINK_HEIGHT - 45.0).max(0.0),
                    ),
                ] {
                    if let Some(notice) = self.history.notice(edge)
                        && edge_notice(ui, origin + vec2(0.0, edge_top), width, notice, edge)
                        && let Some(position) = self.boundary(edge)
                    {
                        action = Some(match edge {
                            Edge::Earlier => Action::Earlier(position),
                            Edge::Newer => Action::Newer(position, self.history.follow),
                        });
                    }
                }
            }
            if keyboard != 0.0 {
                ui.scroll_with_delta(vec2(0.0, keyboard));
            }
            // Set the timeline's scroll delta after the nested fence areas
            // have finished, so they cannot consume its jump.
            if let Some(jump) = self.jump.as_ref() {
                let max = (self.total() - viewport.height()).max(0.0);
                let target = match jump {
                    Jump::End => Some(max),
                    Jump::Message(id) => self.page.as_ref().and_then(|page| {
                        self.order
                            .iter()
                            .position(|&source| page.items[source].id == *id)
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
                        input.events.iter().any(|event| {
                            matches!(event,
                            egui::Event::MouseWheel { delta, .. } if delta.y != 0.0)
                        })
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
        if placing {
            ui.spacing_mut().scroll.kinetic.rubber_band = true;
        }
        let max = (self.total() - output.inner_rect.height()).max(0.0);
        let offset = output.state.unclamped_offset().y;
        // egui handles wheel and scrollbar movement after painting. Carry
        // that movement forward from the corrected position.
        self.next_offset = correction.map(|(before, after)| {
            let movement = offset - before.clamp(0.0, max);
            (after + movement).clamp(0.0, max)
        });
        self.state = Some(output.state);
        let top = self.next_offset.unwrap_or(offset);
        self.at_end = top >= max - 2.0;
        self.painted_end =
            self.at_end && painted_bottom >= self.total() - 2.0 && self.jump.is_none();
        let rows = self.offsets.len() - 1;
        self.below = rows > 0 && self.offsets[rows - 1] >= top + output.inner_rect.height();
        let went_down =
            user_end && (scroll_down || previous_top.is_some_and(|previous| top > previous + 1.0));
        if self.history.browsing && went_down && self.at_end {
            self.history.follow = true;
        } else if user_end
            && (scroll_up || previous_top.is_some_and(|previous| top < previous - 1.0))
        {
            self.history.follow = false;
        }
        let can_follow =
            self.history.browsing && self.history.follow && self.at_end && self.painted_end;
        if top >= OVERSCAN {
            self.history.leave_edge(Edge::Earlier);
        }
        if max - top >= OVERSCAN {
            self.history.leave_edge(Edge::Newer);
        }
        let newer = self.history.requestable(Edge::Newer)
            && (can_follow || (self.newer && max - top < OVERSCAN));
        let older = self.history.requestable(Edge::Earlier)
            && top < OVERSCAN
            && self.page.as_ref().is_some_and(|page| page.older);
        output.inner.or_else(|| {
            if newer && (!older || went_down) {
                self.boundary(Edge::Newer)
                    .map(|position| Action::Newer(position, can_follow))
            } else if older {
                self.boundary(Edge::Earlier).map(Action::Earlier)
            } else {
                None
            }
        })
    }
}

fn edge_notice(
    ui: &mut Ui,
    origin: egui::Pos2,
    width: f32,
    notice: history::Notice,
    edge: Edge,
) -> bool {
    let row = Rect::from_min_size(origin, vec2(width, PAGE_LINK_HEIGHT));
    if !ui.is_rect_visible(row) {
        return false;
    }
    let label = match (notice, edge) {
        (history::Notice::Loading, Edge::Earlier) => "Loading earlier messages…",
        (history::Notice::Loading, Edge::Newer) => "Loading newer messages…",
        (history::Notice::Gap, _) => "Ignored messages hide more history",
        (history::Notice::Full, _) => "Scroll further to load more history",
        (history::Notice::Failed, Edge::Earlier) => "Retry earlier messages",
        (history::Notice::Failed, Edge::Newer) => "Retry newer messages",
    };
    let mut overlay = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .id_salt(edge)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    let frame = egui::Frame::new()
        .fill(theme::BACKGROUND)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(8, 3));
    frame
        .show(&mut overlay, |ui| {
            if notice == history::Notice::Failed {
                ui.link(label).clicked()
            } else {
                ui.label(crate::theme::caption(label));
                false
            }
        })
        .inner
}

/// Start the timer on the first focused frame that actually draws the row.
fn highlight_visible(ui: &Ui, deadlines: &mut HashMap<String, f64>, id: &str) -> bool {
    let (now, focused) = ui.input(|input| (input.time, input.focused));
    let remaining = if let Some(&until) = deadlines.get(id) {
        if now >= until {
            return false;
        }
        Duration::from_secs_f64(until - now)
    } else if focused {
        deadlines.insert(id.to_owned(), now + HIGHLIGHT.as_secs_f64());
        HIGHLIGHT
    } else {
        return true;
    };
    ui.ctx().request_repaint_after(remaining);
    true
}

/// The id of the button that returns a timeline to its newest message.
pub(crate) const LATEST: &str = "timeline-latest";

/// A round button over the bottom of `pane` that returns the timeline to
/// its newest message. It is drawn over the messages: a row of its own
/// would change the height of the pane, and with it the place of every
/// message, as it comes and goes.
pub(crate) fn latest_button(ui: &Ui, pane: Rect, thread: bool) -> egui::Response {
    const RADIUS: f32 = 18.0;
    let center = egui::pos2(pane.center().x, pane.bottom() - RADIUS - 12.0);
    let rect = Rect::from_center_size(center, vec2(RADIUS * 2.0, RADIUS * 2.0));
    let response = ui
        .interact(
            rect,
            egui::Id::unique(if thread { "thread-latest" } else { LATEST }),
            egui::Sense::click(),
        )
        .on_hover_text("Jump to latest");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Jump to latest"));
    let fill = if response.hovered() || response.has_focus() {
        theme::HOVER
    } else {
        theme::TOOLBAR
    };
    let painter = ui.painter();
    painter.circle(center, RADIUS, fill, Stroke::new(1.0, theme::BORDER));
    crate::icons::Icon::ArrowDown.paint(painter, center, 18.0, theme::TEXT);
    response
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

/// A fine rule above the first unread message, with the label in the centre.
fn new_divider(ui: &Ui, rect: Rect) {
    const LABEL: &str = "New";
    let painter = ui.painter();
    let text = painter.layout_no_wrap(LABEL.to_owned(), FontId::proportional(12.5), theme::NEW);
    let text_rect = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
    let line = rect.shrink2(vec2(crate::message::INSET, 0.0));
    let gap = text_rect.expand2(vec2(12.0, 0.0));
    for (start, end) in [(line.left(), gap.left()), (gap.right(), line.right())] {
        if start < end {
            painter.hline(
                start..=end,
                rect.center().y,
                Stroke::new(1.0, theme::NEW.gamma_multiply(0.55)),
            );
        }
    }
    painter.galley(text_rect.min, text, theme::NEW);
    ui.interact(
        rect,
        ui.scope_id().with("new-messages"),
        egui::Sense::hover(),
    )
    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "New messages"));
}

#[cfg(test)]
mod tests;
