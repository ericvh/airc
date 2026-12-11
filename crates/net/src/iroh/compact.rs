//! A separate authenticated connection for compact capability exchanges.

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Weak};
use std::task::Poll;
use std::time::{Duration, Instant};

use ::iroh::endpoint::{Connection, SendStream};
use ::iroh::{EndpointAddr, EndpointId, TransportAddr};
use airc_crypto::{KeyFingerprint, PublicKey};
use airc_proto::compact::{ExchangeReply, ExchangeRequest};
use airc_proto::limits::MAX_COMPACT_EXCHANGE_BYTES;
use airc_proto::{decode_strict, encode};
use n0_future::{StreamExt, stream};
use tokio::sync::{Notify, mpsc, oneshot};

use super::rate::RateBudget;
use super::{Error, PeerAddr, PeerId, Shared, Transport, endpoint_id, peer_auth, relay_url, tls};

pub(super) const ALPN: &[u8] = b"airc/compact/1";
const TIMEOUT: Duration = Duration::from_secs(12);
const MAX_ACTIVE: usize = 24;
const MAX_UNKNOWN: usize = 16;
const MAX_PER_ENDPOINT: usize = 2;
const PROOFS_PER_SECOND: [usize; 2] = [32, 16];
const PROOFS_PER_ENDPOINT_PER_SECOND: usize = 4;
const REQUESTS_PER_SECOND: [usize; 2] = [24, 12];
const REQUESTS_PER_ENDPOINT_PER_SECOND: usize = 3;
const READY: u8 = 1;
const PARALLEL_PATHS: usize = 2;
const ALTERNATE_PATH_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_DISCOVERED_PATHS: usize = 16;

type PinSet = HashMap<EndpointId, BTreeSet<KeyFingerprint>>;

#[derive(Default)]
pub(super) struct State {
    incoming: Option<mpsc::Sender<IncomingCompact>>,
    active: HashMap<u64, Gate>,
    next_session: u64,
    operator: PinSet,
    owners: PinSet,
    fingerprint_peers: BTreeSet<EndpointId>,
    proofs: RateBudget<EndpointId>,
    requests: RateBudget<EndpointId>,
}

impl State {
    pub(super) fn has_pin(&self, peer: &EndpointId) -> bool {
        self.operator.contains_key(peer) || self.owners.contains_key(peer)
    }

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
        let known = connection.is_none() || configured || state.has_pin(&peer);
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

