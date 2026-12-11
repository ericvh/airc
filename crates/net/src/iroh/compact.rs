//! A separate authenticated connection for compact capability exchanges.

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Weak};
use std::task::Poll;
use std::time::{Duration, Instant};

use ::iroh::EndpointId;
use ::iroh::endpoint::{Connection, SendStream};
use airc_crypto::{KeyFingerprint, PublicKey};
use airc_proto::compact::{ExchangeReply, ExchangeRequest};
use airc_proto::limits::MAX_COMPACT_EXCHANGE_BYTES;
use airc_proto::{decode_strict, encode};
use tokio::sync::{Notify, mpsc, oneshot};

use super::{Error, PeerAddr, PeerId, Shared, Transport, endpoint_id, peer_auth, relay_url, tls};

pub(super) const ALPN: &[u8] = b"airc/compact/1";
const TIMEOUT: Duration = Duration::from_secs(12);
const MAX_ACTIVE: usize = 24;
const MAX_UNKNOWN: usize = 16;
const MAX_PER_ENDPOINT: usize = 2;
const PROOFS_PER_SECOND: [u8; 2] = [32, 16];
const PROOFS_PER_ENDPOINT_PER_SECOND: u8 = 4;
const REQUESTS_PER_SECOND: [u8; 2] = [24, 12];
const REQUESTS_PER_ENDPOINT_PER_SECOND: u8 = 3;
const READY: u8 = 1;

type PinSet = HashMap<EndpointId, BTreeSet<KeyFingerprint>>;

#[derive(Default)]
pub(super) struct State {
    incoming: Option<mpsc::Sender<IncomingCompact>>,
    active: HashMap<u64, Gate>,
    next_session: u64,
    operator: PinSet,
    owners: PinSet,
    fingerprint_peers: BTreeSet<EndpointId>,
    proofs: RateBudget,
    requests: RateBudget,
}

impl State {
    pub(super) fn has_fingerprint(&self, peer: &EndpointId) -> bool {
        self.fingerprint_peers.contains(peer)
    }

    pub(super) fn matches_pin(&self, peer: &EndpointId, key: &PublicKey) -> Option<bool> {
        self.has_fingerprint(peer)
            .then(|| self.allows(*peer, KeyFingerprint::peer_auth(key), true))
    }

    pub(super) fn close_all(&mut self) {
        for gate in self.active.values_mut() {
            gate.invalidate();
        }
    }

    fn allows(&self, peer: EndpointId, actual: KeyFingerprint, needs_pin: bool) -> bool {
        let pins = [self.operator.get(&peer), self.owners.get(&peer)];
        (!needs_pin || pins.iter().any(Option::is_some))
            && pins
                .into_iter()
                .flatten()
                .all(|keys| keys.contains(&actual))
    }
}

#[derive(Default)]
struct RateBudget {
    window: Option<Instant>,
    attempts: [u8; 2],
    by_endpoint: HashMap<EndpointId, u8>,
}

impl RateBudget {
    fn take(
        &mut self,
        peer: EndpointId,
        known: bool,
        now: Instant,
        limit: [u8; 2],
        per_endpoint: u8,
    ) -> bool {
        if self
            .window
            .is_none_or(|start| now.saturating_duration_since(start) >= Duration::from_secs(1))
        {
            self.window = Some(now);
            self.attempts = [0; 2];
            self.by_endpoint.clear();
        }
        let class = usize::from(known);
        if self.attempts[class] >= limit[class] {
            return false;
        }
        let count = self.by_endpoint.entry(peer).or_default();
        if *count >= per_endpoint {
            return false;
        }
        *count += 1;
        self.attempts[class] += 1;
        true
    }
}

/// Holds a policy revision from the start of a dial through its response.
/// Invalidated work counts against the limits until its session drops.
struct Gate {
    peer: EndpointId,
    known: bool,
    valid: bool,
    ended: Arc<Notify>,
    connection: Option<Connection>,
}

impl Gate {
    fn invalidate(&mut self) {
        self.valid = false;
        self.ended.notify_one();
        if let Some(connection) = &self.connection {
            connection.close(1u32.into(), b"compact authorization ended");
        }
    }

    fn is_open(&self) -> bool {
        self.valid
            && self
                .connection
                .as_ref()
                .is_none_or(|connection| connection.close_reason().is_none())
    }
}

/// Closes the authorization gate for one outgoing compact exchange.
pub struct CompactCancellation {
    shared: Weak<Shared>,
    session: u64,
}

