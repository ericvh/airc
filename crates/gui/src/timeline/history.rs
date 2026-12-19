//! Read-order boundaries and the bounded window behind the painted timeline.
use airc_api::api::{HistoryPage, MessageActivity};
use std::ops::RangeInclusive;

use super::Timeline;
use crate::daemon::{PAGE_SIZE, Page};

const WINDOW: usize = 5 * PAGE_SIZE;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Edge {
    Earlier,
    Newer,
}

impl Edge {
    fn index(self) -> usize {
        match self {
            Self::Earlier => 0,
            Self::Newer => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    Loading,
    Gap,
    Failed,
    Full,
}

#[derive(Default)]
enum Request {
    #[default]
    Ready,
    Pending(u64),
    Gap,
    Failed,
    Full,
}

#[derive(Default)]
pub(crate) struct Window {
    edges: [Request; 2],
    expanded: bool,
    generation: u64,
    ranges: Vec<RangeInclusive<u64>>,
    pub(super) follow: bool,
    pub(super) preserve: bool,
    /// History reached by a jump, or by eviction of the latest edge.
    pub browsing: bool,
    /// Wait until the latest watch has supplied the page before acknowledging it.
    pub awaiting_live: bool,
}

impl Window {
    pub fn cancel(&mut self, generation: u64) {
        self.generation = generation;
        self.edges = Default::default();
        self.follow = false;
    }

    pub(super) fn requestable(&self, edge: Edge) -> bool {
        matches!(self.edges[edge.index()], Request::Ready)
    }

    pub fn request(&mut self, edge: Edge, serial: u64) -> bool {
        let request = &mut self.edges[edge.index()];
        if matches!(request, Request::Pending(_) | Request::Gap | Request::Full) {
            return false;
        }
        *request = Request::Pending(serial);
        true
    }

    pub fn receive(&mut self, edge: Edge, serial: u64, ok: bool) -> bool {
        let request = &mut self.edges[edge.index()];
        if !matches!(request, Request::Pending(pending) if *pending == serial) {
            return false;
        }
        *request = if ok { Request::Ready } else { Request::Failed };
        true
    }

    pub fn retained(&self) -> Option<(u64, Vec<RangeInclusive<u64>>)> {
        (self.expanded && !self.ranges.is_empty()).then(|| (self.generation, self.ranges.clone()))
    }

    pub(super) fn leave_edge(&mut self, edge: Edge) {
        let request = &mut self.edges[edge.index()];
        if matches!(request, Request::Full) {
            *request = Request::Ready;
        }
    }

    fn remember(&mut self, range: RangeInclusive<u64>) {
        // Replace the refreshed coverage. Preserve the parts of prior slices
        // that it did not fetch, including slices that span sparse positions.
        let mut ranges = Vec::new();
        for old in self.ranges.drain(..) {
            if old.end() < range.start() || old.start() > range.end() {
                ranges.push(old);
                continue;
            }
            if old.start() < range.start() {
                ranges.push(*old.start()..=range.start().saturating_sub(1));
            }
            if old.end() > range.end() {
                ranges.push(range.end().saturating_add(1)..=*old.end());
            }
        }
        ranges.push(range);
        ranges.sort_unstable_by_key(|range| *range.start());
        for range in ranges {
            if let Some(last) = self.ranges.last_mut()
                && range.end().saturating_sub(*last.start()) < PAGE_SIZE as u64 - 1
            {
                *last = *last.start()..=*range.end();
            } else {
                self.ranges.push(range);
            }
        }
    }

    pub(super) fn notice(&self, edge: Edge) -> Option<Notice> {
        match self.edges[edge.index()] {
            Request::Ready => None,
            Request::Pending(_) => Some(Notice::Loading),
            Request::Gap => Some(Notice::Gap),
            Request::Failed => Some(Notice::Failed),
            Request::Full => Some(Notice::Full),
        }
    }
}

impl Timeline {
    pub fn live_end_known(&self) -> bool {
        !self.history.browsing && !self.history.awaiting_live && !self.newer
    }

    fn range(&self, page: &HistoryPage) -> Option<RangeInclusive<u64>> {
        let mut positions = page
            .items
            .iter()
            .filter(|item| {
                item.position != 0 && self.thread_root.as_deref() != Some(item.id.as_str())
            })
            .map(|item| item.position);
        let first = positions.next()?;
        Some(first..=positions.next_back().unwrap_or(first))
    }

    pub fn refresh_retained(&mut self, ranges: &[RangeInclusive<u64>], pages: Vec<Page>) {
        let Some(mut current) = self.page.clone() else {
            return;
        };
        let mut activity: Vec<_> = current
            .items
            .iter()
            .filter(|item| !ranges.iter().any(|range| range.contains(&item.position)))
            .filter_map(|item| self.activity.get(&item.id).cloned())
            .collect();
        current.items.retain(|item| {
            !ranges.iter().any(|range| range.contains(&item.position))
                || self.thread_root.as_deref() == Some(item.id.as_str())
        });
        for page in pages {
            let ids: std::collections::HashSet<_> = page
                .history
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect();
            activity.extend(
                page.activity
                    .into_iter()
                    .filter(|item| ids.contains(item.message.as_str())),
            );
            current.items.extend(page.history.items);
        }
        self.keep_history(
            current,
            activity,
            Edge::Earlier,
            self.history.browsing || !self.at_end,
        );
    }

    pub fn boundary(&self, edge: Edge) -> Option<u64> {
        let mut items = self
            .page
            .as_ref()?
            .items
            .iter()
            .filter(|item| item.position != 0 && self.thread_root.as_deref() != Some(&item.id));
        match edge {
            Edge::Earlier => items.next(),
            Edge::Newer => items.next_back(),
        }
        .map(|item| item.position)
    }

    /// A refresh owns its part of the window, including omissions and removals.
    pub fn refresh_history(&mut self, page: Page, live: bool) {
        let Page {
            history,
            newer,
            activity,
        } = page;
        let latest = !self.history.browsing && live;
        if latest {
            self.history.awaiting_live = false;
        }
        let range = self.range(&history);
        if !self.history.expanded || self.page.is_none() {
            self.history.ranges.clear();
            if let Some(range) = range {
                self.history.remember(range);
            }
            self.history.preserve = !latest;
            self.newer = newer;
            self.accept_with_activity(history, activity);
            return;
        }
        let Some(current) = &self.page else {
            return;
        };
        let Some(range) = range else {
            if (latest && self.at_end) || !history.older && !newer {
                self.history.ranges.clear();
                self.history.expanded = false;
                self.newer = newer;
                self.accept_with_activity(history, activity);
            }
            return;
        };
        let before = self.boundary(Edge::Earlier);
        let after = self.boundary(Edge::Newer);
        if before.is_some_and(|start| start > *range.end())
            || after.is_some_and(|end| end < *range.start())
        {
            if latest && (self.at_end || self.history.follow) {
                self.history.ranges.clear();
                self.history.remember(range);
                self.history.expanded = false;
                self.history.preserve = false;
                self.newer = newer;
                self.accept_with_activity(history, activity);
            } else if live {
                self.history.browsing = true;
                self.newer = true;
            }
            return;
        }
        let mut merged = history;
        merged.older = if before.is_some_and(|start| start < *range.start()) {
            current.older
        } else {
            merged.older
        };
        if after.is_none_or(|end| end <= *range.end()) {
            self.newer = newer;
        }
        let keep = |item: &airc_api::api::Message| {
            item.position != 0
                && !range.contains(&item.position)
                && self.thread_root.as_deref() != Some(&item.id)
        };
        merged
            .items
            .extend(current.items.iter().filter(|item| keep(item)).cloned());
        let mut activity = activity;
        activity.extend(
            current
                .items
                .iter()
                .filter(|item| keep(item))
                .filter_map(|item| self.activity.get(&item.id).cloned()),
        );
        if self.would_evict_visible(&merged, Edge::Newer) {
            self.history.browsing = true;
            self.newer = true;
            return;
        }
        self.history.remember(range);
        self.keep_history(
            merged,
            activity,
            Edge::Newer,
            self.history.browsing || !self.at_end,
        );
    }

    /// Merge an exclusive page and retain the viewport before changing geometry.
    pub fn extend_history(
        &mut self,
        page: Page,
        edge: Edge,
        boundary: u64,
        follow: bool,
        serial: u64,
    ) -> bool {
        let Page {
            history,
            newer,
            mut activity,
        } = page;
        let Some(current) = &self.page else {
            return false;
        };
        let has_more = match edge {
            Edge::Earlier => history.older,
            Edge::Newer => newer,
        };
        let advances = history.items.iter().any(|item| {
            self.thread_root.as_deref() != Some(&item.id)
                && item.position != 0
                && match edge {
                    Edge::Earlier => item.position < boundary,
                    Edge::Newer => item.position > boundary,
                }
        });
        let root_omitted = history.items.first().is_some_and(|item| {
            item.ignored && self.thread_root.as_deref() == Some(item.id.as_str())
        });
        if !advances && (has_more || history.omitted > usize::from(root_omitted)) {
            self.history.edges[edge.index()] = Request::Gap;
            if edge == Edge::Newer {
                self.newer = true;
            }
            return false;
        }
        let range = self.range(&history);
        let mut merged = history;
        let replaced: std::collections::HashSet<_> =
            merged.items.iter().map(|item| item.id.as_str()).collect();
        let retained = current
            .items
            .iter()
            .filter(|item| !replaced.contains(item.id.as_str()));
        let old_activity: Vec<_> = retained
            .clone()
            .filter_map(|item| self.activity.get(&item.id).cloned())
            .collect();
        let old_items: Vec<_> = retained.cloned().collect();
        merged.items.extend(old_items);
        activity.extend(old_activity);
        merged.omitted = merged.omitted.saturating_add(current.omitted);
        merged.cursor = current.cursor;
        if self.would_evict_visible(&merged, edge) {
            self.history.edges[edge.index()] = Request::Full;
            return false;
        }
        if edge == Edge::Newer {
            merged.older = current.older;
            self.newer = newer;
        }
        let resume = follow
            && !advances
            && edge == Edge::Newer
            && !self.newer
            && self.history.follow
            && self.at_end
            && self.painted_end
            && self.boundary(edge) == Some(boundary);
        if advances && let Some(range) = range {
            self.history.expanded = true;
            self.history.generation = serial;
            self.history.remember(range);
        }
        self.keep_history(merged, activity, edge, true);
        resume
    }

    fn would_evict_visible(&self, page: &HistoryPage, edge: Edge) -> bool {
        if page.items.len() <= WINDOW {
            return false;
        }
        let root = self.thread_root.as_deref();
        let mut positions: Vec<_> = page
            .items
            .iter()
            .filter(|item| root != Some(item.id.as_str()))
            .map(|item| item.position)
            .collect();
        positions.sort_unstable();
        let limit = WINDOW - usize::from(root.is_some());
        let offset = self
            .next_offset
            .or_else(|| self.state.map(|state| state.unclamped_offset().y))
            .unwrap_or(0.0);
        let start = self.index_at(offset).min(self.order.len());
        let stop = (self.index_at(offset + self.viewport_height) + 1).min(self.order.len());
        let Some(old) = &self.page else {
            return false;
        };
        self.order[start..stop]
            .iter()
            .map(|&i| &old.items[i])
            .any(|item| {
                root != Some(item.id.as_str())
                    && match edge {
                        Edge::Earlier => item.position > positions[limit - 1],
                        Edge::Newer => item.position < positions[positions.len() - limit],
                    }
            })
    }

    fn keep_history(
        &mut self,
        mut page: HistoryPage,
        mut activity: Vec<MessageActivity>,
        edge: Edge,
        preserve: bool,
    ) {
        let root = self.thread_root.as_deref();
        page.items
            .sort_by_key(|item| (root != Some(item.id.as_str()), item.position));
        let excess = page.items.len().saturating_sub(WINDOW);
        if excess > 0 {
            let start = usize::from(root.is_some());
            match edge {
                Edge::Earlier => {
                    page.items.truncate(WINDOW);
                    self.newer = true;
                    self.history.browsing = true;
                    self.history.cancel_edge(Edge::Newer);
                }
                Edge::Newer => {
                    page.items.drain(start..start + excess);
                    page.older = true;
                    self.history.cancel_edge(Edge::Earlier);
                }
            }
        }
        let held: std::collections::HashSet<_> = page
            .items
            .iter()
            .map(|message| message.id.as_str())
            .collect();
        activity.retain(|item| held.contains(item.message.as_str()));
        if let Some(visible) = self.range(&page) {
            self.history.ranges.retain_mut(|range| {
                let start = (*range.start()).max(*visible.start());
                let end = (*range.end()).min(*visible.end());
                *range = start..=end;
                start <= end
            });
        }
        self.history.preserve = preserve;
        self.accept_with_activity(page, activity);
    }
}

impl Window {
    fn cancel_edge(&mut self, edge: Edge) {
        self.edges[edge.index()] = Request::Ready;
    }
}
