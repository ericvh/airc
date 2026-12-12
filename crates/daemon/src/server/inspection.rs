//! Bounded process-local activity metadata. Never hold the activity lock
//! across node work, I/O, or serialization of a response.
use super::{Core, Shared, api, now, text};
use airc_net::PeerId;
use airc_node::Stored;
use airc_proto::MsgId;
use api::{DaemonActivity, DaemonEvent, DaemonEventKind as Event, PacketInfo};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Mutex};

const CAPACITY: usize = 32_768;
const PAGE: usize = 1024;

#[derive(Default)]
struct Ring {
    latest: u64,
    events: VecDeque<DaemonEvent>,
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

    fn push(&self, event: Event) -> u64 {
        let mut ring = self.ring.lock().expect("activity");
        ring.latest += 1;
        let sequence = ring.latest;
        if ring.events.len() == CAPACITY {
            ring.events.pop_front();
        }
        ring.events.push_back(DaemonEvent {
            sequence,
            at_ms: now(),
            event,
        });
        sequence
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
            events: ring.events.range(offset..).take(PAGE).cloned().collect(),
        }
    }

    pub(super) fn received(&self, peer: &PeerId, bytes: &[u8], records: Range<usize>) {
        let sequence = self.push(Event::Received(packet(peer, bytes)));
        if !records.is_empty() {
            self.ring.lock().expect("activity").receipt = Some((records, sequence));
        }
    }

    pub(super) fn sending(self: &Arc<Self>, peer: &PeerId, bytes: &[u8]) -> Attempt {
        let sending = self.push(Event::Sending(packet(peer, bytes)));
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
        self.inspection.push(Event::Finished {
            sending: self.sending,
            success: self.success,
        });
    }
}

// Only read the version and postcard variant tag. A receive is not
// evidence that a packet validated. Do not decode a second untrusted body.
fn packet(peer: &PeerId, bytes: &[u8]) -> PacketInfo {
    let version = bytes
        .first()
        .copied()
        .filter(|v| airc_proto::supports_wire_version(*v));
    let frame = match (version, bytes.get(1)) {
        (Some(_), Some(0)) => "sync",
        (Some(_), Some(1)) => "envelopes",
        (Some(_), Some(2)) => "fork",
        (Some(_), Some(3)) => "join",
        (Some(_), Some(4)) => "fetch",
        (Some(_), Some(5)) => "history",
        _ => "other",
    };
    PacketInfo {
        peer: text::peer(peer),
        bytes: bytes.len(),
        frame: frame.into(),
        version,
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
                channel = Some(text::channel(&group));
                message = Some(text::message(&id));
                kind = core.node.inspect_recorded(
                    &self.main,
                    &group,
                    &id,
                    airc_api::presentation::kind,
                );
                "envelope"
            } else {
                match record {
                    Stored::Retention { channel: id, .. } => {
                        channel = Some(text::channel(id));
                        "retention"
                    }
                    Stored::Subscription { channel: id, .. } => {
                        channel = Some(text::channel(id));
                        "subscription"
                    }
                    Stored::Renewal { channel: id, .. } => {
                        channel = Some(text::channel(id));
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
            self.inspection.push(Event::Recorded {
                record: label.into(),
                channel,
                message,
                kind,
                received,
            });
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
            capture.push(Event::Finished {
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
