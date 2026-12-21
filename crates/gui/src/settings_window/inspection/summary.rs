//! Counts received datagrams and outbound attempts once, at observation time.
use std::collections::BTreeMap;

use super::{Capture, Event, Index, Inspector, View};
use crate::theme::{caption, literal, short};
use egui::Ui;

const SLOW_MS: u64 = 1_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Sort {
    #[default]
    Recent,
    Traffic,
    Pending,
    Failed,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Recent => "Last activity",
            Self::Traffic => "Bytes transferred",
            Self::Pending => "Pending sends",
            Self::Failed => "Failed sends",
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Peer {
    pub incoming: usize,
    pub outgoing: usize,
    pub received_bytes: usize,
    pub sent_bytes: usize,
    pub pending: usize,
    pub failed: usize,
    pub last: Option<u64>,
    pub bars: [usize; 30],
}

#[derive(Default)]
pub(super) struct Pressure {
    pub peers: BTreeMap<String, Peer>,
    pub pending: usize,
    pub oldest: Option<u64>,
    pub failed: usize,
    pub unmatched: usize,
    pub slow: usize,
    pub clock_steps: usize,
    pub median: Option<u64>,
    pub p95: Option<u64>,
    pub samples: usize,
    pub incomplete: bool,
    pub received: usize,
    pub committed: usize,
    pub by_category: [(usize, usize); 4],
    pub(super) seconds: u64,
    complete: bool,
    ordered: Vec<String>,
    max_bin: usize,
}

impl Pressure {
    pub fn measure(inspector: &Inspector) -> Self {
        let Inspector { data, index, .. } = inspector;
        let at = inspector.at();
        let from = inspector.scope_start(at);
        let earliest = data.get(data.first()).map(|entry| entry.at_ms);
        let mut report = Self {
            incomplete: data.first() > 1,
            seconds: at.saturating_sub(from).div_ceil(1000),
            ..Self::default()
        };
        let complete = earliest.is_none_or(|first| first <= from) && index.reversals.is_empty();
        if !inspector.problems && inspector.view == View::Exchange && inspector.peer.is_empty() {
            report.peers.extend(
                index
                    .peers
                    .keys()
                    .cloned()
                    .map(|peer| (peer, Peer::default())),
            );
        }
        let mut first_pending = None;
        let mut durations = Vec::new();
        for entry in data.events() {
            if !data.included(entry, at, inspector.through) {
                continue;
            }
            let age = at.saturating_sub(entry.at_ms);
            let bin = usize::try_from(age / at.saturating_sub(from).div_ceil(30).max(1))
                .unwrap_or(usize::MAX);
            let in_scope = |peer: &str, incoming| {
                (inspector.view != View::Exchange
                    || inspector.peer.is_empty()
                    || inspector.peer == peer)
                    && (inspector.lane.is_none()
                        || inspector.lane == Some(incoming) && inspector.peer == peer)
            };
            let packet = match &entry.event {
                Event::Received(packet) | Event::Sending(packet) => packet,
                Event::Finished { sending, success } => {
                    if entry.at_ms < from {
                        continue;
                    }
                    let Some(sent) = data.get(*sending) else {
                        if inspector.peer.is_empty() && inspector.lane != Some(true) {
                            report.unmatched += 1;
                        }
                        continue;
                    };
                    let Event::Sending(packet) = &sent.event else {
                        continue;
                    };
                    if !in_scope(&packet.peer, false)
                        || !inspector.legend.matches(inspector.view, &sent.event)
                    {
                        continue;
                    }
                    let peer = report.peers.entry(packet.peer.clone()).or_default();
                    peer.last = peer.last.max(Some(entry.at_ms));
                    if !success {
                        peer.failed += 1;
                        report.failed += 1;
                    } else if let Some(duration) = duration(data, index, *sending, entry.sequence) {
                        if !inspector.problems {
                            durations.push(duration);
                        }
                    } else {
                        report.clock_steps += 1;
                    }
                    continue;
                }
                Event::Recorded { .. } => continue,
            };
            let incoming = matches!(entry.event, Event::Received(_));
            if !in_scope(&packet.peer, incoming)
                || !inspector.legend.matches(inspector.view, &entry.event)
            {
                continue;
            }
            let awaiting = !incoming && !index.finished.contains_key(&entry.sequence);
            let problem = awaiting && age >= inspector.slow_after_ms
                || !incoming
                    && index
                        .finished
                        .get(&entry.sequence)
                        .is_some_and(|&(_, success)| !success);
            if inspector.problems && !problem {
                continue;
            }
            let peer = report.peers.entry(packet.peer.clone()).or_default();
            peer.last = peer.last.max(Some(entry.at_ms));
            if awaiting {
                peer.pending += 1;
                report.pending += 1;
                report.slow += usize::from(age >= inspector.slow_after_ms);
                first_pending = first_pending.or(Some(entry.sequence));
            }
            if entry.at_ms >= from {
                let category = inspector.view.category(&entry.event);
                if incoming {
                    report.by_category[category].0 += packet.bytes;
                    report.received += 1;
                    report.committed += usize::from(index.records.contains_key(&entry.sequence));
                } else {
                    report.by_category[category].1 += packet.bytes;
                }
            }
            if let Some(bar) = peer.bars.get_mut(bin) {
                *bar += 1;
                if incoming {
                    peer.incoming += 1;
                    peer.received_bytes += packet.bytes;
                } else {
                    peer.outgoing += 1;
                    peer.sent_bytes += packet.bytes;
                }
            }
        }
        report.oldest = first_pending;
        durations.sort_unstable();
        report.samples = durations.len();
        report.median = percentile(&durations, 50);
        report.p95 = percentile(&durations, 95);
        report.complete = complete;
        report.max_bin = report
            .peers
            .values()
            .flat_map(|peer| peer.bars)
            .max()
            .unwrap_or(1)
            .max(1);
        report.sort(inspector.peer_sort);
        report
    }
}

impl Pressure {
    fn sort(&mut self, sort: Sort) {
        self.ordered = self.peers.keys().cloned().collect();
        self.ordered.sort_by_key(|name| {
            let peer = &self.peers[name];
            std::cmp::Reverse(match sort {
                Sort::Recent => peer.last.unwrap_or_default(),
                Sort::Traffic => peer.received_bytes.saturating_add(peer.sent_bytes) as u64,
                Sort::Pending => peer.pending as u64,
                Sort::Failed => peer.failed as u64,
            })
        });
    }
}

fn percentile(samples: &[u64], percent: usize) -> Option<u64> {
    let rank = (samples.len() * percent).div_ceil(100);
    samples.get(rank.checked_sub(1)?).copied()
}

pub(super) fn duration(data: &Capture, index: &Index, sent: u64, done: u64) -> Option<u64> {
    let range = (
        std::ops::Bound::Excluded(sent),
        std::ops::Bound::Included(done),
    );
    if index.reversals.range(range).next().is_some() || index.gaps.range(range).next().is_some() {
        return None;
    }
    data.get(done)?.at_ms.checked_sub(data.get(sent)?.at_ms)
}

impl Inspector {
    pub(super) fn pressure_row(&mut self, ui: &mut Ui) {
        let report = &self.pressure;
        let showed = ui
            .horizontal_wrapped(|ui| {
                let label = if report.incomplete {
                    "Pending (partial)"
                } else {
                    "Pending"
                };
                ui.label(caption(format!("{label} {}", report.pending)));
                let oldest = report.oldest.and_then(|seq| {
                    let entry = self.data.get(seq)?;
                    let age = self.at().saturating_sub(entry.at_ms);
                    ui.link(format!("Oldest {:.1} s", age as f64 / 1000.0))
                        .clicked()
                        .then_some(seq)
                });
                let durations = |value: Option<u64>| {
                    value.map_or_else(|| "Unavailable".into(), |ms| format!("{ms} ms"))
                };
                ui.label(caption(format!(
                    "Median {} · p95 {} · {} samples",
                    durations(report.median),
                    durations(report.p95),
                    report.samples
                )));
                ui.label(caption(format!("{} failed or cancelled", report.failed)));
                if report.unmatched > 0 {
                    ui.label(caption(format!(
                        "{} unpaired completions",
                        report.unmatched
                    )));
                }
                if report.clock_steps > 0 {
                    ui.label(caption(format!(
                        "{} durations crossed a clock change",
                        report.clock_steps
                    )));
                }
                oldest
            })
            .inner;
        if let Some(seq) = showed {
            self.jump(View::Queue, seq);
        }
    }

    pub(super) fn problems_picker(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let options = &self.problem_counts;
            let label = format!("Problems only ({})", options.0.saturating_add(options.1));
            let toggled = ui.toggle_value(&mut self.problems, label).changed();
            let changed = ui
                .add(
                    egui::DragValue::new(&mut self.slow_after_ms)
                        .range(1..=60_000)
                        .prefix("Pending ≥ ")
                        .suffix(" ms"),
                )
                .changed();
            ui.label(caption(format!(
                "{} slow · {} failed or cancelled",
                options.0, options.1
            )));
            if changed || toggled {
                self.reindex();
            }
        });
    }

    pub(super) fn network_efficiency(&self, ui: &mut Ui) {
        let pressure = &self.pressure;
        if pressure.seconds == 0 {
            return;
        }
        ui.collapsing("Traffic by frame category", |ui| {
            for (category, (arrived, sent)) in self.view.legend().iter().zip(pressure.by_category) {
                let seconds = pressure.seconds as f64;
                ui.label(caption(format!(
                    "{category} · {:.1} B/s received · {:.1} B/s submitted",
                    arrived as f64 / seconds,
                    sent as f64 / seconds
                )));
            }
            if pressure.received == 0 || !pressure.complete {
                ui.label(caption(
                    "Received-to-commit fraction unavailable for this interval",
                ));
            } else {
                ui.label(caption(format!(
                    "{} of {} received datagrams linked to a local journal commit",
                    pressure.committed, pressure.received
                )));
            }
        });
    }

    pub(super) fn peer_overview(&mut self, ui: &mut Ui, daemon: &super::DaemonPane) -> usize {
        let before = self.peer_sort;
        egui::ComboBox::from_id_salt("peer-sort")
            .selected_text(self.peer_sort.label())
            .show_ui(ui, |ui| {
                for choice in [Sort::Recent, Sort::Traffic, Sort::Pending, Sort::Failed] {
                    ui.selectable_value(&mut self.peer_sort, choice, choice.label());
                }
            });
        if self.peer_sort != before {
            self.pressure.sort(self.peer_sort);
        }
        let total = self.pressure.ordered.len();
        let max = self.pressure.max_bin.max(1);
        self.queue_page = self.queue_page.min(total.saturating_sub(1) / 4);
        let mut open = None;
        for name in self
            .pressure
            .ordered
            .iter()
            .skip(self.queue_page * 4)
            .take(4)
        {
            let peer = &self.pressure.peers[name];
            ui.push_id(name, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let label = daemon
                        .peer_label(name)
                        .unwrap_or_else(|| literal(short(name), false));
                    if ui.link(label).on_hover_text(literal(name, false)).clicked() {
                        open = Some(name.clone());
                    }
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(90., 14.), egui::Sense::hover());
                    for (i, n) in peer.bars.iter().rev().enumerate() {
                        let x = rect.left() + i as f32 * 3.;
                        let height = *n as f32 * 14. / max as f32;
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(x, rect.bottom() - height),
                            egui::pos2(x + 2., rect.bottom()),
                        );
                        ui.painter().rect_filled(bar, 0., crate::theme::accent());
                    }
                    ui.label(caption(format!(
                        "↓ {} · {:.1} KiB  ↑ {} · {:.1} KiB  ·  {} pending  ·  {} failed",
                        peer.incoming,
                        peer.received_bytes as f64 / 1024.0,
                        peer.outgoing,
                        peer.sent_bytes as f64 / 1024.0,
                        peer.pending,
                        peer.failed
                    )));
                    if let Some(last) = peer.last {
                        ui.label(caption(crate::time::stamp(last)));
                    }
                });
            });
        }
        if let Some(peer) = open {
            self.reset();
            self.peer = peer;
            self.reindex();
        }
        total
    }
}

#[test]
fn statistics_use_nearest_rank_and_allow_no_samples() {
    let ordered = (1..=20).collect::<Vec<_>>();
    assert_eq!(percentile(&ordered, 50), Some(10));
    assert_eq!(percentile(&ordered, 95), Some(19));
    assert_eq!(percentile(&[], 95), None);
}

impl Inspector {
    pub(super) fn initial_age() -> u64 {
        SLOW_MS
    }
}
