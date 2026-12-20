//! Daemon activity inside Settings. A block is a sequence in one daemon
//! run. Pinning the page and pausing the clock are independent.
mod capture;
mod colour;
mod grid;
mod legend;
mod participant_activity;
mod snapshot;
mod summary;
#[cfg(test)]
mod tests;

use super::{Shown, rows};
use crate::{
    service::{DaemonPane, Inventory},
    theme::{self, caption, literal, short},
    widgets,
};
use airc_api::api::{self, DaemonEventKind as Event, MessageKind, Request};
use capture::{Capture, Index};
use egui::{RichText, Ui};
use std::time::{Duration, Instant};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    #[default]
    Messages,
    Journal,
    Queue,
    Exchange,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Size {
    #[default]
    Auto,
    Large,
    Compact,
}

#[derive(Default)]
struct Position {
    selected: Option<u64>,
    first: Option<u64>,
    held_size: Option<usize>,
}

#[derive(Default)]
pub(super) struct Inspector {
    data: Capture,
    index: Index,
    loading: Inventory<api::DaemonActivity>,
    preview: Inventory<(u64, Option<api::Message>)>,
    preview_id: Option<u64>,
    error: Option<String>,
    view: View,
    legend: legend::Legend,
    peer: String,
    lane: Option<bool>,
    queue_page: usize,
    size: Size,
    position: Position,
    paused: Option<u64>,
    // Resolve sends and completions in the same millisecond individually.
    through: Option<u64>,
    replay: Option<Instant>,
    volumes: [usize; 31],
    pressure: summary::Pressure,
    participants: participant_activity::Participants,
    colours: colour::Colours,
    peer_sort: summary::Sort,
    problems: bool,
    problem_counts: (usize, usize),
    slow_after_ms: u64,
    span: grid::Span,
    selected_start: Option<u64>,
    drag_start: Option<u64>,
    file_choice: Option<snapshot::Choice>,
    snapshot_preview: Option<snapshot::Preview>,
    file_error: Option<String>,
    file_job: Option<snapshot::FileJob>,
    relative_clock: bool,
    offline: Option<Box<Self>>,
}

impl Inspector {
    fn stamp(&self, at: u64) -> String {
        if self.relative_clock {
            format!("+{}.{:03} s", at / 1000, at % 1000)
        } else {
            crate::time::stamp(at)
        }
    }

    fn scope_start(&self, at: u64) -> u64 {
        self.selected_start
            .unwrap_or_else(|| self.span.start(&self.data, at))
            .min(at)
    }

    fn at(&self) -> u64 {
        self.paused.unwrap_or(self.data.now)
    }
    fn refresh(&mut self, ui: &Ui, shown: &Shown<'_>) {
        let cursor = self.data.cursor();
        let run = self.data.run.clone();
        self.loading.refresh_every(
            ui.ctx(),
            &shown.choices.target,
            Duration::from_secs(1),
            move |client| capture::read(client, &run, cursor),
        );
        match self.loading.take() {
            Some(Ok(page)) => {
                if page.run != self.data.run {
                    self.preview = Inventory::default();
                    self.preview_id = None;
                    self.legend = Default::default();
                    self.colours = Default::default();
                    self.reset();
                    self.paused = None;
                    self.through = None;
                    self.replay = None;
                    self.peer.clear();
                    self.participants = Default::default();
                    self.problems = false;
                    self.slow_after_ms = Self::initial_age();
                }
                self.error = None;
                let changed = !page.events.is_empty() || self.data.run != page.run;
                self.data.update(page);
                if changed {
                    self.colours.refresh(&self.data);
                }
                if self
                    .position
                    .selected
                    .is_some_and(|seq| self.data.get(seq).is_none())
                {
                    self.position = Position::default();
                }
                if changed || self.paused.is_none() {
                    self.reindex();
                }
            }
            Some(Err(error)) => self.error = Some(error),
            None => {}
        }
        self.advance_replay(ui);
    }