impl CompactCancellation {
    /// Prevents the exchange from starting or continuing an authorized write.
    pub fn cancel(&self) {
        if let Some(shared) = self.shared.upgrade()
            && let Some(gate) = shared
                .compact
                .lock()
                .expect("lock")
                .active
                .get_mut(&self.session)
        {
            gate.invalidate();
        }
    }
}

struct Session {
    shared: Arc<Shared>,
    id: u64,
    ended: Arc<Notify>,
}

impl Session {
    fn begin(
        shared: &Arc<Shared>,
        peer: EndpointId,
        connection: Option<Connection>,
    ) -> Result<Self, Error> {
        let configured = shared.addresses.lock().expect("lock").contains(&peer);
        let mut state = shared.compact.lock().expect("lock");
        let known = connection.is_none()
            || configured
            || state.operator.contains_key(&peer)
            || state.owners.contains_key(&peer);
        let active = state.active.values();
        if active.len() >= MAX_ACTIVE
            || active.clone().filter(|gate| gate.peer == peer).count() >= MAX_PER_ENDPOINT
            || !known && active.filter(|gate| !gate.known).count() >= MAX_UNKNOWN
            || !state.proofs.take(
                peer,
                known,
                Instant::now(),
                PROOFS_PER_SECOND,
                PROOFS_PER_ENDPOINT_PER_SECOND,
            )
        {
            return Err(Error::CompactExchange);
        }
        let id = state.next_session;
        state.next_session = id.wrapping_add(1);
        let ended = Arc::new(Notify::new());
        state.active.insert(
            id,
            Gate {
                peer,
                known,
                valid: true,
                ended: Arc::clone(&ended),
                connection,
            },
        );
        Ok(Self {
            shared: Arc::clone(shared),
            id,
            ended,
        })
    }

    fn cancellation(&self) -> CompactCancellation {
        CompactCancellation {
            shared: Arc::downgrade(&self.shared),
            session: self.id,
        }
    }

    fn attach(&self, connection: &Connection) -> Result<(), Error> {
        let mut state = self.shared.compact.lock().expect("lock");
        let gate = state.active.get_mut(&self.id).expect("active session");
        gate.connection = Some(connection.clone());
        if !gate.is_open() {
            return Err(Error::PeerAuthUnpinned);
        }
        Ok(())
    }

    fn allowed(&self, state: &State, key: KeyFingerprint, needs_pin: bool) -> bool {
        let gate = &state.active[&self.id];
        gate.is_open() && state.allows(gate.peer, key, needs_pin)
    }

    fn allows(&self, key: KeyFingerprint, needs_pin: bool) -> bool {
        self.allowed(&self.shared.compact.lock().expect("lock"), key, needs_pin)
    }

    fn admit_request(&self, key: KeyFingerprint, needs_pin: bool) -> Result<(), Error> {
        let mut state = self.shared.compact.lock().expect("lock");
        if !self.allowed(&state, key, needs_pin) {
            return Err(Error::PeerAuthUnpinned);
        }
        let Gate { peer, known, .. } = state.active[&self.id];
        if !state.requests.take(
            peer,
            known,
            Instant::now(),
            REQUESTS_PER_SECOND,
            REQUESTS_PER_ENDPOINT_PER_SECOND,
        ) {
            return Err(Error::CompactExchange);
        }
        Ok(())
    }

