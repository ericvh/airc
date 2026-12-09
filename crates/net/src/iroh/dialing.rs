//! Dialing: the connection used for sending to a peer, opened once for
//! concurrent callers and admitted before any of them uses it.

use std::sync::Arc;

use ::iroh::endpoint::{ConnectOptions, Connection};
use ::iroh::{EndpointAddr, EndpointId};
use tokio::sync::watch;

use super::{ALPN, ALPN_V1, CONNECT_TIMEOUT, Error, Shared};

/// The result of a dial: `None` until it ends.
type Outcome = watch::Receiver<Option<Result<Connection, Error>>>;

impl Shared {
    /// The connection held for `remote`, else the result of a dial to its
    /// route or, without one, to its endpoint ID alone.
    pub(super) async fn connection(
        self: &Arc<Self>,
        remote: EndpointId,
    ) -> Result<Connection, Error> {
        let addr = self
            .addresses
            .lock()
            .expect("lock")
            .route(&remote)
            .unwrap_or_else(|| EndpointAddr::new(remote));
        self.dial(addr).await
    }

    /// The connection held for `addr`'s endpoint, else the result of a
    /// dial. Concurrent callers with the same address share one dial, so
    /// they take one place of [`crate::Limits::max_connections_per_peer`].
    /// A caller with another address, such as a corrected route, starts its
    /// own dial and does not wait for the one in progress.
    pub(super) async fn dial(self: &Arc<Self>, addr: EndpointAddr) -> Result<Connection, Error> {
        let remote = addr.id;
        let mut result = {
            let mut dialing = self.dialing.lock().expect("lock");
            // Checked under the dial lock: a dial that ends meanwhile has
            // served its connection before it leaves `dialing`.
            if let Some(held) = self.connections.lock().expect("lock").get(&remote) {
                return Ok(held.connection.clone());
            }
            match dialing.get(&remote) {
                Some(dial) if dial.addr == addr => dial.result.clone(),
                _ => {
                    let (send, result) = watch::channel(None);
                    dialing.insert(
                        remote,
                        Dial {
                            addr: addr.clone(),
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
                        let entry = entry;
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
                    result
                }
            }
        };
        let ended = result.wait_for(Option::is_some).await;
        match ended.as_deref() {
            Ok(Some(connected)) => connected.clone(),
            _ => Err(Error::Connect("the dial ended without a result".to_owned())),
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
        }
    }
}
