//! A separate authenticated connection for compact capability exchanges.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ::iroh::EndpointId;
use ::iroh::endpoint::Connection;
use airc_crypto::{KeyFingerprint, PublicKey};
use airc_proto::compact::{ExchangeReply, ExchangeRequest};
use airc_proto::limits::MAX_COMPACT_EXCHANGE_BYTES;
use airc_proto::{decode_strict, encode};
use tokio::sync::{mpsc, oneshot};

use super::{Error, PeerAddr, PeerId, Shared, Transport, endpoint_id, peer_auth, relay_url, tls};

pub(super) const ALPN: &[u8] = b"airc/compact/1";
const TIMEOUT: Duration = Duration::from_secs(12);
pub(super) const MAX_ACTIVE: usize = 24;
const MAX_UNKNOWN: usize = 16;
const MAX_PER_ENDPOINT: usize = 2;
const PROOFS_PER_SECOND: [u8; 2] = [32, 16];
const PROOFS_PER_ENDPOINT_PER_SECOND: u8 = 4;
const READY: u8 = 1;

type PinSet = HashMap<EndpointId, BTreeSet<KeyFingerprint>>;

#[derive(Default)]
pub(super) struct State {
    incoming: Option<mpsc::Sender<IncomingCompact>>,
    active: HashMap<usize, (Connection, bool)>,
    operator: PinSet,
    owners: PinSet,
    fingerprint_peers: BTreeSet<EndpointId>,
    proof_window: Option<Instant>,
    proof_attempts: [u8; 2],
    proofs_by_endpoint: HashMap<EndpointId, u8>,
}

impl State {
    pub(super) fn has_fingerprint(&self, peer: &EndpointId) -> bool {
        self.fingerprint_peers.contains(peer)
    }

    pub(super) fn matches_pin(&self, peer: &EndpointId, key: &PublicKey) -> Option<bool> {
        self.has_fingerprint(peer)
            .then(|| self.allows(*peer, key, true))
    }
    pub(super) fn close_all(&mut self) {
        for (connection, _) in self.active.values() {
            connection.close(1u32.into(), b"compact pin policy changed");
        }
    }

    fn allows(&self, peer: EndpointId, key: &PublicKey, needs_pin: bool) -> bool {
        let actual = KeyFingerprint::peer_auth(key);
        let pins = [self.operator.get(&peer), self.owners.get(&peer)];
        (!needs_pin || pins.iter().any(Option::is_some))
            && pins
                .into_iter()
                .flatten()
                .all(|keys| keys.contains(&actual))
    }

    fn admit_proof(&mut self, peer: EndpointId, known: bool, now: Instant) -> bool {
        if self
            .proof_window
            .is_none_or(|start| now.duration_since(start) >= Duration::from_secs(1))
        {
            self.proof_window = Some(now);
            self.proof_attempts = [0; 2];
            self.proofs_by_endpoint.clear();
        }
        let class = usize::from(known);
        if self.proof_attempts[class] >= PROOFS_PER_SECOND[class] {
            return false;
        }
        let count = self.proofs_by_endpoint.entry(peer).or_default();
        if *count >= PROOFS_PER_ENDPOINT_PER_SECOND {
            return false;
        }
        *count += 1;
        self.proof_attempts[class] += 1;
        true
    }
}

struct Session {
    shared: Arc<Shared>,
    connection: Connection,
}

impl Session {
    fn new(shared: &Arc<Shared>, connection: Connection, outbound: bool) -> Result<Self, Error> {
        let peer = connection.remote_id();
        let mut state = shared.compact.lock().expect("lock");
        let known =
            outbound || state.operator.contains_key(&peer) || state.owners.contains_key(&peer);
        let active = state.active.values();
        if active.len() >= MAX_ACTIVE
            || active
                .clone()
                .filter(|(c, _)| c.remote_id() == peer)
                .count()
                >= MAX_PER_ENDPOINT
            || !known && active.filter(|(_, known)| !known).count() >= MAX_UNKNOWN
            || !state.admit_proof(peer, known, Instant::now())
        {
            connection.close(1u32.into(), b"compact connection limit");
            return Err(Error::CompactExchange);
        }
        state
            .active
            .insert(connection.stable_id(), (connection.clone(), known));
        Ok(Self {
            shared: Arc::clone(shared),
            connection,
        })
    }

    fn allows(&self, key: &PublicKey, needs_pin: bool) -> bool {
        self.connection.close_reason().is_none()
            && self.shared.compact.lock().expect("lock").allows(
                self.connection.remote_id(),
                key,
                needs_pin,
            )
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.connection
            .close(0u32.into(), b"compact exchange ended");
        self.shared
            .compact
            .lock()
            .expect("lock")
            .active
            .remove(&self.connection.stable_id());
    }
}

