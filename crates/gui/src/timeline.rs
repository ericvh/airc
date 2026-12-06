use std::collections::{HashMap, hash_map::Entry};

use airc_daemon::api::{HistoryPage, Message};
use egui::{Rect, ScrollArea, Ui, vec2};

use crate::message::{Action, Row};

const ESTIMATE: f32 = 77.0;
const OVERSCAN: f32 = 160.0;

pub(crate) struct Timeline {
    pub page: Option<HistoryPage>,
    rows: HashMap<u64, Row>,
    offsets: Vec<f32>,
    width: f32,
    scale: f32,
    next_offset: Option<f32>,
    state: Option<egui::scroll_area::State>,
    pub at_end: bool,
    jump: Option<Jump>,
    start_at_end: bool,
    #[cfg(test)]
    eager: bool,
    #[cfg(test)]
    builds: usize,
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
            offsets: vec![0.0],
            width: 0.0,
            scale: 0.0,
            next_offset: None,
            state: None,
            at_end: true,
            jump: None,
            start_at_end: true,
            #[cfg(test)]
            eager: false,
            #[cfg(test)]
            builds: 0,
        }
    }
}

impl Timeline {
    pub fn reset(&mut self, at_end: bool) {
        let state = self.state.take();
        *self = Self {
            state,
            start_at_end: at_end,
            at_end,
            ..Self::default()
        };
    }

    pub fn item(&self, id: &str) -> Option<&Message> {
        self.page.as_ref()?.items.iter().find(|m| m.id == id)
    }

    pub fn accept(&mut self, page: HistoryPage) {
        if self.page.as_ref() == Some(&page) {
            return;
        }
        let old_y = self.state.map_or(0.0, |s| s.offset.y);
        let anchor = (!self.at_end)
            .then(|| {
                let old = self.page.as_ref()?;
                let index = self.index_at(old_y);
                Some((old.items.get(index)?.position, old_y - self.offsets[index]))
            })
            .flatten();
        if let Some(previous) = &self.page {
            self.rows.retain(|position, _| {
                let old = previous
                    .items
                    .binary_search_by_key(position, |message| message.position);
                let new = page
                    .items
                    .binary_search_by_key(position, |message| message.position);
                old.ok()
                    .zip(new.ok())
                    .is_some_and(|(old, new)| previous.items[old] == page.items[new])
            });
        }
        self.page = Some(page);
        self.reindex();
        if let Some((position, intra)) = anchor {
            let index = self.page.as_ref().map_or(0, |page| {
                page.items.partition_point(|m| m.position < position)
            });
            self.next_offset = Some(self.offsets[index] + intra);
        }
    }

    pub fn names_changed(&mut self) {
        self.rows.clear();
        self.reindex();
    }

    pub fn jump_to(&mut self, id: String) {
        self.jump = Some(Jump::Message(id));
    }

    pub fn jump_latest(&mut self) {
        self.jump = Some(Jump::End);
    }

    fn reindex(&mut self) {
        self.offsets.clear();
        self.offsets.push(0.0);
        if let Some(page) = &self.page {
            let mut sum = 0.0;
            for item in &page.items {
                sum += self
                    .rows
                    .get(&item.position)
                    .map_or(ESTIMATE, |row| row.height);
                self.offsets.push(sum);
            }
        }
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
        can_reply: bool,
    ) -> Option<Action> {
        let width = ui.available_width().floor().max(160.0);
        let scale = ui.ctx().pixels_per_point();
        if self.width != width || self.scale != scale {
            self.width = width;
            self.scale = scale;
            self.names_changed();
        }
        let viewport_height = ui.available_height();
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
        } else if let Some(offset) = self.next_offset.take() {
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        let mut corrected_offset = None;
        let output = scroll.show_viewport(ui, |ui, viewport| {
            let origin = ui.min_rect().min;
            let item_count = self.page.as_ref().map_or(0, |p| p.items.len());
            let anchor = self.index_at(viewport.top()).min(item_count);
            let anchor_before = self.offsets[anchor];
            let visible = self
                .index_at((viewport.top() - OVERSCAN).max(0.0))
                .min(item_count)
                ..(self.index_at(viewport.bottom() + OVERSCAN) + 1).min(item_count);
            #[cfg(test)]
            let visible = if self.eager {
                self.rows.clear();
                0..item_count
            } else {
                visible
            };
            let mut measured = false;
            if let Some(page) = &self.page {
                for message in &page.items[visible.clone()] {
                    if let Entry::Vacant(row) = self.rows.entry(message.position) {
                        let name = names.get(&message.author).map(String::as_str);
                        row.insert(Row::layout(ui, message, name, width));
                        measured = true;
                        #[cfg(test)]
                        {
                            self.builds += 1;
                        }
                    }
                }
            }
            if measured {
                self.reindex();
                if self.jump.is_none() && !self.at_end && self.offsets[anchor] != anchor_before {
                    corrected_offset = Some(viewport.top() + self.offsets[anchor] - anchor_before);
                }
                ui.ctx().request_repaint();
            }
            if let Some(jump) = self.jump.as_ref() {
                let max = (self.total() - viewport.height()).max(0.0);
                let target = match jump {
                    Jump::End => Some(max),
                    Jump::Message(id) => self.page.as_ref().and_then(|page| {
                        page.items
                            .iter()
                            .position(|item| item.id == *id)
                            .map(|index| {
                                ((self.offsets[index] + self.offsets[index + 1]
                                    - viewport.height())
                                    * 0.5)
                                    .clamp(0.0, max)
                            })
                    }),
                };
                let remaining = target.unwrap_or(viewport.top()) - viewport.top();
                let wheel = ui.rect_contains_pointer(ui.clip_rect())
                    && ui.input(|input| input.raw_scroll_delta.y != 0.0);
                if remaining.abs() < 1.0 || wheel {
                    if self.page.is_some() {
                        self.jump = None;
                    }
                } else {
                    ui.scroll_with_delta(vec2(0.0, -remaining));
                }
            }
            ui.set_min_size(vec2(width, self.total()));
            let mut action = None;
            if let Some(page) = &self.page {
                for index in visible {
                    let item = &page.items[index];
                    let top_left = origin + vec2(0.0, self.offsets[index]);
                    let row = &self.rows[&item.position];
                    let rect = Rect::from_min_size(top_left, vec2(width, row.height));
                    if rect.intersects(ui.clip_rect()) {
                        action = row.show(ui, rect, item, can_reply).or(action);
                    }
                }
            }
            action
        });
        self.state = Some(output.state);
        self.at_end = output.state.offset.y + output.inner_rect.height() >= self.total() - 2.0;
        self.next_offset = corrected_offset;
        output.inner
    }
}

#[cfg(test)]
mod tests;
