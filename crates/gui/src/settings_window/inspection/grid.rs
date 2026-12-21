//! The grid never allocates one widget per event in the capture.
use std::cmp::Ordering;

use super::{DaemonPane, Inspector, Position, Size, View, legend::highlight};
use crate::theme::{self, TEXT, caption, literal, short};
use egui::{
    Align, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Span {
    #[default]
    Recent,
    FiveMinutes,
    Available,
}

impl Span {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Recent => "30 seconds",
            Self::FiveMinutes => "Five minutes",
            Self::Available => "Available capture",
        }
    }

    pub fn start(self, capture: &super::Capture, to: u64) -> u64 {
        match self {
            Self::Recent => to.saturating_sub(30_000),
            Self::FiveMinutes => to.saturating_sub(300_000),
            Self::Available => capture
                .get(capture.first())
                .map_or(to, |first| first.at_ms.min(to)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Grid {
    cols: usize,
    rows: usize,
    gap: f32,
}

impl Grid {
    pub(super) fn new(width: f32, size: Size, count: usize) -> Self {
        let large = ((width / 25.) as usize).clamp(1, 14);
        let compact = size == Size::Compact || (size == Size::Auto && count > large * 6);
        if compact {
            Self {
                cols: ((width / 18.) as usize).clamp(1, 20),
                rows: 9,
                gap: 2.5,
            }
        } else {
            Self {
                cols: large,
                rows: 6,
                gap: 4.,
            }
        }
    }
    pub(super) fn capacity(self) -> usize {
        self.cols * self.rows
    }
}

impl Position {
    fn hold(&mut self, seq: u64, first: u64, count: usize) {
        self.selected = Some(seq);
        self.first = Some(first);
        self.held_size.get_or_insert(count);
    }

    /// Resolve anchors again after a resize or eviction. The exchange is
    /// ordered by send completion, not by send sequence.
    pub(super) fn start(&self, seqs: &[u64], capacity: usize, queue: bool) -> usize {
        let max = seqs.len().saturating_sub(capacity);
        let Some(first) = self.first else {
            return if queue { 0 } else { max };
        };
        let i = seqs
            .iter()
            .position(|&s| s == first)
            .unwrap_or_default()
            .min(max);
        if let Some(id) = self.selected
            && !seqs[i..].iter().take(capacity).any(|s| *s == id)
            && let Some(at) = seqs.iter().position(|&s| s == id)
        {
            return at.saturating_sub(capacity / 2).min(max);
        }
        i
    }
}

fn peer_description(daemon: &DaemonPane, peer: &str) -> String {
    let id = literal(peer, false);
    match daemon.peer_label(peer) {
        Some(name) => format!("{name} · {id}"),
        None => id,
    }
}

type Measure = (usize, &'static str, String);

struct Page {
    start: usize,
    stop: usize,
    count: usize,
    prior: Option<u64>,
    next: Option<u64>,
}

const CONTROL_SIZE: egui::Vec2 = vec2(33., 30.);

/// Give paging and playback the same hit area and focus treatment.
fn control(ui: &mut Ui, label: &str, enabled: bool) -> (egui::Response, egui::Color32) {
    let response = ui.add_enabled(enabled, |ui: &mut Ui| {
        ui.allocate_response(CONTROL_SIZE, Sense::click())
    });
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), label));
    let (fill, ink) = if !response.enabled() {
        (theme::SURFACE, theme::PLACEHOLDER)
    } else if response.is_pointer_button_down_on() || response.has_focus() {
        (theme::selected_fill(), theme::on_selected())
    } else if response.hovered() {
        (theme::BORDER, TEXT)
    } else {
        (theme::HOVER, TEXT)
    };
    ui.painter().rect_filled(response.rect, 7., fill);
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label);
    (response, ink)
}