    fn advance_replay(&mut self, ui: &Ui) {
        if let Some(tick) = self.replay {
            if tick.elapsed() >= Duration::from_secs(1) {
                self.through = None;
                let next = self.at().saturating_add(2000);
                let live = next >= self.data.now.saturating_sub(1000);
                self.paused = (!live).then_some(next);
                self.replay = (!live).then(Instant::now);
                self.reindex();
            }
            ui.ctx()
                .request_repaint_after(Duration::from_secs(1).saturating_sub(tick.elapsed()));
        }
    }
    fn freeze(&mut self) {
        if self.paused.is_none() {
            self.paused = Some(self.data.now);
            self.through = Some(self.data.cursor());
        }
        self.replay = None;
    }

    fn reindex(&mut self) {
        if self.slow_after_ms == 0 {
            self.slow_after_ms = Self::initial_age();
        }
        self.index = self.data.index(self.at(), self.through);
        if !self.peer.is_empty() && !self.index.peers.contains_key(&self.peer) {
            self.peer.clear();
            self.lane = None;
        }
        let problems = std::mem::take(&mut self.problems);
        if matches!(self.view, View::Queue | View::Exchange) {
            let counts = summary::Pressure::measure(self);
            self.problem_counts = (counts.slow, counts.failed);
            self.problems = problems;
            self.pressure = if problems {
                summary::Pressure::measure(self)
            } else {
                counts
            };
        } else {
            self.pressure = Default::default();
        }
        self.filter_index();
        self.volumes = self.volumes_for_view();
    }
    fn reset(&mut self) {
        self.position = Position::default();
        self.lane = None;
        self.queue_page = 0;
    }
    fn seek(&mut self, at: Option<u64>) {
        self.through = None;
        self.paused = at;
        self.replay = None;
        self.reset();
        self.reindex();
    }
    fn seek_event(&mut self, seq: u64) {
        if let Some(event) = self.data.get(seq) {
            self.paused = Some(event.at_ms);
            self.through = Some(seq);
            self.replay = None;
            self.reindex();
        }
    }

    fn jump(&mut self, view: View, seq: u64) {
        if self.data.get(seq).is_none() {
            return;
        }
        self.view = view;
        self.reset();
        let entry = self.data.get(seq).expect("retained entry");
        if let Event::Sending(info) | Event::Received(info) = &entry.event {
            self.peer = info.peer.clone();
            self.lane = Some(matches!(entry.event, Event::Received(_)));
        }
        self.position.selected = Some(seq);
        self.position.first = Some(seq);
        self.legend = Default::default();
        self.reindex();
    }
    pub(super) fn show(&mut self, ui: &mut Ui, shown: &Shown<'_>, daemon: &DaemonPane) {
        if self.offline.is_some() || !shown.online {
            self.snapshot_controls(ui, shown.online);
        }
        if let Some(offline) = &mut self.offline {
            offline.offline_board(ui, daemon);
            return;
        }
        let Some(workspace) = shown.workspace.filter(|_| shown.online) else {
            if !self.data.run.is_empty() {
                self.data = Capture::default();
                self.index = Index::default();
                self.loading = Inventory::default();
                self.preview = Inventory::default();
                self.preview_id = None;
                self.reset();
            }
            ui.label(caption("Reconnect to inspect daemon activity."));
            return;
        };
        self.refresh(ui, shown);
        let place = daemon.location();
        ui.horizontal(|ui| {
            widgets::dot(ui, widgets::Health::Good);
            ui.label(caption(format!(
                "{place}  ·  Connected peers {}  ·  Channels {}",
                workspace.identity.connected, workspace.identity.channels
            )));
        });
        self.view_tabs(ui);
        if let Some(error) = &self.error {
            ui.label(RichText::new(literal(error, false)).color(theme::ERROR));
            return;
        }
        if self.data.run.is_empty() {
            ui.spinner();
            return;
        }
        if matches!(self.view, View::Queue | View::Exchange) {
            self.problems_picker(ui);
            self.pressure_row(ui);
            if self.view == View::Exchange {
                self.network_efficiency(ui);
            }
        }
        let selected = self.board(ui, daemon);
        if let Some(seq) = selected
            && self.data.get(seq).is_some()
        {
            rows::group(ui, |ui| self.detail(ui, shown, daemon, seq));
        } else {
            self.show_empty(ui);
        }
        self.timeline(ui);
        self.snapshot_controls(ui, shown.online);
        if self.view == View::Messages {
            self.participant_activity(ui, shown);
        }
        if self.data.first() > 1 {
            ui.label(caption(format!(
                "Earlier activity has rolled off. Capture begins at event {}.",
                self.data.first()
            )));
        }
    }

