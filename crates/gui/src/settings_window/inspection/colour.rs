//! Colour is a second encoding of the same selected observations.
use super::{Event, Inspector, View, legend::SWATCHES, summary};
use crate::theme::{self, caption, literal, short};
use egui::{Color32, Ui, Vec2};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Category,
    Channel,
    Peer,
    Latency,
    Outcome,
    Age,
    Size,
}

const TIME: &[&str] = &["< 10 ms", "10–99 ms", "100–999 ms", "1–9.9 s", "≥ 10 s"];
const SIZE: &[&str] = &["< 1 KiB", "1–3 KiB", "4–15 KiB", "16–63 KiB", "≥ 64 KiB"];
const OUTCOME: &[&str] = &[
    "Received",
    "Pending",
    "Completed locally",
    "Failed or cancelled",
];
const UNKNOWN: usize = SWATCHES.len() - 1;

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Category => "Category",
            Self::Channel => "Channel",
            Self::Peer => "Peer",
            Self::Latency => "Latency",
            Self::Outcome => "Outcome",
            Self::Age => "Age",
            Self::Size => "Size",
        }
    }

    fn scale(self) -> &'static [&'static str] {
        match self {
            Self::Latency | Self::Age => TIME,
            Self::Size => SIZE,
            Self::Outcome => OUTCOME,
            _ => &[],
        }
    }
}

#[derive(Default)]
pub(super) struct Colours {
    mode: Mode,
    channels: Vec<String>,
    peers: Vec<String>,
    overflow_channels: bool,
    overflow_peers: bool,
}

impl Colours {
    pub fn refresh(&mut self, capture: &super::Capture) {
        let mut channels = std::collections::BTreeSet::new();
        let mut peers = std::collections::BTreeSet::new();
        for entry in capture.events() {
            match &entry.event {
                Event::Recorded {
                    channel: Some(channel),
                    ..
                } => {
                    channels.insert(channel.as_str());
                }
                Event::Received(packet) | Event::Sending(packet) => {
                    peers.insert(packet.peer.as_str());
                }
                _ => {}
            }
        }
        let assign = |slots: &mut Vec<String>, held: std::collections::BTreeSet<&str>| {
            // Keep surviving slots in place when an identifier rolls off.
            for slot in slots
                .iter_mut()
                .filter(|slot| !held.contains(slot.as_str()))
            {
                slot.clear();
            }
            for id in &held {
                if slots.iter().any(|slot| slot == id) {
                    continue;
                }
                if let Some(free) = slots.iter_mut().find(|slot| slot.is_empty()) {
                    (*id).clone_into(free);
                } else if slots.len() < UNKNOWN - 1 {
                    slots.push((*id).to_owned());
                } else {
                    break;
                }
            }
            held.len() > UNKNOWN - 1
        };
        self.overflow_channels = assign(&mut self.channels, channels);
        self.overflow_peers = assign(&mut self.peers, peers);
    }

    pub fn select(&mut self, ui: &mut Ui, view: View) {
        egui::ComboBox::from_id_salt("activity-colour")
            .selected_text(format!("Colour by {}", self.mode.label()))
            .show_ui(ui, |ui| {
                for mode in [
                    Mode::Category,
                    Mode::Channel,
                    Mode::Peer,
                    Mode::Latency,
                    Mode::Outcome,
                    Mode::Age,
                    Mode::Size,
                ] {
                    if mode == Mode::Channel && matches!(view, View::Queue | View::Exchange)
                        || matches!(mode, Mode::Latency | Mode::Outcome | Mode::Size)
                            && matches!(view, View::Messages | View::Journal)
                    {
                        continue;
                    }
                    ui.selectable_value(&mut self.mode, mode, mode.label());
                }
            });
    }

    pub fn reset_mode(&mut self) {
        self.mode = Mode::Category;
    }

