//! Admission of connections: the bounds of [`Limits`] on how many are held
//! at once, per endpoint and with endpoints the application did not name,
//! and the hold an admitted connection keeps until it ends.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use ::iroh::EndpointId;
use ::iroh::endpoint::Connection;
use airc_crypto::{KeyFingerprint, PublicKey};
use noq::rustls::NamedGroup;

use super::{Shared, Verdict, tls};
use crate::Limits;

/// A connection admitted by [`Shared::adopt`], with its peer and verdict.
pub(super) struct Admitted {
    pub(super) remote: EndpointId,
    pub(super) connection: Connection,
    pub(super) verdict: Arc<Mutex<Verdict>>,
    serving: AtomicBool,
    fingerprint: OnceLock<KeyFingerprint>,
    key_exchange: OnceLock<Option<NamedGroup>>,
}

impl Admitted {
    /// The TLS group is fixed for this connection. Reading the handshake
    /// data allocates, so inspect it only on the first status request.
    pub(super) fn key_exchange(&self) -> Option<String> {
        let group = self
            .key_exchange
            .get_or_init(|| tls::group(&self.connection))
            .as_ref()?;
        Some(
            group
                .as_str()
                .map_or_else(|| format!("{group:?}"), str::to_owned),
        )
    }

    /// Peer authentication on the connection, as far as it went.
    pub(super) fn verdict(&self) -> Verdict {
        self.verdict.lock().expect("lock").clone()
    }

    /// The key proven on this connection while it is still open.
    pub(super) fn proven_key(&self) -> Option<PublicKey> {
        if self.connection.close_reason().is_some() {
            return None;
        }
        self.verdict.lock().expect("lock").proven_key().cloned()
    }

    pub(super) fn mark_serving(&self) {
        self.serving.store(true, Ordering::Release);
    }

    pub(super) fn proves(
        &self,
        fingerprint: KeyFingerprint,
        allowed: impl FnOnce(&PublicKey) -> bool,
    ) -> bool {
        self.serving.load(Ordering::Acquire)
            && self.connection.close_reason().is_none()
            && self
                .verdict
                .lock()
                .expect("lock")
                .proven_key()
                .is_some_and(|key| {
                    *self
                        .fingerprint
                        .get_or_init(|| KeyFingerprint::peer_auth(key))
                        == fingerprint
                        && allowed(key)
                })
    }

    /// Records the end of peer authentication on the connection.
    pub(super) fn set_verdict(&self, verdict: Verdict) {
        *self.verdict.lock().expect("lock") = verdict;
    }
}

/// An admitted connection's hold on its endpoint: its entry among the
/// admitted connections, its place among the live ones, and, once served,
/// its place as the connection used for sending. Dropping it ends all
/// three, once.
pub(super) struct Admission {
    shared: Arc<Shared>,
    pub(super) entry: Arc<Admitted>,
    unnamed: bool,
}

impl Admission {
    /// Whether the connection is with an endpoint the application named:
    /// one it dialed or gave an address for.
    pub(super) fn named(&self) -> bool {
        !self.unnamed
    }
}

impl Shared {
    /// Admits `connection`, with `verdict` so far, within the bounds of
    /// [`Live::admit`]. `None` if a limit is reached.
    pub(super) fn admit(
        self: &Arc<Self>,
        connection: &Connection,
        outbound: bool,
        verdict: Verdict,
    ) -> Option<Admission> {
        let remote = connection.remote_id();
        let named = outbound || self.addresses.lock().expect("lock").contains(&remote);
        let unnamed = self
            .live
            .lock()
            .expect("lock")
            .admit(remote, named, &self.limits)?;
        let entry = Arc::new(Admitted {
            remote,
            connection: connection.clone(),
            verdict: Arc::new(Mutex::new(verdict)),
            serving: AtomicBool::new(false),
            fingerprint: OnceLock::new(),
            key_exchange: OnceLock::new(),
        });
        self.admitted
            .lock()
            .expect("lock")
            .insert(connection.stable_id(), Arc::clone(&entry));
        Some(Admission {
            shared: Arc::clone(self),
            entry,
            unnamed,
        })
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        let Admitted {
            remote, connection, ..
        } = &*self.entry;
        self.shared
            .admitted
            .lock()
            .expect("lock")
            .remove(&connection.stable_id());
        self.shared
            .live
            .lock()
            .expect("lock")
            .release(*remote, self.unnamed);
        self.shared.forget(*remote, connection);
    }
}

/// Open connections.
#[derive(Default)]
pub(super) struct Live {
    per_peer: HashMap<EndpointId, usize>,
    /// Those accepted from endpoints the application did not name.
    unnamed: usize,
}

impl Live {
    /// Counts a new connection with `remote`. `None` if a limit is
    /// reached; else whether it counts against the bound on connections
    /// with endpoints the application did not name.
    ///
    /// A connection this endpoint opened, and one with an endpoint in the
    /// application's address book, is `named` and bounded per endpoint
    /// only. Unknown endpoints can therefore not take the places of chosen
    /// peers.
    pub(super) fn admit(
        &mut self,
        remote: EndpointId,
        named: bool,
        limits: &Limits,
    ) -> Option<bool> {
        let held = self.per_peer.get(&remote).copied().unwrap_or(0);
        if held >= limits.max_connections_per_peer
            || (!named && self.unnamed >= limits.max_connections)
        {
            return None;
        }
        self.per_peer.insert(remote, held + 1);
        if !named {
            self.unnamed += 1;
        }
        Some(!named)
    }