/// A request received on its authenticated hybrid connection.
pub struct IncomingCompact {
    /// The decoded request.
    pub request: ExchangeRequest,
    connection: Connection,
    reply: oneshot::Sender<ExchangeReply>,
}

impl IncomingCompact {
    /// Whether the connection holding this request can still accept a reply.
    pub fn is_open(&self) -> bool {
        self.connection.close_reason().is_none() && !self.reply.is_closed()
    }

    /// Returns the result on the originating connection.
    pub fn reply(self, reply: ExchangeReply) {
        let _ = self.reply.send(reply);
    }
}

impl Shared {
    pub(super) async fn serve_compact(self: &Arc<Self>, connection: Connection) {
        let result = tokio::time::timeout(TIMEOUT, async {
            tls::require_hybrid(&connection)?;
            let session = Session::new(self, connection.clone(), false)?;
            let (key, incoming) = {
                let state = self.compact.lock().expect("lock");
                let incoming = state.incoming.clone().ok_or(Error::CompactExchange)?;
                (
                    Arc::clone(&self.peer_auth_key.lock().expect("lock")),
                    incoming,
                )
            };
            let allowed = |key: Option<&PublicKey>| {
                key.is_some_and(|key| session.allows(key, self.require_peer_auth))
            };
            let proven = peer_auth::accept(
                &connection,
                self.endpoint.id(),
                &key.secret,
                &self.registry,
                allowed,
            )
            .await
            .map_err(Error::PeerAuthFailed)?;
            if !allowed(Some(&proven)) {
                return Err(Error::PeerAuthUnpinned);
            }
            let (mut send, mut recv) = connection
                .accept_bi()
                .await
                .map_err(|_| Error::CompactExchange)?;
            let mut hello = [0];
            recv.read_exact(&mut hello)
                .await
                .map_err(|_| Error::CompactExchange)?;
            if hello != [READY] {
                return Err(Error::CompactExchange);
            }
            send.write_all(&[READY])
                .await
                .map_err(|_| Error::CompactExchange)?;
            let bytes = recv
                .read_to_end(MAX_COMPACT_EXCHANGE_BYTES)
                .await
                .map_err(|_| Error::CompactExchange)?;
            let request = decode_strict(&bytes).map_err(|_| Error::CompactExchange)?;
            if !allowed(Some(&proven)) {
                return Err(Error::PeerAuthUnpinned);
            }
            let (reply, response) = oneshot::channel();
            incoming
                .try_send(IncomingCompact {
                    request,
                    connection: connection.clone(),
                    reply,
                })
                .map_err(|_| Error::CompactExchange)?;
            let response = response.await.map_err(|_| Error::CompactExchange)?;
            if !allowed(Some(&proven)) {
                return Err(Error::PeerAuthUnpinned);
            }
            let bytes = encode(&response).map_err(|_| Error::CompactExchange)?;
            if bytes.len() > MAX_COMPACT_EXCHANGE_BYTES {
                return Err(Error::TooLarge);
            }
            send.write_all(&bytes)
                .await
                .map_err(|_| Error::CompactExchange)?;
            send.finish().map_err(|_| Error::CompactExchange)?;
            let _ = send.stopped().await;
            Ok(())
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            connection.close(1u32.into(), b"compact exchange refused");
        }
    }
}

impl Transport {
    /// Enables incoming compact exchanges for the process's daemon driver.
    pub fn compact_requests(&self) -> mpsc::Receiver<IncomingCompact> {
        let (send, recv) = mpsc::channel(MAX_ACTIVE);
        self.shared.compact.lock().expect("lock").incoming = Some(send);
        recv
    }

    /// Closes current compact exchanges, for example after a journal failure.
    pub fn close_compact_exchanges(&self) {
        self.shared.compact.lock().expect("lock").close_all();
    }

