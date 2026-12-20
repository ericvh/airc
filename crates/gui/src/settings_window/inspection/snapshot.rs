//! The offline file accepts only typed observations and file-local aliases.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use airc_api::api::{DaemonActivity, DaemonEvent, MessageKind, PacketInfo};
use serde::{Deserialize, Serialize};

use super::{Capture, Event, Inspector, View, capture::KEEP};
use crate::{picker, theme::caption};

const VERSION: u32 = 1;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileData {
    version: u32,
    elapsed_ms: u64,
    missing_before: u64,
    observations: Vec<Observation>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    milliseconds: u64,
    missing_before: u64,
    event: ObservationKind,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ObservationKind {
    Journal {
        record: Record,
        channel: Option<u32>,
        envelope: Option<u32>,
        kind: Option<MessageKind>,
        received: Option<u32>,
    },
    Received(Packet),
    Sending(Packet),
    Finished {
        sending: Option<u32>,
        success: bool,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    peer: u32,
    frame: Frame,
    version: Option<u8>,
    bytes: u32,
    carried: Vec<u32>,
    carried_truncated: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Record {
    Envelope,
    Retention,
    Subscription,
    Renewal,
    Other,
}

impl Record {
    fn from_label(label: &str) -> Self {
        match label {
            "envelope" => Self::Envelope,
            "retention" => Self::Retention,
            "subscription" => Self::Subscription,
            "renewal" => Self::Renewal,
            _ => Self::Other,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Envelope => "envelope",
            Self::Retention => "retention",
            Self::Subscription => "subscription",
            Self::Renewal => "renewal",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Frame {
    Envelopes,
    Sync,
    Fetch,
    Other,
}

impl Frame {
    fn from_label(label: &str) -> Self {
        match label {
            "envelopes" => Self::Envelopes,
            "sync" => Self::Sync,
            "fetch" => Self::Fetch,
            _ => Self::Other,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Envelopes => "envelopes",
            Self::Sync => "sync",
            Self::Fetch => "fetch",
            Self::Other => "other",
        }
    }
}

fn alias<'a>(names: &mut BTreeMap<&'a str, u32>, token: &'a str) -> u32 {
    let next = names.len() as u32 + 1;
    *names.entry(token).or_insert(next)
}

fn packet<'a>(
    peers: &mut BTreeMap<&'a str, u32>,
    envelopes: &mut BTreeMap<&'a str, u32>,
    info: &'a PacketInfo,
) -> Packet {
    Packet {
        peer: alias(peers, info.peer.as_str()),
        frame: Frame::from_label(&info.frame),
        version: info.version,
        bytes: u32::try_from(info.bytes).unwrap_or(u32::MAX),
        carried: info
            .carried
            .iter()
            .take(8)
            .map(|id| alias(envelopes, id))
            .collect(),
        carried_truncated: info.carried_truncated || info.carried.len() > 8,
    }
}

impl FileData {
    fn capture(capture: &Capture, from: u64, to: u64, through: Option<u64>) -> Self {
        let events: Vec<_> = capture
            .events()
            .filter(|entry| {
                entry.at_ms >= from && entry.at_ms <= to && capture.included(entry, to, through)
            })
            .collect();
        let origin = events.iter().map(|event| event.at_ms).min().unwrap_or(to);
        let sequences: BTreeMap<_, _> = events
            .iter()
            .enumerate()
            .map(|(i, entry)| (entry.sequence, i as u32 + 1))
            .collect();
        let mut channels = BTreeMap::new();
        let mut envelopes = BTreeMap::new();
        let mut peers = BTreeMap::new();
        let mut last = events
            .first()
            .map_or(0, |entry| entry.sequence.saturating_sub(1));
        let observations = events
            .into_iter()
            .map(|entry| {
                let event = match &entry.event {
                    Event::Recorded {
                        record,
                        channel,
                        message,
                        kind,
                        received,
                    } => ObservationKind::Journal {
                        record: Record::from_label(record),
                        channel: channel.as_ref().map(|id| alias(&mut channels, id)),
                        envelope: message.as_ref().map(|id| alias(&mut envelopes, id)),
                        kind: *kind,
                        received: received.and_then(|seq| sequences.get(&seq).copied()),
                    },
                    Event::Received(info) => {
                        ObservationKind::Received(packet(&mut peers, &mut envelopes, info))
                    }
                    Event::Sending(info) => {
                        ObservationKind::Sending(packet(&mut peers, &mut envelopes, info))
                    }
                    Event::Finished { sending, success } => ObservationKind::Finished {
                        sending: sequences.get(sending).copied(),
                        success: *success,
                    },
                };
                let missing_before = entry.sequence.saturating_sub(last).saturating_sub(1);
                last = entry.sequence;
                Observation {
                    milliseconds: entry.at_ms - origin,
                    missing_before,
                    event,
                }
            })
            .collect();
        Self {
            version: VERSION,
            elapsed_ms: to.saturating_sub(origin),
            missing_before: capture.first().saturating_sub(1),
            observations,
        }
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("Narrow the selected activity range before saving.".into());
        }
        airc_state::replace(path, &bytes).map_err(|e| e.to_string())
    }

    fn read(path: &Path) -> Result<Loaded, String> {
        if !path.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("Choose a regular activity snapshot file.".into());
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("The activity snapshot exceeds 16 MiB.".into());
        }
        let file: Self =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid activity snapshot.")?;
        file.activity()
    }

    fn activity(self) -> Result<Loaded, String> {
        if self.version != VERSION {
            return Err("Unsupported activity snapshot version.".into());
        }
        if self.observations.len() > KEEP
            || self.elapsed_ms > i64::MAX as u64
            || self.missing_before > u64::MAX - KEEP as u64
        {
            return Err("Activity snapshot values are out of bounds.".into());
        }
        let invalid = "Invalid activity snapshot observations.";
        let mut events: Vec<DaemonEvent> = Vec::new();
        let mut gaps = BTreeMap::new();
        let maximum = self.observations.len() as u32;
        for observation in self.observations {
            let sequence = events.len() as u64 + 1 + self.missing_before;
            if observation.missing_before > 0 {
                gaps.insert(sequence, observation.missing_before);
            }
            let lookup = |id: u32| {
                id.checked_sub(1)
                    .and_then(|index| events.get(index as usize))
            };
            let valid_alias = |id: u32| (1..=maximum).contains(&id);
            let valid_message = |id: u32| (1..=maximum.saturating_mul(9)).contains(&id);
            let packet = |packet: Packet| {
                if !valid_alias(packet.peer)
                    || packet.carried.len() > 8
                    || !packet.carried.iter().all(|&id| valid_message(id))
                {
                    return Err(invalid);
                }
                Ok(PacketInfo {
                    peer: format!("Peer {}", packet.peer),
                    frame: packet.frame.label().into(),
                    version: packet.version,
                    bytes: packet.bytes as usize,
                    carried: packet
                        .carried
                        .iter()
                        .map(|id| format!("Envelope {id}"))
                        .collect(),
                    carried_truncated: packet.carried_truncated,
                })
            };
            if observation.milliseconds > self.elapsed_ms {
                return Err(invalid.into());
            }
            let event = match observation.event {
                ObservationKind::Journal {
                    record,
                    channel,
                    envelope,
                    kind,
                    received,
                } => {
                    if channel.is_some_and(|id| !valid_alias(id))
                        || envelope.is_some_and(|id| !valid_message(id))
                    {
                        return Err(invalid.into());
                    }
                    let received = received
                        .map(|id| {
                            lookup(id)
                                .filter(|entry| matches!(entry.event, Event::Received(_)))
                                .map(|entry| entry.sequence)
                                .ok_or(invalid)
                        })
                        .transpose()?;
                    Event::Recorded {
                        record: record.label().into(),
                        channel: channel.map(|id| format!("Channel {id}")),
                        message: envelope.map(|id| format!("Envelope {id}")),
                        kind,
                        received,
                    }
                }
                ObservationKind::Received(value) => Event::Received(packet(value)?),
                ObservationKind::Sending(value) => Event::Sending(packet(value)?),
                ObservationKind::Finished { sending, success } => {
                    let sending = sending
                        .map(|id| {
                            lookup(id)
                                .filter(|entry| matches!(entry.event, Event::Sending(_)))
                                .map(|entry| entry.sequence)
                                .ok_or(invalid)
                        })
                        .transpose()?
                        .unwrap_or(0);
                    Event::Finished { sending, success }
                }
            };
            events.push(DaemonEvent {
                sequence,
                at_ms: observation.milliseconds,
                event,
            });
        }
        Ok(Loaded {
            activity: DaemonActivity {
                run: "Offline snapshot".into(),
                now_ms: self.elapsed_ms,
                dropped_through: self.missing_before,
                participants: None,
                latest: self.missing_before + u64::from(maximum),
                events,
            },
            gaps,
        })
    }
}

pub(super) type FileJob = std::sync::mpsc::Receiver<Result<Option<Loaded>, String>>;

pub(super) struct Loaded {
    activity: DaemonActivity,
    gaps: BTreeMap<u64, u64>,
}

pub(super) enum Choice {
    Save(picker::Pending, FileData),
    Open(picker::Pending),
}

/// The interval and exact redacted observations shown before saving.
pub(super) struct Preview {
    from: u64,
    to: u64,
    snapshot: FileData,
}

impl Inspector {
    fn prepare_snapshot(&mut self) {
        self.freeze();
        let to = self.at();
        let from = self.scope_start(to);
        self.snapshot_preview = Some(Preview {
            from,
            to,
            snapshot: FileData::capture(&self.data, from, to, self.through),
        });
    }

    pub(super) fn snapshot_controls(&mut self, ui: &mut egui::Ui, online: bool) {
        if let Some(job) = &self.file_job {
            match job.try_recv() {
                Ok(result) => {
                    self.file_job = None;
                    match result {
                        Ok(Some(loaded)) => {
                            let mut offline = Self {
                                relative_clock: true,
                                ..Default::default()
                            };
                            offline.data.update(loaded.activity);
                            offline.data.offline_gaps = loaded.gaps;
                            offline.colours.refresh(&offline.data);
                            offline.reindex();
                            self.offline = Some(Box::new(offline));
                            self.file_error = None;
                        }
                        Ok(None) => self.file_error = None,
                        Err(error) => self.file_error = Some(error),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.file_job = None;
                    self.file_error = Some("The activity snapshot worker stopped.".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let ready = match &self.file_choice {
            Some(Choice::Open(choice) | Choice::Save(choice, _)) => choice.poll(),
            None => None,
        };
        if let Some(picked) = ready {
            let choice = self.file_choice.take();
            if let (Some(path), Some(choice)) = (picked, choice) {
                let (send, receive) = std::sync::mpsc::channel();
                let ctx = ui.ctx().clone();
                let job = std::thread::Builder::new()
                    .name("airc activity snapshot".into())
                    .spawn(move || {
                        let result = match choice {
                            Choice::Save(_, snapshot) => snapshot.write(&path).map(|()| None),
                            Choice::Open(_) => FileData::read(&path).map(Some),
                        };
                        let _ = send.send(result);
                        ctx.request_repaint();
                    });
                match job {
                    Ok(_) => self.file_job = Some(receive),
                    Err(error) => self.file_error = Some(error.to_string()),
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.offline.is_some() {
                if ui.button("Close snapshot").clicked() {
                    self.offline = None;
                }
            } else {
                if ui
                    .add_enabled(
                        self.file_choice.is_none() && self.file_job.is_none(),
                        egui::Button::new("Open snapshot…"),
                    )
                    .clicked()
                {
                    self.file_choice =
                        picker::Pending::file_named(ui.ctx(), "Open activity snapshot")
                            .map(Choice::Open);
                }
                if ui
                    .add_enabled(
                        online
                            && self.data.first() > 0
                            && self.file_choice.is_none()
                            && self.file_job.is_none(),
                        egui::Button::new("Save snapshot…"),
                    )
                    .clicked()
                {
                    if self.snapshot_preview.take().is_none() {
                        self.prepare_snapshot();
                    }
                }
            }
        });
        if let Some(error) = &self.file_error {
            ui.label(caption(crate::theme::literal(error, false)));
        }
        if let Some(preview) = self
            .snapshot_preview
            .as_ref()
            .filter(|_| self.offline.is_none())
        {
            ui.label(caption(format!(
                "{} observations · {} to {}",
                preview.snapshot.observations.len(),
                crate::time::stamp(preview.from),
                crate::time::stamp(preview.to)
            )));
            ui.label(caption("The file replaces identifiers with aliases and omits message content. Timing, sizes and relationships can still identify a session."));
            if ui.button("Choose file…").clicked()
                && let Some(choice) =
                    picker::Pending::save_named(ui.ctx(), "Save activity snapshot")
                && let Some(preview) = self.snapshot_preview.take()
            {
                self.file_choice = Some(Choice::Save(choice, preview.snapshot));
            }
        }
    }

    pub(super) fn offline_board(&mut self, ui: &mut egui::Ui, daemon: &super::DaemonPane) {
        self.advance_replay(ui);
        ui.label(caption("Offline snapshot · Times relative to the capture"));
        if !self.data.offline_gaps.is_empty() {
            ui.label(caption(format!(
                "{} gaps between observations",
                self.data.offline_gaps.len()
            )));
        }
        self.view_tabs(ui);
        if matches!(self.view, View::Queue | View::Exchange) {
            self.problems_picker(ui);
            self.pressure_row(ui);
        }
        let selected = self.board(ui, daemon);
        self.timeline(ui);
        if let Some(entry) = selected.and_then(|seq| self.data.get(seq)) {
            let (_, value) = self.colour(entry);
            ui.label(caption(format!(
                "Event {} · +{} ms · {value}",
                entry.sequence, entry.at_ms
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_keeps_its_observations_after_stepping_and_a_new_capture_run() {
        let entry = |sequence, record: &str| DaemonEvent {
            sequence,
            at_ms: 100,
            event: Event::Recorded {
                record: record.into(),
                channel: None,
                message: None,
                kind: None,
                received: None,
            },
        };
        let activity = |run: &str, events: Vec<DaemonEvent>| DaemonActivity {
            run: run.into(),
            now_ms: 100,
            dropped_through: 0,
            participants: None,
            latest: events.last().unwrap().sequence,
            events,
        };
        let mut inspector = Inspector::default();
        inspector.data.update(activity(
            "initial",
            vec![entry(1, "retention"), entry(2, "renewal")],
        ));
        inspector.paused = Some(100);
        inspector.through = Some(1);
        inspector.prepare_snapshot();

        inspector.through = Some(2);
        let preview = inspector.snapshot_preview.as_ref().unwrap();
        let current =
            FileData::capture(&inspector.data, preview.from, preview.to, inspector.through);
        assert_eq!(current.observations.len(), 2);

        inspector
            .data
            .update(activity("replacement", vec![entry(1, "subscription")]));
        let preview = inspector.snapshot_preview.take().unwrap();
        assert!(matches!(
            preview.snapshot.observations.as_slice(),
            [Observation {
                event: ObservationKind::Journal {
                    record: Record::Retention,
                    ..
                },
                ..
            }]
        ));
    }

    #[test]
    fn snapshots_use_only_aliases_and_reject_bad_links_and_versions() {
        let secret = "private-token-at-source";
        let packet = PacketInfo {
            peer: secret.into(),
            frame: secret.into(),
            version: None,
            bytes: 12,
            carried: Vec::new(),
            carried_truncated: false,
        };
        let events = vec![
            DaemonEvent {
                sequence: 8,
                at_ms: 100,
                event: Event::Received(packet),
            },
            DaemonEvent {
                sequence: 9,
                at_ms: 110,
                event: Event::Recorded {
                    record: secret.into(),
                    channel: Some(secret.into()),
                    message: Some(secret.into()),
                    kind: Some(MessageKind::Chat),
                    received: Some(8),
                },
            },
        ];
        let mut capture = Capture::default();
        capture.update(DaemonActivity {
            run: secret.into(),
            now_ms: 115,
            dropped_through: 7,
            participants: None,
            latest: 9,
            events,
        });
        let data = FileData::capture(&capture, 0, 115, None);
        let encoded = serde_json::to_string(&data).unwrap();
        assert!(!encoded.contains(secret));
        let mut file: FileData = serde_json::from_str(&encoded).unwrap();
        assert!(matches!(
            file.observations[1].event,
            ObservationKind::Journal {
                received: Some(1),
                ..
            }
        ));
        file.version += 1;
        assert!(file.activity().is_err());
        let mut file: FileData = serde_json::from_str(&encoded).unwrap();
        assert!(matches!(
            file.observations[1].event,
            ObservationKind::Journal {
                received: Some(1),
                ..
            }
        ));
        file.observations[0].event = ObservationKind::Finished {
            sending: Some(2),
            success: true,
        };
        assert!(file.activity().is_err());
        let activity = data.activity().unwrap();
        assert_eq!(activity.activity.events.len(), 2);
        assert!(matches!(
            activity.activity.events[1].event,
            Event::Recorded {
                received: Some(8),
                ..
            }
        ));
    }
}