    fn dispatch(
        &self,
        key: KeyFingerprint,
        needs_pin: bool,
        incoming: &mpsc::Sender<IncomingCompact>,
        request: IncomingCompact,
    ) -> Result<(), Error> {
        let state = self.shared.compact.lock().expect("lock");
        if !self.allowed(&state, key, needs_pin) {
            return Err(Error::PeerAuthUnpinned);
        }
        incoming
            .try_send(request)
            .map_err(|_| Error::CompactExchange)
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

/// A reply verified on its compact exchange connection.
pub struct CompactResponse {
    /// The issuer's response.
    pub reply: ExchangeReply,
    /// The successful tentative path, if the exchange needed one.
    pub route: Option<PeerAddr>,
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
            let (reply, response) = oneshot::channel();
            session.dispatch(
                fingerprint,
                self.require_peer_auth,
                &incoming,
                IncomingCompact {
                    request,
                    connection: connection.clone(),
                    reply,
                },
            )?;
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

    /// Route hints to include when issuing a compact token.
    /// A live default relay needs no hint. Custom relays and direct paths
    /// carry their current addresses.
    pub fn compact_addr(&self) -> PeerAddr {
        let mut address = self.addr();
        if !address.relays.is_empty() {
            address.direct.clear();
            if self.relays == super::Relays::Public {
                address.relays.clear();
            }
        }
        address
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
        let (_, exchange) = self.prepare_compact_exchange(addr, expected, expires_ms, request);
        async move { exchange.await.map(|response| response.reply) }
    }

    /// Prepares an exchange and returns a handle to close its exact gate.
    /// A refused preparation has no gate and returns the refusal when polled.
    /// A successful exchange also returns the tentative path it authenticated, if any.
    pub fn prepare_compact_exchange<'transport>(
        &'transport self,
        addr: &PeerAddr,
        expected: KeyFingerprint,
        expires_ms: u64,
        request: ExchangeRequest,
    ) -> (
        Option<CompactCancellation>,
        impl Future<Output = Result<CompactResponse, Error>> + use<'transport>,
    ) {
        let pending = (|| {
            if expired(expires_ms) {
                return Err(Error::CompactExchange);
            }
            let (route, configured) = self.compact_route(addr)?;
            let session = Session::begin(&self.shared, route.id, None)?;
            Ok((route, configured, session))
        })();
        let cancellation = pending
            .as_ref()
            .ok()
            .map(|(_, _, session)| session.cancellation());
        let exchange = async move {
            let (route, configured, session) = pending?;
            if expired(expires_ms) {
                return Err(Error::CompactExchange);
            }
            let run = tokio::time::timeout(TIMEOUT, async {
                let (connection, path) = if configured {
                    let connection = self
                        .shared
                        .endpoint
                        .connect(route, ALPN)
                        .await
                        .map_err(|_| Error::CompactExchange)?;
                    (connection, None)
                } else {
                    let (connection, path) = self.connect_tentative(route).await?;
                    (connection, Some(path))
                };
                session.attach(&connection)?;
                let reply = self
                    .exchange_on(&session, &connection, expected, expires_ms, request)
                    .await?;
                if tracing::enabled!(tracing::Level::TRACE) {
                    let stats = connection.stats();
                    tracing::trace!(
                        tx_bytes = stats.udp_tx.bytes,
                        tx_datagrams = stats.udp_tx.datagrams,
                        rx_bytes = stats.udp_rx.bytes,
                        rx_datagrams = stats.udp_rx.datagrams,
                        "compact exchange connection traffic"
                    );
                }
                Ok(CompactResponse { reply, route: path })
            });
            tokio::select! {
                biased;
                () = session.ended.notified() => Err(Error::PeerAuthUnpinned),
                result = run => result.map_err(|_| Error::CompactExchange)?,
            }
        };
        (cancellation, exchange)
    }

    fn compact_route(&self, addr: &PeerAddr) -> Result<(EndpointAddr, bool), Error> {
        addr.validate()?;
        let endpoint = endpoint_id(&addr.peer)?;
        if let Some(known) = self.shared.addresses.lock().expect("lock").route(&endpoint) {
            return Ok((known, true));
        }
        if addr.relays.is_empty()
            && addr.direct.is_empty()
            && self.relay_map.is_empty()
            && !self
                .shared
                .endpoint
                .address_lookup()
                .is_ok_and(|lookup| !lookup.is_empty())
        {
            return Err(Error::CompactRoute);
        }
        if addr
            .relays
            .iter()
            .any(|url| !relay_url(url).is_ok_and(|url| self.relay_map.contains(&url)))
            || addr
                .direct
                .iter()
                .any(|socket| !(self.direct && self.loopback && socket.ip().is_loopback()))
        {
            return Err(Error::CompactRoute);
        }
        Ok((addr.to_iroh()?, false))
    }

    async fn connect_tentative(
        &self,
        mut route: EndpointAddr,
    ) -> Result<(Connection, PeerAddr), Error> {
        if route.addrs.is_empty() {
            route.addrs.extend(
                self.relay_map
                    .urls::<Vec<_>>()
                    .into_iter()
                    .map(TransportAddr::Relay),
            );
        }
        let lookup = self.lookup_addresses(route.id);
        let mut looking = lookup.is_some();
        let mut lookup = pin!(stream::iter(lookup).flatten());
        let mut discovery_left = MAX_DISCOVERED_PATHS;
        let mut candidates: VecDeque<_> = route.addrs.iter().cloned().collect();
        let timeout = if looking || candidates.len() > 1 {
            ALTERNATE_PATH_TIMEOUT
        } else {
            TIMEOUT
        };
        let mut dials = tokio::task::JoinSet::new();
        loop {
            while dials.len() < PARALLEL_PATHS {
                let Some(candidate) = candidates.pop_front() else {
                    break;
                };
                let endpoint = self.shared.endpoint.clone();
                let peer = route.id;
                dials.spawn(async move {
                    let connection = tokio::time::timeout(
                        timeout,
                        endpoint.connect_fixed_path(peer, candidate.clone(), ALPN),
                    )
                    .await
                    .ok()?
                    .ok()?;
                    let path = PeerAddr::from_iroh(&EndpointAddr::from_parts(peer, [candidate]));
                    Some((connection, path))
                });
            }
            tokio::select! {
                result = lookup.next(), if looking => {
                    if let Some(discovered) = result {
                        let before = candidates.len();
                        candidates.extend(discovered.addrs.into_iter().filter(|candidate| {
                            self.allows_discovered_path(candidate) && route.addrs.insert(candidate.clone())
                        }).take(discovery_left));
                        discovery_left -= candidates.len() - before;
                        looking = discovery_left > 0;
                    } else {
                        looking = false;
                    }
                }
                result = dials.join_next(), if !dials.is_empty() => {
                    if let Some(Ok(Some(connected))) = result {
                        return Ok(connected);
                    }
                }
                else => return Err(Error::CompactExchange),
            }
        }
    }

    fn allows_discovered_path(&self, addr: &TransportAddr) -> bool {
        match addr {
            TransportAddr::Relay(url) => self.relay_map.contains(url),
            TransportAddr::Ip(addr) => {
                self.direct && (!self.loopback || addr.ip().is_loopback()) && super::usable(addr)
            }
            _ => false,
        }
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