    /// Applies explicit endpoint pin sources to compact operations.
    pub fn set_compact_pins(
        &self,
        operator: impl IntoIterator<Item = (PeerId, KeyFingerprint)>,
        owners: impl IntoIterator<Item = (PeerId, KeyFingerprint)>,
        fingerprints: impl IntoIterator<Item = (PeerId, KeyFingerprint)>,
    ) {
        fn pin_set(pins: impl IntoIterator<Item = (PeerId, KeyFingerprint)>) -> PinSet {
            let mut result = PinSet::new();
            for (peer, fingerprint) in pins {
                if let Ok(peer) = endpoint_id(&peer) {
                    result.entry(peer).or_default().insert(fingerprint);
                }
            }
            result
        }
        let mut operator = pin_set(operator);
        let owners = pin_set(owners);
        let fingerprints = pin_set(fingerprints);
        let fingerprint_peers: BTreeSet<_> = fingerprints.keys().copied().collect();
        operator.extend(fingerprints);
        let mut state = self.shared.compact.lock().expect("lock");
        if operator != state.operator
            || owners != state.owners
            || fingerprint_peers != state.fingerprint_peers
        {
            for (connection, _) in state.active.values() {
                let peer = connection.remote_id();
                if operator.get(&peer) != state.operator.get(&peer)
                    || owners.get(&peer) != state.owners.get(&peer)
                    || fingerprint_peers.contains(&peer) != state.fingerprint_peers.contains(&peer)
                {
                    connection.close(1u32.into(), b"compact pin policy changed");
                }
            }
            state.operator = operator;
            state.owners = owners;
            state.fingerprint_peers = fingerprint_peers;
            drop(state);
            self.enforce_current_pins();
        }
    }

    /// Runs one compact exchange on a newly authenticated hybrid connection.
    /// The address is tentative and is never added to the peer address book here.
    pub async fn compact_exchange(
        &self,
        addr: &PeerAddr,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> Result<ExchangeReply, Error> {
        let _dial = self
            .shared
            .compact_dials
            .try_acquire()
            .map_err(|_| Error::CompactExchange)?;
        let route = self.compact_route(addr)?;
        tokio::time::timeout(TIMEOUT, async {
            let connection = self
                .shared
                .endpoint
                .connect(route, ALPN)
                .await
                .map_err(|_| Error::CompactExchange)?;
            let session = Session::new(&self.shared, connection, true)?;
            self.exchange_on(&session, expected, expires_ms, request)
                .await
        })
        .await
        .map_err(|_| Error::CompactExchange)?
    }

    fn compact_route(&self, addr: &PeerAddr) -> Result<::iroh::EndpointAddr, Error> {
        addr.validate()?;
        let endpoint = endpoint_id(&addr.peer)?;
        if let Some(known) = self
            .shared
            .addresses
            .lock()
            .expect("lock")
            .advertised
            .get(&endpoint)
        {
            return Ok(known.clone());
        }
        if addr
            .relays
            .iter()
            .any(|url| !relay_url(url).is_ok_and(|url| self.relay_map.contains(&url)))
            || addr
                .direct
                .iter()
                .any(|socket| !(self.loopback && socket.ip().is_loopback()))
        {
            return Err(Error::CompactRoute);
        }
        addr.to_iroh()
    }

    async fn exchange_on(
        &self,
        session: &Session,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> Result<ExchangeReply, Error> {
        let connection = &session.connection;
        tls::require_hybrid(connection)?;
        let key = Arc::clone(&self.shared.peer_auth_key.lock().expect("lock"));
        let streams = connection
            .open_bi()
            .await
            .map_err(|_| Error::CompactExchange)?;
        let proven = peer_auth::dial(
            connection,
            streams,
            self.shared.endpoint.id(),
            &key.secret,
            &self.shared.registry,
        )
        .await
        .map_err(Error::PeerAuthFailed)?;
        let allowed =
            || KeyFingerprint::peer_auth(&proven) == expected && session.allows(&proven, false);
        if !allowed() {
            return Err(Error::PeerAuthUnpinned);
        }
        let (mut send, mut recv) = connection
            .open_bi()
            .await
            .map_err(|_| Error::CompactExchange)?;
        send.write_all(&[READY])
            .await
            .map_err(|_| Error::CompactExchange)?;
        let mut ready = [0];
        recv.read_exact(&mut ready)
            .await
            .map_err(|_| Error::CompactExchange)?;
        let bytes = encode(&request).map_err(|_| Error::CompactExchange)?;
        if bytes.len() > MAX_COMPACT_EXCHANGE_BYTES {
            return Err(Error::TooLarge);
        }
        if ready != [READY] || super::now_ms() >= expires_ms || !allowed() {
            return Err(Error::CompactExchange);
        }
        send.write_all(&bytes)
            .await
            .map_err(|_| Error::CompactExchange)?;
        send.finish().map_err(|_| Error::CompactExchange)?;
        let bytes = recv
            .read_to_end(MAX_COMPACT_EXCHANGE_BYTES)
            .await
            .map_err(|_| Error::CompactExchange)?;
        if !allowed() {
            return Err(Error::PeerAuthUnpinned);
        }
        decode_strict(&bytes).map_err(|_| Error::CompactExchange)
    }
}