    async fn write(
        &self,
        send: &mut SendStream,
        bytes: &[u8],
        key: KeyFingerprint,
        needs_pin: bool,
        expires_ms: Option<u64>,
    ) -> Result<(), Error> {
        let mut write = pin!(send.write_all(bytes));
        // A pending write can resume only under the same policy that began it.
        poll_fn(|context| {
            let state = self.shared.compact.lock().expect("lock");
            if !self.allowed(&state, key, needs_pin) {
                return Poll::Ready(Err(Error::PeerAuthUnpinned));
            }
            if expires_ms.is_some_and(expired) {
                return Poll::Ready(Err(Error::CompactExchange));
            }
            write
                .as_mut()
                .poll(context)
                .map_err(|_| Error::CompactExchange)
        })
        .await
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let gate = self
            .shared
            .compact
            .lock()
            .expect("lock")
            .active
            .remove(&self.id)
            .expect("active session");
        if let Some(connection) = gate.connection {
            connection.close(0u32.into(), b"compact exchange ended");
        }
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
            let session = Session::begin(self, connection.remote_id(), Some(connection.clone()))?;
            let (key, incoming) = {
                let state = self.compact.lock().expect("lock");
                let incoming = state.incoming.clone().ok_or(Error::CompactExchange)?;
                (
                    Arc::clone(&self.peer_auth_key.lock().expect("lock")),
                    incoming,
                )
            };
            let allowed = |key: Option<&PublicKey>| {
                key.is_some_and(|key| {
                    session.allows(KeyFingerprint::peer_auth(key), self.require_peer_auth)
                })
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
            let fingerprint = KeyFingerprint::peer_auth(&proven);
            // Charge an authenticated attempt before reading even its hello.
            session.admit_request(fingerprint, self.require_peer_auth)?;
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
            if !session.allows(fingerprint, self.require_peer_auth) {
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
            let bytes = encode(&response).map_err(|_| Error::CompactExchange)?;
            if bytes.len() > MAX_COMPACT_EXCHANGE_BYTES {
                return Err(Error::TooLarge);
            }
            session
                .write(&mut send, &bytes, fingerprint, self.require_peer_auth, None)
                .await?;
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
        let State {
            active,
            operator: previous_operator,
            owners: previous_owners,
            fingerprint_peers: previous_fingerprints,
            ..
        } = &mut *state;
        if operator != *previous_operator
            || owners != *previous_owners
            || fingerprint_peers != *previous_fingerprints
        {
            for gate in active.values_mut() {
                let peer = &gate.peer;
                if operator.get(peer) != previous_operator.get(peer)
                    || owners.get(peer) != previous_owners.get(peer)
                    || fingerprint_peers.contains(peer) != previous_fingerprints.contains(peer)
                {
                    gate.invalidate();
                }
            }
            *previous_operator = operator;
            *previous_owners = owners;
            *previous_fingerprints = fingerprint_peers;
            drop(state);
            self.enforce_current_pins();
        }
    }

    /// Runs one compact exchange on a newly authenticated hybrid connection.
    /// The address is tentative and is never added to the peer address book here.
    /// Binds authorization when called, before the returned future is polled.
    pub fn compact_exchange<'transport>(
        &'transport self,
        addr: &PeerAddr,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> impl Future<Output = Result<ExchangeReply, Error>> + use<'transport> {
        self.prepare_compact_exchange(addr, expected, expires_ms, request)
            .1
    }

    /// Prepares an exchange and returns a handle to close its exact gate.
    /// A refused preparation has no gate and returns the refusal when polled.
    pub fn prepare_compact_exchange<'transport>(
        &'transport self,
        addr: &PeerAddr,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> (
        Option<CompactCancellation>,
        impl Future<Output = Result<ExchangeReply, Error>> + use<'transport>,
    ) {
        let pending = (|| {
            if expired(expires_ms) {
                return Err(Error::CompactExchange);
            }
            let route = self.compact_route(addr)?;
            let session = Session::begin(&self.shared, route.id, None)?;
            Ok((route, session))
        })();
        let cancellation = pending
            .as_ref()
            .ok()
            .map(|(_, session)| session.cancellation());
        let exchange = async move {
            let (route, session) = pending?;
            if expired(expires_ms) {
                return Err(Error::CompactExchange);
            }
            let run = tokio::time::timeout(TIMEOUT, async {
                let connection = self
                    .shared
                    .endpoint
                    .connect(route, ALPN)
                    .await
                    .map_err(|_| Error::CompactExchange)?;
                session.attach(&connection)?;
                self.exchange_on(&session, &connection, expected, expires_ms, request)
                    .await
            });
            tokio::select! {
                biased;
                () = session.ended.notified() => Err(Error::PeerAuthUnpinned),
                result = run => result.map_err(|_| Error::CompactExchange)?,
            }
        };
        (cancellation, exchange)
    }

    fn compact_route(&self, addr: &PeerAddr) -> Result<::iroh::EndpointAddr, Error> {
        addr.validate()?;
        let endpoint = endpoint_id(&addr.peer)?;
        if let Some(known) = self.shared.addresses.lock().expect("lock").route(&endpoint) {
            return Ok(known);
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
        connection: &Connection,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> Result<ExchangeReply, Error> {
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
        if KeyFingerprint::peer_auth(&proven) != expected || !session.allows(expected, false) {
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
        if ready != [READY] {
            return Err(Error::CompactExchange);
        }
        session
            .write(&mut send, &bytes, expected, false, Some(expires_ms))
            .await?;
        send.finish().map_err(|_| Error::CompactExchange)?;
        let bytes = recv
            .read_to_end(MAX_COMPACT_EXCHANGE_BYTES)
            .await
            .map_err(|_| Error::CompactExchange)?;
        if !session.allows(expected, false) {
            return Err(Error::PeerAuthUnpinned);
        }
        if expired(expires_ms) {
            return Err(Error::CompactExchange);
        }
        decode_strict(&bytes).map_err(|_| Error::CompactExchange)
    }
}

fn expired(expires_ms: u64) -> bool {
    super::now_ms() >= expires_ms
}