    pub fn key(&self, ui: &mut Ui) {
        if self.mode == Mode::Category {
            return;
        }
        let swatch = |ui: &mut Ui, label: &str, colour| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2., colour);
                ui.label(caption(label));
            });
        };
        ui.horizontal_wrapped(|ui| {
            for (i, label) in self.mode.scale().iter().enumerate() {
                swatch(ui, label, SWATCHES[i]);
            }
            if matches!(self.mode, Mode::Channel | Mode::Peer) {
                let (ids, overflow) = if self.mode == Mode::Channel {
                    (&self.channels, self.overflow_channels)
                } else {
                    (&self.peers, self.overflow_peers)
                };
                for (i, id) in ids.iter().enumerate().filter(|(_, id)| !id.is_empty()) {
                    swatch(ui, &literal(short(id), false), SWATCHES[i]);
                }
                if overflow {
                    swatch(ui, "Other observed", SWATCHES[UNKNOWN - 1]);
                }
            }
            swatch(ui, "Unavailable", theme::PLACEHOLDER);
        });
    }
}

fn interval(value: u64, limits: [u64; 4]) -> usize {
    limits.partition_point(|&edge| value >= edge)
}

impl Inspector {
    pub(super) fn colour(&self, entry: &airc_api::api::DaemonEvent) -> (Color32, String) {
        let packet = match &entry.event {
            Event::Sending(packet) | Event::Received(packet) => Some(packet),
            _ => None,
        };
        let indexed = |id: Option<&String>, slots: &[String]| {
            id.map(|id| {
                (
                    slots
                        .iter()
                        .position(|slot| slot == id)
                        .unwrap_or(UNKNOWN - 1),
                    literal(id, false),
                )
            })
        };
        let timing = |value: u64, what: &str| {
            (
                interval(value, [10, 100, 1_000, 10_000]),
                format!("{what} {value} ms"),
            )
        };
        let result = match self.colours.mode {
            Mode::Category => {
                let category = self.view.category(&entry.event);
                Some((category, self.view.legend()[category].to_owned()))
            }
            Mode::Channel => match &entry.event {
                Event::Recorded { channel, .. } => {
                    indexed(channel.as_ref(), &self.colours.channels)
                }
                _ => None,
            },
            Mode::Peer => {
                let peer = packet.map(|p| &p.peer).or_else(|| match &entry.event {
                    Event::Recorded {
                        received: Some(seq),
                        ..
                    } => self.data.get(*seq).and_then(|other| match &other.event {
                        Event::Received(packet) => Some(&packet.peer),
                        _ => None,
                    }),
                    _ => None,
                });
                indexed(peer, &self.colours.peers)
            }
            Mode::Latency => match &entry.event {
                Event::Sending(_) => match self.index.finished.get(&entry.sequence) {
                    Some((_, true)) => self
                        .index
                        .completions
                        .get(&entry.sequence)
                        .and_then(|done| {
                            summary::duration(&self.data, &self.index, entry.sequence, *done)
                        })
                        .map(|ms| timing(ms, "Completed in")),
                    None => self
                        .at()
                        .checked_sub(entry.at_ms)
                        .map(|ms| timing(ms, "Pending for")),
                    Some((_, false)) => None,
                },
                _ => None,
            },
            Mode::Outcome => match &entry.event {
                Event::Received(_) => Some((0, OUTCOME[0].into())),
                Event::Sending(_) => {
                    let index = self
                        .index
                        .finished
                        .get(&entry.sequence)
                        .map_or(1, |&(_, success)| if success { 2 } else { 3 });
                    Some((index, OUTCOME[index].into()))
                }
                _ => None,
            },
            Mode::Age => self
                .at()
                .checked_sub(entry.at_ms)
                .map(|ms| timing(ms, "Age")),
            Mode::Size => packet.map(|p| {
                (
                    interval(p.bytes as u64, [1024, 4096, 16384, 65536]),
                    format!("{} bytes", p.bytes),
                )
            }),
        };
        result.map_or_else(
            || (theme::PLACEHOLDER, "Unavailable".into()),
            |(index, label)| (SWATCHES[index], label),
        )
    }
}
