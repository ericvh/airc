//! Bounded process-local activity metadata. Never hold the activity lock
//! across node work, I/O, or serialization of a response.
use super::{Core, Shared, api, now, text};
use airc_net::PeerId;
use airc_node::Stored;
use airc_proto::MsgId;
use api::{DaemonActivity, DaemonEvent, DaemonEventKind as Event, PacketInfo};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

const CAPACITY: usize = 32_768;
const PAGE: usize = 1024;

// Only keep a small working set of formatted endpoints. Even under churn,
// old events own their labels and the index cannot grow with uptime.
const PEERS: usize = 64;

struct Packet {
    peer: Arc<str>,
    bytes: usize,
    version: Option<u8>,
    tag: Option<u8>,
}

enum Entry {
    Received(Packet),
    Sending(Packet),
    Finished { sending: u64, success: bool },
    // A journal record keeps its IDs, formatted only when the ring is read:
    // a ring of recorded messages otherwise held two hexadecimal strings
    // per message (ADR 0089).
    Recorded(Box<Recorded>),
}

struct Recorded {
    record: &'static str,
    channel: Option<airc_proto::ChannelId>,
    message: Option<MsgId>,
    kind: Option<api::MessageKind>,
    received: Option<u64>,
}

impl Entry {
    fn event(&self) -> Event {
        match self {
            Self::Received(packet) => Event::Received(packet.info()),
            Self::Sending(packet) => Event::Sending(packet.info()),
            Self::Finished { sending, success } => Event::Finished {
                sending: *sending,
                success: *success,
            },
            Self::Recorded(record) => Event::Recorded {
                record: record.record.to_owned(),
                channel: record.channel.as_ref().map(text::channel),
                message: record.message.as_ref().map(text::message),
                kind: record.kind,
                received: record.received,
            },
        }
    }
}

#[derive(Default)]
struct Ring {
    latest: u64,
    events: VecDeque<(u64, Entry)>,
    peers: BTreeMap<PeerId, Arc<str>>,
    // The event loop flushes after each receipt. A local request can
    // drain the same batch first, while holding the same core lock.
    receipt: Option<(Range<usize>, u64)>,
}

pub(super) struct Inspection {
    run: String,
    ring: Mutex<Ring>,
}

impl Inspection {
    pub(super) fn new() -> Self {
        Self {
            run: format!("{}-{}", std::process::id(), now()),
            ring: Mutex::default(),
        }
    }

    fn push(&self, entry: Entry) -> u64 {
        self.ring.lock().expect("activity").push(entry)
    }

    pub(super) fn page(&self, after: u64) -> DaemonActivity {
        let ring = self.ring.lock().expect("activity");
        let dropped_through = ring.latest - ring.events.len() as u64;
        let offset = after.min(ring.latest).saturating_sub(dropped_through) as usize;
        DaemonActivity {
            run: self.run.clone(),
            now_ms: now(),
            dropped_through,
            latest: ring.latest,
            events: ring
                .events
                .range(offset..)
                .take(PAGE)
                .enumerate()
                .map(|(index, (at_ms, entry))| DaemonEvent {
                    sequence: dropped_through + (offset + index) as u64 + 1,
                    at_ms: *at_ms,
                    event: entry.event(),
                })
                .collect(),
        }
    }

    pub(super) fn received(&self, peer: &PeerId, bytes: &[u8], records: Range<usize>) {
        let mut ring = self.ring.lock().expect("activity");
        let packet = ring.packet(peer, bytes);
        let sequence = ring.push(Entry::Received(packet));
        if !records.is_empty() {
            ring.receipt = Some((records, sequence));
        }
    }

    pub(super) fn sending(self: &Arc<Self>, peer: &PeerId, bytes: &[u8]) -> Attempt {
        let mut ring = self.ring.lock().expect("activity");
        let packet = ring.packet(peer, bytes);
        let sending = ring.push(Entry::Sending(packet));
        Attempt {
            inspection: self.clone(),
            sending,
            success: false,
        }
    }
}

// The runtime drops the future on timeout, cancellation or shutdown.
pub(super) struct Attempt {
    inspection: Arc<Inspection>,
    sending: u64,
    success: bool,
}

impl Attempt {
    pub(super) fn finish(mut self, success: bool) {
        self.success = success;
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        self.inspection.push(Entry::Finished {
            sending: self.sending,
            success: self.success,
        });
    }
}

impl Ring {
    fn push(&mut self, entry: Entry) -> u64 {
        self.latest += 1;
        if self.events.len() == CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back((now(), entry));
        self.latest
    }

    // Read only the header. A receive is not evidence of validation.
    fn packet(&mut self, peer: &PeerId, bytes: &[u8]) -> Packet {
        let label = match self.peers.get(peer) {
            Some(label) => Arc::clone(label),
            None => {
                if self.peers.len() == PEERS {
                    self.peers.clear();
                }
                let label: Arc<str> = text::peer(peer).into();
                self.peers.insert(peer.clone(), Arc::clone(&label));
                label
            }
        };
        Packet {
            peer: label,
            bytes: bytes.len(),
            version: bytes.first().copied(),
            tag: bytes.get(1).copied(),
        }
    }
}

