//! What every process that drives a node shares: the clock it passes, how
//! it records what the node stored, and how it sends what the node queued.
//! The daemon and the mailbox both use it.

use std::collections::VecDeque;
use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_net::Datagram;
use airc_node::{Node, Stored};
use tokio::task::JoinSet;

use airc_state as state;

use crate::journal::Journal;

/// Longest time one datagram may take to send: a dial's admission, at most
/// `airc_net::iroh::ADMISSION_TIMEOUT` (20 s), and 10 s to write it.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(30);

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
    let retention_changed = stored
        .iter()
        .any(|entry| matches!(entry, Stored::Retention { .. }));
    if node.take_compaction_request()
        || retention_changed
        || journal.checkpoint_due_after(node, stored.len())
    {
        journal.checkpoint(node)?;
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
