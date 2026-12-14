//! What every process that drives a node shares: the clock it passes, how
//! it records what the node stored, and how it sends what the node queued.
//! The daemon and the mailbox both use it.

use std::collections::VecDeque;
use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use std::sync::{Arc, mpsc};

use airc_net::{Datagram, PeerId};
use airc_node::{Node, OutboundDatagram, SendQueues, Stored};
use airc_proto::{ChannelId, MsgId};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use airc_state as state;

use crate::journal::Journal;

/// Longest time one datagram may take to send: a dial's admission, at most
/// `airc_net::iroh::ADMISSION_TIMEOUT` (20 s), and 10 s to write it.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(30);

/// Bytes in flight to one peer through a [`PeerOutbox`], beyond a single
/// datagram. A new push or control frame waits for at most these
/// (ADR 0086).
pub const BYTES_PER_PEER: usize = 64 * 1024;

/// Bytes a [`PeerOutbox`] holds waiting for one peer: several full sync
/// responses, with room for a burst of pushes.
pub const QUEUED_BYTES_PER_PEER: usize = 8 * 1024 * 1024;

/// How long startup waits for a relay connection before serving anyway.
pub const ONLINE_WAIT: Duration = Duration::from_secs(5);

/// The time passed to the node: Unix milliseconds.
#[allow(
    clippy::disallowed_methods,
    reason = "the clock of the processes that drive a node"
)]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Records `stored`, what the node stored since the last call, then
/// compacts the journal when due. A retention change or a compaction
/// request from the node writes a full checkpoint, so that pruned entries
/// leave the journal. When a checkpoint is due it already includes this
/// event, so commit it instead of first appending a tail that it immediately
/// deletes. Received lifecycle decisions are committed after these
/// records and applied before the driver sends anything.
///
/// An error means an entry may be unrecorded. The caller sends nothing
/// more and stops: an entry sent and not recorded is written again at the
/// same log position after a restart, which is a fork.
pub fn record(
    journal: &mut Journal,
    node: &mut Node,
    stored: &[Stored],
) -> Result<(), state::Error> {
    record_entries(journal, node, stored, None)
}

/// As [`record`], given the channel and ID of each envelope record in
/// order, as [`Node::take_stored_with_ids`] returns them: each entry is
/// then appended once, as its checkpoint row (ADR 0089).
pub fn record_with_ids(
    journal: &mut Journal,
    node: &mut Node,
    stored: &[Stored],
    ids: &[(ChannelId, MsgId)],
) -> Result<(), state::Error> {
    record_entries(journal, node, stored, Some(ids))
}

fn record_entries(
    journal: &mut Journal,
    node: &mut Node,
    stored: &[Stored],
    ids: Option<&[(ChannelId, MsgId)]>,
) -> Result<(), state::Error> {
    let retention_changed = stored
        .iter()
        .any(|entry| matches!(entry, Stored::Retention { .. }));
    if node.take_compaction_request()
        || retention_changed
        || journal.checkpoint_due_after(node, stored.len())
    {
        journal.checkpoint(node)?;
    } else if let Some(ids) = ids {
        journal.append_entries(node, stored, ids)?;
    } else if !stored.is_empty() {
        journal.append(stored)?;
    }
    while let Some((channel, proof)) = node.take_lifecycle_candidate() {
        journal.record_lifecycle_receipt(node, &channel, &proof)?;
    }
    journal.maintain_history_purge(node);
    journal.compact_if_due();
    Ok(())
}

/// Datagrams on their way to the transport: at most `limit` sends in
/// flight, each bounded by [`SEND_TIMEOUT`]. The rest wait in order. Delivery
/// stays at most once; the sync exchange repairs what is lost.
pub struct Outbox<Packet = Datagram> {
    sends: JoinSet<()>,
    pending: VecDeque<Packet>,
    limit: usize,
}

impl<Packet> Outbox<Packet> {
    /// An outbox with at most `limit` sends in flight. A zero limit permits one.
    pub fn new(limit: usize) -> Self {
        Self {
            sends: JoinSet::new(),
            pending: VecDeque::new(),
            limit: limit.max(1),
        }
    }

    /// Queues `datagrams` and starts as many sends as the limit allows.
    /// `send` makes the future that sends one datagram.
    pub fn send<F, S>(&mut self, datagrams: impl IntoIterator<Item = Packet>, send: S)
    where
        S: FnMut(Packet) -> F,
        F: Future<Output = ()> + Send + 'static,
    {
        self.pending.extend(datagrams);
        self.pump(send);
    }

    /// Reaps finished sends and starts waiting datagrams up to the limit.
    pub fn pump<F, S>(&mut self, mut send: S)
    where
        S: FnMut(Packet) -> F,
        F: Future<Output = ()> + Send + 'static,
    {
        while self.sends.try_join_next().is_some() {}
        while self.sends.len() < self.limit {
            let Some(datagram) = self.pending.pop_front() else {
                break;
            };
            let sending = send(datagram);
            self.sends.spawn(async move {
                let _ = tokio::time::timeout(SEND_TIMEOUT, sending).await;
            });
        }
    }

    /// Whether datagrams wait for a free place.
    pub fn is_waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Completes when a send in flight finishes. Waits forever when none is
    /// in flight.
    pub async fn finished(&mut self) {
        if self.sends.join_next().await.is_none() {
            std::future::pending::<()>().await;
        }
    }