    /// Uncounts a connection that [`Self::admit`] counted.
    pub(super) fn release(&mut self, remote: EndpointId, unnamed: bool) {
        match self.per_peer.get_mut(&remote) {
            Some(held) if *held > 1 => *held -= 1,
            _ => {
                self.per_peer.remove(&remote);
            }
        }
        if unnamed {
            self.unnamed = self.unnamed.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use airc_crypto::{OsEntropy, Suite, suites::Hybrid};
    use tokio::time::{sleep, timeout};

    use super::super::{ALPN, Config, Error, Relays, Transport, peer_auth};
    use super::*;

    async fn endpoint() -> Transport {
        Transport::bind(Config {
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn frames_require_fin_and_enforce_the_limit_across_chunks() {
        use crate::{Datagram, DatagramPermit, MAX_DATAGRAM_BYTES};

        timeout(Duration::from_secs(30), async {
            let (sender, receiver) = tokio::join!(endpoint(), endpoint());
            sender.add_peer(&receiver.addr()).unwrap();
            let mut frame = Datagram {
                from: sender.peer_id(),
                to: receiver.peer_id(),
                bytes: Default::default(),
            };
            let permit = DatagramPermit::default();
            sender.send_datagram(&frame, None, &permit).await.unwrap();
            assert_eq!(receiver.recv().await.unwrap(), frame);

            let held = sender.shared.selected(&frame.to).unwrap();
            let mut partial = held.connection.open_uni().await.unwrap();
            partial.write_all(b"partial").await.unwrap();
            assert!(
                timeout(Duration::from_millis(50), receiver.recv())
                    .await
                    .is_err()
            );
            partial.reset(0u32.into()).unwrap();

            let mut oversized = held.connection.open_uni().await.unwrap();
            oversized
                .write_all(&vec![8; MAX_DATAGRAM_BYTES + 1])
                .await
                .unwrap();
            let _ = oversized.finish();
            frame.bytes = vec![9; MAX_DATAGRAM_BYTES].into();
            sender.send_datagram(&frame, None, &permit).await.unwrap();
            assert_eq!(receiver.recv().await.unwrap(), frame);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn protected_sends_use_a_matching_serving_connection_and_respect_pins() {
        timeout(Duration::from_secs(10), async {
            let (holder, peer) = tokio::join!(endpoint(), endpoint());
            let endpoint = peer.peer_id();
            let old_key = peer.peer_auth_key();
            holder.add_peer(&peer.addr()).unwrap();
            holder.send(&endpoint, b"first connection").await.unwrap();
            assert_eq!(
                peer.recv().await.unwrap().bytes.as_ref(),
                b"first connection"
            );
            while holder.proven_peer_key(&endpoint).as_ref() != Some(&old_key) {
                sleep(Duration::from_millis(5)).await;
            }

            let (new_secret, new_key) = Hybrid.sig_keygen(&mut OsEntropy).unwrap();
            let fingerprint = KeyFingerprint::peer_auth(&new_key);
            let alternate = peer
                .shared
                .endpoint
                .connect(holder.addr().to_iroh().unwrap(), ALPN)
                .await
                .unwrap();
            let streams = alternate.open_bi().await.unwrap();
            peer_auth::dial(
                &alternate,
                streams,
                peer.shared.endpoint.id(),
                &new_secret,
                &peer.shared.registry,
            )
            .await
            .unwrap();
            while !holder
                .shared
                .admitted
                .lock()
                .unwrap()
                .values()
                .any(|held| held.proves(fingerprint, |_| true))
            {
                sleep(Duration::from_millis(5)).await;
            }
            assert_eq!(holder.proven_peer_key(&endpoint), Some(old_key.clone()));

            holder.set_pins([(endpoint.clone(), old_key)]);
            assert!(matches!(
                holder
                    .send_with_peer_proof(&endpoint, b"wrong pin", Some(fingerprint))
                    .await,
                Err(Error::PeerAuthUnpinned)
            ));

            holder.set_pins([(endpoint.clone(), new_key)]);
            let revoked = crate::DatagramPermit::default();
            revoked.revoke();
            let mut frame = crate::Datagram {
                from: holder.peer_id(),
                to: endpoint,
                bytes: crate::Bytes::from_static(b"revoked frame"),
            };
            holder
                .send_datagram(&frame, Some(fingerprint), &revoked)
                .await
                .unwrap();
            let valid = crate::DatagramPermit::default();
            frame.bytes = crate::Bytes::from_static(b"alternate connection");
            holder
                .send_datagram(&frame, Some(fingerprint), &valid)
                .await
                .unwrap();
            let bytes = alternate
                .accept_uni()
                .await
                .unwrap()
                .read_to_end(256)
                .await
                .unwrap();
            assert_eq!(bytes, b"alternate connection");
        })
        .await
        .unwrap();
    }
}