impl Packet {
    fn info(&self) -> PacketInfo {
        let version = self
            .version
            .filter(|v| airc_proto::supports_wire_version(*v));
        let frame = match (version, self.tag) {
            (Some(_), Some(0)) => "sync",
            (Some(_), Some(1)) => "envelopes",
            (Some(_), Some(2)) => "fork",
            (Some(_), Some(3)) => "join",
            (Some(_), Some(4)) => "fetch",
            (Some(_), Some(5)) => "history",
            _ => "other",
        };
        PacketInfo {
            peer: self.peer.to_string(),
            bytes: self.bytes,
            frame: frame.into(),
            version,
        }
    }
}

impl Shared {
    pub(super) fn recorded(
        &self,
        core: &mut Core,
        stored: &[Stored],
        ids: Vec<(airc_proto::ChannelId, MsgId)>,
    ) {
        self.record_arrivals(core, &ids);
        let mut ids = ids.into_iter();
        if stored.is_empty() {
            return;
        }
        let receipt = self
            .inspection
            .ring
            .lock()
            .expect("activity")
            .receipt
            .take();
        for (index, record) in stored.iter().enumerate() {
            let received = receipt
                .as_ref()
                .filter(|(range, _)| range.contains(&index))
                .map(|(_, seq)| *seq);
            let mut channel = None;
            let mut message = None;
            let mut kind = None;
            let label = if record.envelope().is_some() {
                let (group, id) = ids.next().expect("ID for every journal envelope");
                kind = core.node.inspect_recorded(
                    &self.main,
                    &group,
                    &id,
                    airc_api::presentation::kind,
                );
                channel = Some(group);
                message = Some(id);
                "envelope"
            } else {
                match record {
                    Stored::Retention { channel: id, .. } => {
                        channel = Some(id.clone());
                        "retention"
                    }
                    Stored::Subscription { channel: id, .. } => {
                        channel = Some(id.clone());
                        "subscription"
                    }
                    Stored::Renewal { channel: id, .. } => {
                        channel = Some(id.clone());
                        "renewal"
                    }
                    Stored::Fork(..) => "fork",
                    Stored::OwnerHistory { .. } => "owner_history",
                    Stored::MailboxRegistration(_) => "mailbox",
                    Stored::SigningHold(_) => "signing_hold",
                    Stored::LifecycleReceipt { .. } => "lifecycle",
                    Stored::ModerationNotice(_) | Stored::SealedModerationNotice(_) => "moderation",
                    _ => "other",
                }
            };
            self.inspection
                .push(Entry::Recorded(Box::new(Recorded {
                    record: label,
                    channel,
                    message,
                    kind,
                    received,
                })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_pages_keep_the_newest_events_and_report_loss() {
        let capture = Inspection::new();
        for sending in 1..=CAPACITY + 7 {
            capture.push(Entry::Finished {
                sending: sending as u64,
                success: true,
            });
        }
        let first = capture.page(0);
        assert_eq!(first.dropped_through, 7);
        assert_eq!(first.events.len(), PAGE);
        assert_eq!(first.events[0].sequence, 8);
        let cursor = first.events.last().unwrap().sequence;
        assert_eq!(capture.page(cursor).events[0].sequence, cursor + 1);
        assert!(capture.page(first.latest).events.is_empty());
    }

    #[test]
    fn packet_labels_survive_peer_churn_and_short_headers() {
        let capture = Inspection::new();
        let peer = PeerId(vec![0; 32]);
        let bytes = airc_proto::Wire::Envelopes(vec![]).to_bytes().unwrap();
        capture.received(&peer, &bytes, 1..3);
        capture.received(&peer, &bytes[..1], 0..0);
        capture.received(&peer, &[], 0..0);
        capture.received(&peer, &[255, 0], 0..0);
        for i in 1..=PEERS {
            capture.received(&PeerId(vec![i as u8; 32]), &bytes, 0..0);
        }
        let page = capture.page(0);
        for (index, event) in page.events[..4].iter().enumerate() {
            let Event::Received(packet) = &event.event else {
                panic!("expected packet")
            };
            assert_eq!(packet.peer, text::peer(&peer));
            assert_eq!(packet.version, (index < 2).then_some(bytes[0]));
            assert_eq!(packet.frame, if index == 0 { "envelopes" } else { "other" });
        }
        let ring = capture.ring.lock().unwrap();
        assert!(ring.peers.len() <= PEERS);
        assert_eq!(ring.receipt, Some((1..3, 1)));
    }

    #[test]
    fn cancelled_attempt_finishes_without_claiming_delivery() {
        let capture = Arc::new(Inspection::new());
        let peer = PeerId(vec![1; 32]);
        let bytes = airc_proto::Wire::Envelopes(vec![]).to_bytes().unwrap();
        drop(capture.sending(&peer, &bytes));
        let page = capture.page(0);
        assert!(matches!(&page.events[0].event,Event::Sending(p) if p.frame=="envelopes"));
        assert!(matches!(
            page.events[1].event,
            Event::Finished {
                sending: 1,
                success: false
            }
        ));
    }
}