/// A pair of equal targets. Draw the chevrons about the centre of each
/// button so their position and weight are independent of the text font.
fn pager<T>(ui: &mut Ui, previous: Option<T>, next: Option<T>) -> Option<T> {
    ui.spacing_mut().item_spacing.x = 6.;
    let mut clicked = None;
    for (label, direction, target) in [("Previous page", -1., previous), ("Next page", 1., next)] {
        let (response, ink) = control(ui, label, target.is_some());
        let center = response.rect.center();
        let dx = direction * 1.75;
        ui.painter().add(egui::Shape::line(
            vec![
                center + vec2(-dx, -3.5),
                center + vec2(dx, 0.),
                center + vec2(-dx, 3.5),
            ],
            Stroke::new(1.5, ink),
        ));
        if response.clicked() {
            clicked = target;
        }
    }
    clicked
}

impl Inspector {
    fn blocks(&self, ui: &mut Ui, seqs: &[u64], grid: Grid) -> Option<u64> {
        let Grid { cols, rows, gap } = grid;
        let stride = ((ui.available_width() + gap) / cols as f32).min(29.);
        let side = (stride - gap).max(1.);
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), (rows as f32 * stride - gap).max(1.)),
            Sense::hover(),
        );
        let mut clicked = None;
        let ring = theme::accent();
        for i in 0..grid.capacity() {
            let origin = rect.min + vec2((i % cols) as f32, (i / cols) as f32) * stride;
            let cell = Rect::from_min_size(origin, vec2(side, side));
            let radius = (side * 0.17).clamp(1., 4.);
            let Some(&seq) = seqs.get(i) else {
                ui.painter().rect_filled(cell, radius, theme::SURFACE);
                continue;
            };
            let Some(event) = self.data.get(seq) else {
                continue;
            };
            let response = ui.interact(
                cell.expand(gap / 2.),
                ui.make_persistent_id(("block", seq)),
                Sense::click(),
            );
            let category = self.view.category(&event.event);
            let (fill, dimension) = self.colour(event);
            let failed = self.index.finished.get(&seq).is_some_and(|&(_, ok)| !ok);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!(
                        "{} · {dimension} · Event {seq}",
                        self.view.legend()[category]
                    ),
                )
            });
            let selected = self.position.selected == Some(seq) || response.has_focus();
            ui.painter().rect_filled(
                cell,
                radius,
                if selected || response.hovered() {
                    highlight(fill)
                } else {
                    fill
                },
            );
            if failed {
                for slope in [-1., 1.] {
                    ui.painter().line_segment(
                        [
                            cell.center() + vec2(-3., -3. * slope),
                            cell.center() + vec2(3., 3. * slope),
                        ],
                        Stroke::new(1.5, theme::BACKGROUND),
                    );
                }
            }
            if selected {
                ui.painter().rect_stroke(
                    cell,
                    radius,
                    Stroke::new(2., theme::BACKGROUND),
                    StrokeKind::Inside,
                );
                ui.painter().rect_stroke(
                    cell.expand(1.),
                    radius,
                    Stroke::new(1.5, ring),
                    StrokeKind::Middle,
                );
            }
            if response.clicked() {
                clicked = Some(seq);
            }
            response.on_hover_ui(|ui| {
                ui.label(format!(
                    "{} · {dimension} · {} · #{}",
                    self.view.legend()[category],
                    self.stamp(event.at_ms),
                    seq
                ));
            });
        }
        clicked
    }

    fn toolbar(&mut self, ui: &mut Ui, daemon: &DaemonPane) {
        ui.horizontal_wrapped(|ui| {
            let title = match self.view {
                View::Messages => "Messages",
                View::Journal => "Journal activity",
                View::Queue => "Outbound queue",
                View::Exchange => "Packet exchange",
            };
            ui.label(
                RichText::new(title)
                    .monospace()
                    .strong()
                    .size(16.)
                    .color(TEXT),
            );
            self.colours.select(ui, self.view);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.lane.is_some() {
                    if ui.button("All lanes").clicked() {
                        self.reset();
                        self.reindex();
                    }
                    ui.label(caption(literal(short(&self.peer), false)));
                } else if self.view == View::Exchange {
                    if !self.peer.is_empty() && ui.button("All peers").clicked() {
                        self.peer.clear();
                        self.reset();
                        self.reindex();
                    }
                    let previous = self.peer.clone();
                    egui::ComboBox::from_id_salt("activity-peer")
                        .selected_text(if self.peer.is_empty() {
                            "All peers".to_owned()
                        } else {
                            literal(short(&self.peer), false)
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.peer, String::new(), "All peers");
                            for peer in self.index.peers.keys() {
                                ui.selectable_value(
                                    &mut self.peer,
                                    peer.clone(),
                                    literal(short(peer), false),
                                )
                                .on_hover_text(peer_description(daemon, peer));
                            }
                        });
                    if self.peer != previous {
                        self.reset();
                        self.reindex();
                    }
                } else if self.view == View::Queue {
                    ui.label(caption("Oldest first"));
                } else {
                    let label = match self.size {
                        Size::Auto => "Auto size",
                        Size::Large => "Large",
                        Size::Compact => "Compact",
                    };
                    egui::ComboBox::from_id_salt("grid-size")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.size, Size::Auto, "Auto size");
                            ui.selectable_value(&mut self.size, Size::Large, "Large");
                            ui.selectable_value(&mut self.size, Size::Compact, "Compact");
                        });
                }
            });
        });
        self.colours.key(ui);
    }

    fn rate(&self) -> String {
        if self.replay.is_some() {
            "Replaying".to_owned()
        } else if self.paused.is_some() {
            "Paused".to_owned()
        } else {
            format!("{} in the latest bin", self.volumes[30])
        }
    }

    fn single_page(&mut self, ui: &mut Ui, grid_width: f32) -> (Measure, Page) {
        let peer = self.index.peers.get(&self.peer);
        let (list, label) = match self.view {
            View::Messages => (self.index.messages.as_slice(), "Messages"),
            View::Journal => (self.index.journal.as_slice(), "Records"),
            View::Queue => (peer.map_or(&[][..], |p| p.pending.as_slice()), "Pending"),
            View::Exchange if self.lane == Some(true) => {
                (peer.map_or(&[][..], |p| p.incoming.as_slice()), "Received")
            }
            View::Exchange => (peer.map_or(&[][..], |p| p.outgoing.as_slice()), "Completed"),
        };
        let count = list.len();
        let grid = Grid::new(
            grid_width,
            self.size,
            self.position.held_size.unwrap_or(count),
        );
        let capacity = grid.capacity();
        let queue = self.view == View::Queue;
        let start = self.position.start(list, capacity, queue);
        let stop = (start + capacity).min(count);
        let visible = &list[start..stop];
        if self.position.first.is_none()
            || !self.position.selected.is_some_and(|s| visible.contains(&s))
        {
            self.position.selected = if queue {
                visible.first()
            } else {
                visible.last()
            }
            .copied();
        }
        let prior = list[start.saturating_sub(capacity)..start].first().copied();
        let next = list.get(stop).copied();
        if let Some(seq) = self.blocks(ui, visible, grid) {
            self.position.hold(seq, visible[0], count);
            if self.lane.is_some() {
                self.freeze();
            }
        }

        (
            (count, label, self.rate()),
            Page {
                start,
                stop,
                count,
                prior,
                next,
            },
        )
    }

    fn queue_rows(&mut self, ui: &mut Ui, grid_width: f32, daemon: &DaemonPane) -> Measure {
        let active: Vec<_> = self
            .index
            .peers
            .iter()
            .filter(|(_, p)| !p.pending.is_empty())
            .collect();
        let total = active.iter().map(|(_, p)| p.pending.len()).sum();
        let oldest = active
            .iter()
            .filter_map(|(_, p)| self.data.get(p.pending[0]))
            .map(|e| e.at_ms)
            .min();
        let measure = (
            total,
            "Pending",
            oldest.map_or_else(
                || "Queue empty".into(),
                |t| format!("{:.1} s oldest", self.at().saturating_sub(t) as f32 / 1000.),
            ),
        );
        self.queue_page = self.queue_page.min(active.len().saturating_sub(1) / 4);
        let rows = active.iter().skip(self.queue_page * 4).take(4);
        let cols = ((grid_width - 118.) / 19.) as usize;
        let grid = Grid {
            cols: cols.clamp(1, 12),
            rows: 1,
            gap: 3.,
        };
        let peer_count = active.len();
        let mut open = None;
        let mut chosen = None;
        let mut selected = None;
        for (peer, p) in rows {
            let ids = &p.pending[..p.pending.len().min(grid.cols)];
            if selected.is_none() {
                selected = Some(ids[0]);
            }
            let mut clicked = None;
            ui.horizontal(|ui| {
                ui.add_sized(
                    [58., 23.],
                    egui::Label::new(caption(literal(short(peer), false))).truncate(),
                )
                .on_hover_text(peer_description(daemon, peer));
                ui.allocate_ui(vec2((grid_width - 120.).max(1.), 23.), |ui| {
                    clicked = self.blocks(ui, ids, grid);
                });
                if p.pending.len() > ids.len() {
                    if ui
                        .link(format!("+{}", p.pending.len() - ids.len()))
                        .clicked()
                    {
                        open = Some(((*peer).clone(), false));
                    }
                } else {
                    ui.label(caption(ids.len().to_string()));
                }
            });
            if let Some(seq) = clicked {
                chosen = Some(seq);
            }
        }
        if let Some(seq) = chosen {
            self.position.selected = Some(seq);
            self.freeze();
        } else if !active
            .iter()
            .skip(self.queue_page * 4)
            .take(4)
            .any(|(_, p)| {
                p.pending
                    .iter()
                    .take(grid.cols)
                    .any(|n| Some(*n) == self.position.selected)
            })
        {
            self.position.selected = selected;
        }
        if peer_count > 4 {
            ui.horizontal(|ui| {
                let pages = peer_count.div_ceil(4);
                if let Some(page) = pager(
                    ui,
                    self.queue_page.checked_sub(1),
                    (self.queue_page + 1 < pages).then_some(self.queue_page + 1),
                ) {
                    self.queue_page = page;
                }
                ui.label(caption(format!("Peers {} / {pages}", self.queue_page + 1)));
            });
        }
        if total == 0 {
            ui.label(caption("No pending sends"));
        }

        self.expand(open);
        measure
    }

    pub(super) fn exchange_rows(&mut self, ui: &mut Ui, grid_width: f32) -> Measure {
        let grid = Grid {
            cols: ((grid_width / 22.) as usize).clamp(1, 14),
            rows: 2,
            gap: 3.,
        };
        let mut open = None;
        let mut count = 0;
        let mut latest = None;
        let mut found = false;
        for incoming in [false, true] {
            let list = self.index.peers.get(&self.peer).map_or(&[][..], |p| {
                if incoming {
                    p.incoming.as_slice()
                } else {
                    p.outgoing.as_slice()
                }
            });
            let visible = &list[list.len().saturating_sub(grid.capacity())..];
            count += list.len();
            let label = if incoming {
                "Peer → here"
            } else {
                "Here → peer"
            };
            ui.horizontal(|ui| {
                ui.label(caption(label));
                let summary = format!(
                    "{} {}",
                    list.len(),
                    if incoming { "received" } else { "completed" }
                );
                if list.len() > visible.len() {
                    if ui.link(format!("{summary} ›")).clicked() {
                        open = Some((self.peer.clone(), incoming));
                    }
                } else {
                    ui.label(caption(summary));
                }
            });
            let clicked = self.blocks(ui, visible, grid);
            found |= self.position.selected.is_some_and(|s| visible.contains(&s));
            latest = latest.max(visible.last().copied());
            if let Some(seq) = clicked {
                self.position.selected = Some(seq);
                self.freeze();
                found = true;
            }
        }
        if !found {
            self.position.selected = latest;
        }

        self.expand(open);
        (count, "Packets", self.rate())
    }

    fn expand(&mut self, open: Option<(String, bool)>) {
        if let Some((peer, lane)) = open {
            self.reset();
            self.peer = peer;
            self.lane = Some(lane);
            self.reindex();
        }
    }

    pub(super) fn board(&mut self, ui: &mut Ui, daemon: &DaemonPane) -> Option<u64> {
        Frame::new()
            .corner_radius(10)
            .fill(theme::BACKGROUND)
            .stroke(Stroke::new(1., theme::BORDER))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.toolbar(ui, daemon);
                let width = ui.available_width();
                let overview = self.view == View::Exchange && self.peer.is_empty();
                let wide = width >= 400. && !overview;
                let grid_width = if wide { width - 130. } else { width };
                let expanded =
                    self.lane.is_some() || matches!(self.view, View::Messages | View::Journal);
                let mut page = None;
                let mut measure = (0, "", String::new());

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(grid_width, 172.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if expanded {
                                let (summary, current) = self.single_page(ui, grid_width);
                                measure = summary;
                                page = Some(current);
                            } else if self.view == View::Queue {
                                measure = self.queue_rows(ui, grid_width, daemon);
                            } else if self.peer.is_empty() {
                                let peers = self.peer_overview(ui, daemon);
                                measure = (peers, "Peers", self.span.label().into());
                                if peers > 4 {
                                    let pages = peers.div_ceil(4);
                                    ui.horizontal(|ui| {
                                        if let Some(page) = pager(
                                            ui,
                                            self.queue_page.checked_sub(1),
                                            (self.queue_page + 1 < pages)
                                                .then_some(self.queue_page + 1),
                                        ) {
                                            self.queue_page = page;
                                        }
                                        ui.label(caption(format!(
                                            "Peers {} / {pages}",
                                            self.queue_page + 1
                                        )));
                                    });
                                }
                            } else {
                                measure = self.exchange_rows(ui, grid_width);
                            }
                        },
                    );
                    if wide {
                        ui.vertical_centered(|ui| {
                            ui.add_space(27.);
                            ui.label(caption(measure.1));
                            ui.label(
                                RichText::new(measure.0.to_string())
                                    .monospace()
                                    .strong()
                                    .size(if measure.0 > 999 { 32. } else { 46. })
                                    .color(TEXT),
                            );
                            ui.label(caption(&measure.2));
                        });
                    }
                });
                if !wide && !overview {
                    ui.label(caption(format!(
                        "{} {} · {}",
                        measure.0, measure.1, measure.2
                    )));
                }
                self.legend_row(ui);
                ui.separator();
                if let Some(Page {
                    start,
                    stop,
                    count,
                    prior,
                    next,
                }) = page
                {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(seq) = pager(ui, prior, next) {
                            self.position.hold(seq, seq, count);
                            if self.lane.is_some() {
                                self.freeze();
                            }
                        }
                        ui.label(caption(format!(
                            "{}–{stop} of {count}",
                            (start + 1).min(count)
                        )));
                        let label = if self.view == View::Queue {
                            "Oldest".into()
                        } else if stop < count {
                            format!("{} newer ↓", count - stop)
                        } else {
                            "Latest".into()
                        };
                        if self.position.first.is_some() {
                            if ui.link(label).clicked() {
                                self.position = Position::default();
                            }
                        } else {
                            ui.label(caption(label));
                        }
                    });
                } else {
                    ui.label(caption(if self.view == View::Queue {
                        "Pending includes connection and transport writes."
                    } else {
                        "A completed send does not confirm receipt."
                    }));
                }
                self.position.selected
            })
            .inner
    }

    fn playback_button(&mut self, ui: &mut Ui) {
        let playing = self.paused.is_none() || self.replay.is_some();
        let (response, ink) = control(ui, if playing { "Pause" } else { "Play" }, true);
        let center = response.rect.center();
        if playing {
            for dx in [-3., 3.] {
                let bar = Rect::from_center_size(center + vec2(dx, 0.), vec2(3., 12.));
                ui.painter().rect_filled(bar, 1., ink);
            }
        } else {
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    center + vec2(-4., -6.),
                    center + vec2(6., 0.),
                    center + vec2(-4., 6.),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        if response.clicked() {
            if playing {
                self.freeze();
            } else if self.at() >= self.data.now {
                self.through = None;
                self.paused = None;
                self.reindex();
            } else {
                self.replay = Some(std::time::Instant::now());
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        let end = self.data.now;
        let start = self.span.start(&self.data, end);
        let unit = end.saturating_sub(start).div_ceil(30).max(1);
        ui.horizontal(|ui| {
            ui.set_height(CONTROL_SIZE.y);
            ui.label(caption(self.stamp(self.at())));
            let width = ui.available_width() - CONTROL_SIZE.x - ui.spacing().item_spacing.x;
            let (rect, response) =
                ui.allocate_exact_size(vec2(width.max(70.), 26.), Sense::click_and_drag());
            let stride = rect.width() / 31.;
            let max = *self.volumes.iter().max().unwrap_or(&0);
            let offset = (self.data.now.saturating_sub(self.at()) / unit).min(30) as usize;
            let palette = theme::palette();
            let bar_fill = palette.surface();
            for (i, &n) in self.volumes.iter().enumerate() {
                let height = 2. + 22. * (n as f32 / max.max(1) as f32).sqrt();
                let x = rect.left() + stride * i as f32;
                let bar = Rect::from_min_max(
                    pos2(x, rect.bottom() - height),
                    pos2(x + (stride - 2.).max(1.), rect.bottom()),
                );
                ui.painter().rect_filled(
                    bar,
                    1.,
                    match (i + offset).cmp(&30) {
                        Ordering::Less => bar_fill,
                        Ordering::Equal => palette.accent,
                        Ordering::Greater => theme::BORDER,
                    },
                );
            }
            ui.painter().vline(
                rect.left() + stride * (30 - offset) as f32 + stride / 2.,
                rect.y_range(),
                Stroke::new(2., TEXT),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    response.enabled(),
                    "Return to live activity",
                )
            });
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.expand(2.),
                    3.,
                    Stroke::new(1., TEXT),
                    StrokeKind::Outside,
                );
            }
            if response.clicked() || response.dragged() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let bins = 30 - (((pos.x - rect.left()) / stride) as u64).min(30);
                    let at = self.data.now.saturating_sub(bins * unit);
                    let range = ui.input(|input| input.modifiers.shift);
                    if range {
                        let anchor = *self.drag_start.get_or_insert(at);
                        self.selected_start = Some(at.min(anchor));
                        self.seek(Some(at.max(anchor)));
                    } else {
                        self.selected_start = None;
                        self.seek((bins > 0).then_some(at));
                    }
                } else if response.clicked() {
                    // Keyboard and accessibility activation have no pointer position.
                    self.seek(None);
                }
            }
            if !response.dragged() && !response.is_pointer_button_down_on() {
                self.drag_start = None;
            }
            if let Some(selected) = self.selected_start {
                let start_bin = self.data.now.saturating_sub(selected) / unit;
                let x = rect.left() + stride * (30_u64.saturating_sub(start_bin)) as f32;
                ui.painter()
                    .vline(x, rect.y_range(), Stroke::new(1.5, theme::accent()));
            }
            for &sequence in self.data.offline_gaps.keys() {
                if let Some(event) = self.data.get(sequence) {
                    let bin = end.saturating_sub(event.at_ms) / unit;
                    if bin <= 30 {
                        let x = rect.left() + stride * (30 - bin) as f32;
                        ui.painter()
                            .vline(x, rect.y_range(), Stroke::new(1., theme::WARNING));
                    }
                }
            }
            if self.data.quiet_before(start)
                && self.data.first() > 1
                && let Some(first) = self.data.get(self.data.first())
            {
                let mark = self.data.now.saturating_sub(first.at_ms) / unit;
                let x = rect.left() + stride * (30_u64.saturating_sub(mark)) as f32;
                ui.painter()
                    .vline(x, rect.y_range(), Stroke::new(1., theme::WARNING));
            }
            let at_end = response
                .hover_pos()
                .is_some_and(|pos| pos.x >= rect.right() - stride);
            response.on_hover_text(if at_end {
                "Return to live activity"
            } else if self.view == View::Queue {
                "Outbound submissions during the selected interval"
            } else {
                "Events during the interval · Shift-drag to select a range"
            });
            self.playback_button(ui);
        });
        ui.horizontal_wrapped(|ui| {
            let previous = self.span;
            egui::ComboBox::from_id_salt("activity-span")
                .selected_text(self.span.label())
                .show_ui(ui, |ui| {
                    for span in [Span::Recent, Span::FiveMinutes, Span::Available] {
                        ui.selectable_value(&mut self.span, span, span.label());
                    }
                });
            if self.span != previous {
                self.selected_start = None;
                self.reindex();
            }
            if ui.button("Previous event").clicked() {
                self.step(false);
            }
            if ui.button("Next event").clicked() {
                self.step(true);
            }
        });
    }
}

