//! Dialing: the connection used for sending to a peer, opened once for
//! concurrent callers and admitted before any of them uses it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ::iroh::endpoint::{ConnectOptions, Connection};
use ::iroh::{EndpointAddr, EndpointId};
use tokio::sync::{mpsc, watch};

use crate::PeerId;

use super::{ALPN, ALPN_V1, CONNECT_TIMEOUT, Error, Shared};

/// The result of a dial: `None` until it ends.
type Outcome = watch::Receiver<Option<Result<Connection, Error>>>;

pub(super) enum DialState {
    Connected(Connection),
    Pending(Outcome),
}

/// One retry schedule per endpoint. Count actual dials, never the
/// datagrams waiting for the same handshake. Admission clears the schedule.
#[derive(Default)]
pub(super) struct Retry {
    started: Option<Instant>,
    delay_secs: u32,
    pub(super) pending: bool,
}

impl Retry {
    fn start(&mut self, at: Instant) {
        self.started = Some(at);
        self.delay_secs = self.delay_secs.saturating_mul(2).max(2);
        self.pending = true;
    }

    pub(super) fn due(&self, now: Instant, max_secs: u32) -> bool {
        !self.pending
            && self.started.is_none_or(|start| {
                now.saturating_duration_since(start)
                    >= Duration::from_secs(u64::from(self.delay_secs.min(max_secs)))
            })
    }
}

impl Shared {
    /// The connection held for `remote`, else the result of a dial to its
    /// route or, without one, to its endpoint ID alone.
    pub(super) async fn connection(
        self: &Arc<Self>,
        remote: EndpointId,
    ) -> Result<Connection, Error> {
        self.dial(self.route(remote)).await
    }

    pub(super) fn route(&self, remote: EndpointId) -> EndpointAddr {
        self.addresses
            .lock()
            .expect("lock")
            .route(&remote)
            .unwrap_or_else(|| EndpointAddr::new(remote))
    }

    /// The connection held for `addr`'s endpoint, else the result of a
    /// dial. Concurrent callers with the same address share one dial, so
    /// they take one place of [`crate::Limits::max_connections_per_peer`].
    /// A caller with another address, such as a corrected route, starts its
    /// own dial and does not wait for the one in progress.
    pub(super) async fn dial(self: &Arc<Self>, addr: EndpointAddr) -> Result<Connection, Error> {
        let mut result = match self.begin_dial(addr, None, Instant::now()) {
            DialState::Connected(connection) => return Ok(connection),
            DialState::Pending(result) => result,
        };
        let ended = result.wait_for(Option::is_some).await;
        match ended.as_deref() {
            Ok(Some(connected)) => connected.clone(),
            _ => Err(Error::Connect("the dial ended without a result".to_owned())),
        }
    }

    pub(super) fn begin_dial(
        self: &Arc<Self>,
        addr: EndpointAddr,
        ready: Option<&mpsc::Sender<PeerId>>,
        at: Instant,
    ) -> DialState {
        let remote = addr.id;

        let mut dialing = self.dialing.lock().expect("lock");
        // Checked under the dial lock: a dial that ends meanwhile has
        // served its connection before it leaves `dialing`.
        {
            let mut connections = self.connections.lock().expect("lock");
            if let Some(held) = connections.get(&remote) {
                if held.connection.close_reason().is_none() {
                    return DialState::Connected(held.connection.clone());
                }
                connections.remove(&remote);
            }
        }
        match dialing.get_mut(&remote) {
            Some(dial) if dial.addr == addr => {
                if let Some(ready) = ready {
                    dial.ready = Some(ready.clone());
                }
                DialState::Pending(dial.result.clone())
            }
            _ => {
                self.contacts
                    .lock()
                    .expect("lock")
                    .entry(*remote.as_bytes())
                    .or_default()
                    .retry
                    .start(at);
                let (send, result) = watch::channel(None);
                dialing.insert(
                    remote,
                    Dial {
                        addr: addr.clone(),
                        ready: ready.cloned(),
                        result: result.clone(),
                    },
                );
                // Built before the task starts: a task dropped before
                // its first poll still removes the entry.
                let entry = Dialing {
                    shared: Arc::clone(self),
                    result: result.clone(),
                    remote,
                };
                // Admission runs in its own task: a caller that stops
                // waiting leaves it to end, so the connection is either
                // served or released and closed. It runs in a task of
                // its own so that a panic is recorded as a failure.
                let shared = Arc::clone(self);
                tokio::spawn(async move {
                    let admission = tokio::spawn({
                        let shared = Arc::clone(&shared);
                        async move {
                            let connection = shared.connect(addr).await?;
                            shared.adopt(connection.clone(), true).await?;
                            Ok(connection)
                        }
                    });
                    let connected = admission
                        .await
                        .unwrap_or_else(|error| Err(Error::Connect(error.to_string())));
                    if let Err(error) = &connected {
                        shared.failed(remote, error);
                    }
                    drop(entry);
                    send.send_replace(Some(connected));
                });
                DialState::Pending(result)
            }
        }
    }