    fn view_tabs(&mut self, ui: &mut Ui) {
        if widgets::segments_sized(
            ui,
            32.,
            &mut self.view,
            &[
                (
                    View::Messages,
                    "Messages",
                    "Readable entries recorded by this daemon",
                ),
                (View::Journal, "Journal", "Committed node records"),
                (
                    View::Queue,
                    "Queue",
                    "Outbound sends still awaiting completion",
                ),
                (
                    View::Exchange,
                    "Peer exchange",
                    "Datagrams received and send attempts completed",
                ),
            ],
        ) {
            self.reset();
            self.colours.reset_mode();
            self.legend = Default::default();
            self.reindex();
        }
    }

    fn show_empty(&self, ui: &mut Ui) {
        if self.legend.filtered() {
            ui.label(caption(
                "No matching activity at this time. Choose All to clear the filter.",
            ));
            return;
        }
        if self.view == View::Exchange && self.peer.is_empty() && !self.pressure.peers.is_empty() {
            return;
        }
        ui.label(caption(match self.view {
            View::Messages => "No readable messages in this capture.",
            View::Journal => "No journal records in this capture.",
            View::Queue => "No outbound packets awaiting completion.",
            View::Exchange if self.peer.is_empty() => "No peer traffic in this capture.",
            View::Exchange => "No packets for this peer at the selected time.",
        }));
    }