#[test]
fn pager_keeps_both_targets_in_place_at_either_end() {
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    let ctx = Context::default();
    let frame = |page: usize, events| {
        let mut clicked = None;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    clicked = pager(ui, page.checked_sub(1), (page < 1).then_some(page + 1));
                });
            },
        );
        output.textures_delta.clear();
        let buttons: Vec<_> = output
            .shapes
            .into_iter()
            .filter_map(|item| match item.shape {
                Shape::Rect(r) if r.rect.size() == vec2(33., 30.) => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[1].left() - buttons[0].right(), 6.);
        (buttons, clicked)
    };
    let (buttons, _) = frame(0, vec![]);
    for (page, button, expected) in [(0, 0, None), (0, 1, Some(1)), (1, 1, None), (1, 0, Some(0))] {
        let pos = buttons[button].center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(page, vec![Event::PointerMoved(pos)]).0, buttons);
        frame(page, vec![press(true)]);
        assert_eq!(frame(page, vec![press(false)]).1, expected);
    }
}

#[test]
fn playback_stays_on_the_right_and_the_last_bar_resumes_live_activity() {
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    let ctx = Context::default();
    let mut inspector = Inspector::sample("messages");
    let frame = |inspector: &mut Inspector, events| {
        let mut right = 0.;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.set_width(540.);
                right = ui.max_rect().right();
                inspector.timeline(ui);
            },
        );
        output.textures_delta.clear();
        let mut rects = output.shapes.iter().filter_map(|item| match &item.shape {
            Shape::Rect(r) => Some(r.rect),
            _ => None,
        });
        let button = rects.clone().find(|r| r.size() == CONTROL_SIZE).unwrap();
        assert!((button.right() - right).abs() < 1.);
        let last_bar = rects
            .rfind(|r| {
                r.height() <= 24. && r.width() > 5. && button.y_range().contains(r.center().y)
            })
            .unwrap();
        assert!(last_bar.right() < button.left());
        (button.center(), last_bar.center())
    };
    let (button, last_bar) = frame(&mut inspector, vec![]);
    let click = |inspector: &mut Inspector, pos| {
        frame(inspector, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            assert_eq!(frame(inspector, vec![event]).0, button);
        }
    };
    click(&mut inspector, button);
    assert_eq!(inspector.paused, Some(inspector.data.now));
    click(&mut inspector, button);
    assert!(inspector.paused.is_none());
    click(&mut inspector, last_bar - vec2(120., 0.));
    assert!(inspector.at() < inspector.data.now);
    click(&mut inspector, button);
    assert!(inspector.replay.is_some());
    click(&mut inspector, button);
    assert!(inspector.replay.is_none() && inspector.paused.is_some());
    click(&mut inspector, last_bar);
    assert!(inspector.paused.is_none() && inspector.through.is_none());
}