    /// Whether a dial to `remote` is in progress. Tests only.
    #[cfg(feature = "test-utils")]
    pub(super) fn is_dialing(&self, remote: &EndpointId) -> bool {
        self.dialing.lock().expect("lock").contains_key(remote)
    }

    /// Opens a QUIC connection offering `airc/2` and `airc/1`, within
    /// [`CONNECT_TIMEOUT`].
    async fn connect(&self, addr: EndpointAddr) -> Result<Connection, Error> {
        tokio::time::timeout(CONNECT_TIMEOUT, self.handshake(addr))
            .await
            .map_err(|_| Error::Connect("no handshake within 10 s".to_owned()))?
    }

    /// The QUIC handshake of [`Self::connect`].
    async fn handshake(&self, addr: EndpointAddr) -> Result<Connection, Error> {
        let failed = |error: &dyn std::fmt::Display| Error::Connect(error.to_string());
        if self.v1_only {
            return self
                .endpoint
                .connect(addr, ALPN_V1)
                .await
                .map_err(|e| failed(&e));
        }
        let options = ConnectOptions::new().with_additional_alpns(vec![ALPN_V1.to_vec()]);
        self.endpoint
            .connect_with_opts(addr, ALPN, options)
            .await
            .map_err(|e| failed(&e))?
            .await
            .map_err(|e| failed(&e))
    }
}

/// A dial in progress: the address it uses and its result.
pub(super) struct Dial {
    addr: EndpointAddr,
    // One notification per peer even if several operations need a sync.
    pub(super) ready: Option<mpsc::Sender<PeerId>>,
    result: Outcome,
}

/// A dial's entry in [`Shared::dialing`], removed when the dial ends or its
/// task stops, unless a dial to another address has replaced it.
struct Dialing {
    shared: Arc<Shared>,
    result: Outcome,
    remote: EndpointId,
}

impl Drop for Dialing {
    fn drop(&mut self) {
        let mut dialing = self.shared.dialing.lock().expect("lock");
        if dialing
            .get(&self.remote)
            .is_some_and(|dial| dial.result.same_channel(&self.result))
        {
            dialing.remove(&self.remote);
            if let Some(peer) = self
                .shared
                .contacts
                .lock()
                .expect("lock")
                .get_mut(self.remote.as_bytes())
            {
                peer.retry.pending = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_delay_per_dial_with_a_configurable_ceiling() {
        let start = Instant::now();
        let mut retry = Retry::default();
        assert!(retry.due(start, 60));
        for seconds in [2, 4, 8, 16, 32, 60, 60] {
            retry.start(start);
            let due = start + Duration::from_secs(seconds);
            assert!(!retry.due(due, 60));
            retry.pending = false;
            let before = due.checked_sub(Duration::from_millis(1)).unwrap();
            assert!(!retry.due(before, 60));
            assert!(retry.due(due, 60));
        }
        assert!(retry.due(start + Duration::from_secs(12), 12));
        assert!(!retry.due(start + Duration::from_secs(11), 12));
        for _ in 0..40 {
            retry.start(start);
            retry.pending = false;
        }
        assert!(!retry.due(start + Duration::from_secs(59), 60));
        assert!(retry.due(start + Duration::from_secs(60), 60));
    }
}