    fn detail(&mut self, ui: &mut Ui, shown: &Shown<'_>, daemon: &DaemonPane, seq: u64) {
        let entry = self.data.get(seq).expect("selected from the capture");
        let mut jump = None;
        let mut boundary = None;
        let mut target = None;
        let mut links = Vec::new();
        let title;
        let mut text = String::new();
        let mut key = format!("Event {seq}");
        let mut stamp = entry.at_ms;
        match &entry.event {
            Event::Recorded {
                record,
                channel,
                message,
                kind,
                received,
            } => {
                let group = channel.as_ref().map_or_default(|id| {
                    let name = shown
                        .workspace
                        .and_then(|w| w.channels.iter().find(|c| &c.channel == id))
                        .and_then(|c| c.name.as_deref());
                    theme::channel_label(name, id)
                });
                title = format!(
                    "{}   {group}",
                    kind.map_or_else(|| literal(record, false), |k| format!("{k:?}"))
                );
                if let (Some(ch), Some(msg)) = (channel, message) {
                    key = literal(msg, false);
                    if kind.is_some() {
                        target = Some((ch.clone(), msg.clone()));
                        if self.view == View::Messages {
                            links.push(("View in journal", View::Journal, seq));
                        } else {
                            links.push(("View message", View::Messages, seq));
                        }
                    }
                }
                if let Some(n) = received
                    && self.data.get(*n).is_some()
                {
                    links.push(("View packet", View::Exchange, *n));
                }
                if target.is_none() {
                    text = format!("Committed record · {}", literal(record, false));
                }
            }
            Event::Sending(p) | Event::Received(p) => {
                let incoming = matches!(entry.event, Event::Received(_));
                let peer = daemon
                    .peer_label(&p.peer)
                    .unwrap_or_else(|| literal(short(&p.peer), false));
                let route = if incoming {
                    format!("{peer} → here")
                } else {
                    format!("Here → {peer}")
                };
                title = format!("{}   {route}", literal(&p.frame, false));
                let state = if incoming {
                    if let Some(ids) = self.index.records.get(&seq) {
                        format!("Received · {} journal records", ids.len())
                    } else {
                        "Received".into()
                    }
                } else if let Some(&(done, ok)) = self.index.finished.get(&seq) {
                    stamp = done;
                    links.push(("Before send", View::Queue, seq));
                    format!(
                        "{} in {} ms",
                        if ok { "Sent" } else { "Failed or cancelled" },
                        done.saturating_sub(entry.at_ms)
                    )
                } else {
                    if self.index.later.contains_key(&seq) {
                        links.push(("Follow send", View::Exchange, seq));
                    }
                    format!("Pending for {} ms", self.at().saturating_sub(stamp))
                };
                text = format!("{state} · {} bytes", p.bytes);
                if p.carried_truncated {
                    text.push_str(" · Partial envelope list");
                }
                if let Some(v) = p.version {
                    text.push_str(&format!(" · Sync {v}"));
                }
                key = format!("Packet {seq}");
            }
            Event::Finished { .. } => return,
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).strong());
            ui.label(caption(crate::time::stamp(stamp)));
        });
        if let Some((channel, message)) = target {
            if self.preview_id != Some(seq) {
                self.preview_id = Some(seq);
                self.preview.invalidate();
                self.preview.take();
            }
            self.preview.refresh_every(
                ui.ctx(),
                &shown.choices.target,
                Duration::from_secs(2),
                move |client| {
                    client.check_version().map_err(|e| e.to_string())?;
                    let reply = client
                        .call_as::<api::MessageContext>(&Request::MessageContext(
                            api::op::MessageContext {
                                channel,
                                message: message.clone(),
                                include_ignored: false,
                                radius: Some(0),
                            },
                        ))
                        .map_err(|e| e.to_string())?;
                    Ok((
                        seq,
                        reply
                            .page
                            .items
                            .into_iter()
                            .find(|m| m.id == message && !m.ignored),
                    ))
                },
            );
            text = match self.preview.result() {
                Some(Ok((id, Some(m)))) if *id == seq => {
                    let author = shown
                        .known_names
                        .get(&m.author)
                        .cloned()
                        .unwrap_or_else(|| literal(short(&m.author), false));
                    let body = literal(&m.text.chars().take(240).collect::<String>(), false);
                    format!("{author}  ·  {body}")
                }
                Some(Ok((id, None))) if *id == seq => "No visible text in local history.".into(),
                Some(Err(_)) => "Local context is unavailable.".into(),
                _ => "Reading local context…".into(),
            };
        } else {
            self.preview_id = None;
            self.preview.take();
        }
        ui.add(egui::Label::new(text).truncate());
        ui.horizontal(|ui| {
            ui.label(caption(short(&key))).on_hover_text(&key);
            for (label, view, n) in links {
                if ui.link(label).clicked() {
                    if view == View::Queue {
                        boundary = Some(n);
                    } else if self.view == View::Queue && view == View::Exchange {
                        boundary = self.index.later.get(&n).copied();
                    }
                    jump = Some((view, n));
                }
            }
        });
        if let Some(ids) = self
            .index
            .records
            .get(&seq)
            .filter(|_| matches!(entry.event, Event::Received(_)))
        {
            let records = ids.len();
            ui.collapsing(format!("Journal records ({records})"), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("activity-records", seq))
                    .max_height(120.0)
                    .show_rows(ui, 22.0, records, |ui, rows| {
                        for index in rows {
                            let record = ids[index];
                            if ui.link(format!("Journal event {record}")).clicked() {
                                jump = Some((View::Journal, record));
                            }
                        }
                    });
            });
        }
        if let Event::Recorded {
            message: Some(message),
            ..
        } = &entry.event
            && let Some(sends) = self.index.attempts.get(message)
        {
            ui.collapsing(format!("Local send attempts ({})", sends.len()), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("activity-attempts", seq))
                    .max_height(120.0)
                    .show_rows(ui, 22.0, sends.len(), |ui, rows| {
                        for index in rows {
                            let sending = sends[index];
                            let (view, finish) =
                                if let Some(&finished) = self.index.completions.get(&sending) {
                                    (View::Exchange, finished)
                                } else {
                                    (View::Queue, sending)
                                };
                            if ui.link(format!("Send event {sending}")).clicked() {
                                boundary = Some(finish);
                                jump = Some((view, sending));
                            }
                        }
                    });
            });
        }
        if let Some((view, n)) = jump {
            if let Some(seq) = boundary {
                self.seek_event(seq);
            }
            self.jump(view, n);
        }
    }
}
