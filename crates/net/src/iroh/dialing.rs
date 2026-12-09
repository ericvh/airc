//! Dialing: the connection used for sending to a peer, opened once for
//! concurrent callers and admitted before any of them uses it.

use std::sync::Arc;

use ::iroh::endpoint::{ConnectOptions, Connection};
use ::iroh::{EndpointAddr, EndpointId};
use tokio::sync::watch;

use super::{ALPN, ALPN_V1, CONNECT_TIMEOUT, Error, Shared};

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
    /// dial. Concurrent callers share one dial, so they take one place of
    /// [`crate::Limits::max_connections_per_peer`].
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
                Some(result) => result.clone(),
                None => {
                    let (send, result) = watch::channel(None);
                    dialing.insert(remote, result.clone());
                    // Admission runs in its own task: a caller that stops
                    // waiting leaves it to end, so the connection is either
                    // served or released and closed.
                    let shared = Arc::clone(self);
                    tokio::spawn(async move {
                        let dial = Dialing {
                            shared: Arc::clone(&shared),
                            remote,
                        };
                        let connected = async {
                            let connection = shared.connect(addr).await?;
                            shared.adopt(connection.clone(), true).await?;
                            Ok(connection)
                        }
                        .await;
                        if let Err(error) = &connected {
                            shared.failed(remote, error);
                        }
                        drop(dial);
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

/// The result of a dial in progress: `None` until it ends.
pub(super) type Dial = watch::Receiver<Option<Result<Connection, Error>>>;

/// A dial's entry in [`Shared::dialing`], removed when the dial ends or its
/// task stops.
struct Dialing {
    shared: Arc<Shared>,
    remote: EndpointId,
}

impl Drop for Dialing {
    fn drop(&mut self) {
        self.shared
            .dialing
            .lock()
            .expect("lock")
            .remove(&self.remote);
    }
}