    /// Drops the datagrams that wait.
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

/// Datagrams on their way to the transport, queued per peer and class
/// (ADR 0086). Peers take turns, each with at most `bytes_per_peer` bytes
/// in flight, or one datagram, and `limit` sends in all. A peer's control
/// frames go first, then its live pushes, then bulk responses. A datagram
/// that waits [`SEND_TIMEOUT`] is dropped, and each send is bounded by it
/// again.
/// Delivery stays at most once; the sync exchange repairs what is lost.
pub struct PeerOutbox {
    sends: JoinSet<()>,
    queues: SendQueues<OutboundDatagram>,
    limit: usize,
    started: tokio::time::Instant,
    done: Arc<Notify>,
    ended: mpsc::Receiver<(PeerId, usize)>,
    ending: mpsc::Sender<(PeerId, usize)>,
}

/// Reports one send's peer and bytes when the send ends, finished, timed
/// out, panicked or aborted, before the outbox is woken, so the report is
/// always there when [`PeerOutbox::pump`] runs.
struct SendEnd {
    report: Option<(PeerId, usize)>,
    ending: mpsc::Sender<(PeerId, usize)>,
    done: Arc<Notify>,
}

impl Drop for SendEnd {
    fn drop(&mut self) {
        if let Some(report) = self.report.take() {
            let _ = self.ending.send(report);
        }
        self.done.notify_one();
    }
}

impl PeerOutbox {
    /// An outbox with at most `limit` sends in flight in all and
    /// `bytes_per_peer` bytes to one peer. A zero limit permits one send.
    pub fn new(limit: usize, bytes_per_peer: usize) -> Self {
        let (ending, ended) = mpsc::channel();
        Self {
            sends: JoinSet::new(),
            queues: SendQueues::new(
                bytes_per_peer,
                QUEUED_BYTES_PER_PEER,
                SEND_TIMEOUT.as_millis() as u64,
            ),
            limit: limit.max(1),
            started: tokio::time::Instant::now(),
            done: Arc::new(Notify::new()),
            ended,
            ending,
        }
    }

    fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Queues what the node produced together and starts the sends the
    /// limits allow. `send` makes the future that sends one datagram.
    pub fn send<F, S>(&mut self, datagrams: Vec<OutboundDatagram>, send: S)
    where
        S: FnMut(OutboundDatagram) -> F,
        F: Future<Output = ()> + Send + 'static,
    {
        let now = self.elapsed_ms();
        let dropped = self.queues.dropped();
        self.queues.push(
            datagrams.into_iter().map(|outbound| {
                (
                    outbound.datagram.to.clone(),
                    outbound.class,
                    outbound.datagram.bytes.len(),
                    outbound,
                )
            }),
            now,
        );
        let over = self.queues.dropped() - dropped;
        if over > 0 {
            tracing::debug!(
                dropped = over,
                "datagrams dropped over a peer's waiting bound"
            );
        }
        self.pump(send);
    }

    /// Reaps finished sends and starts waiting datagrams up to the limits.
    pub fn pump<F, S>(&mut self, mut send: S)
    where
        S: FnMut(OutboundDatagram) -> F,
        F: Future<Output = ()> + Send + 'static,
    {
        while self.sends.try_join_next().is_some() {}
        while let Ok((peer, bytes)) = self.ended.try_recv() {
            self.queues.completed(&peer, bytes);
        }
        let now = self.elapsed_ms();
        let dropped = self.queues.dropped();
        while self.sends.len() < self.limit {
            let Some(next) = self.queues.next(now) else {
                break;
            };
            let sending = send(next.packet);
            let end = SendEnd {
                report: Some((next.peer, next.bytes)),
                ending: self.ending.clone(),
                done: Arc::clone(&self.done),
            };
            self.sends.spawn(async move {
                let _end = end;
                let _ = tokio::time::timeout(SEND_TIMEOUT, sending).await;
            });
        }
        let expired = self.queues.dropped() - dropped;
        if expired > 0 {
            tracing::debug!(dropped = expired, "datagrams expired while waiting");
        }
    }

    /// Whether datagrams wait for a free place.
    pub fn is_waiting(&self) -> bool {
        self.queues.waiting() > 0
    }

    /// Whether responses wait to be sent to `peer`. Pass it to
    /// [`Node::set_bulk_waiting`] before the node handles a datagram from
    /// `peer`.
    pub fn bulk_waiting(&self, peer: &PeerId) -> bool {
        self.queues.bulk_waiting(peer)
    }

    /// Whether sends are in flight or datagrams wait.
    pub fn is_busy(&self) -> bool {
        !self.sends.is_empty() || self.is_waiting()
    }

    /// Peers whose responses have all left the queue since the last call.
    /// Pass each to [`Node::responses_sent`].
    pub fn take_drained(&mut self) -> Vec<PeerId> {
        let drained = self.queues.take_drained();
        for peer in &drained {
            tracing::debug!(peer = %peer.short(), "responses drained");
        }
        drained
    }

    /// Signalled each time a send ends, so the caller can call
    /// [`PeerOutbox::pump`] without holding the outbox while it waits.
    pub fn completions(&self) -> Arc<Notify> {
        Arc::clone(&self.done)
    }

    /// Datagrams dropped so far: over a peer's bound, or expired.
    pub fn dropped(&self) -> u64 {
        self.queues.dropped()
    }

    /// Drops the datagrams that wait.
    pub fn clear(&mut self) {
        self.queues.clear();
    }
}
