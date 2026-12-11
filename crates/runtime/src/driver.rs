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
/// leave the journal; otherwise the entries are appended and a checkpoint is
/// written when due.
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
    if node.take_compaction_request() || retention_changed {
        journal.checkpoint(node)?;
    } else {
        journal.append(stored)?;
        journal.checkpoint_if_due(node)?;
    }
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
    /// An outbox with at most `limit` sends in flight.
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn datagram(n: u8) -> Datagram {
        Datagram {
            from: airc_net::PeerId(vec![]),
            to: airc_net::PeerId(vec![n]),
            bytes: vec![n],
        }
    }

    #[tokio::test]
    async fn datagrams_over_the_limit_wait_and_are_sent_in_order() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let sender = |datagram: Datagram| {
            let sent = Arc::clone(&sent);
            let gate = Arc::clone(&gate);
            async move {
                sent.lock().unwrap().push(datagram.bytes[0]);
                let _ = gate.acquire().await.map(|permit| permit.forget());
            }
        };
        let mut outbox = Outbox::new(2);
        outbox.send((0..5).map(datagram), sender);
        tokio::task::yield_now().await;
        assert_eq!(*sent.lock().unwrap(), [0, 1]);
        assert!(outbox.is_waiting());

        gate.add_permits(5);
        while outbox.is_waiting() {
            outbox.finished().await;
            outbox.pump(sender);
        }
        while !outbox.sends.is_empty() {
            outbox.finished().await;
        }
        assert_eq!(*sent.lock().unwrap(), [0, 1, 2, 3, 4]);
    }
}
