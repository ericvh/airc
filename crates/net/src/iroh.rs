//! Transport over iroh.
//!
//! An endpoint is an Ed25519 key. Two endpoints reach each other over QUIC:
//! directly where a path exists, including one opened by hole punching, and
//! through a relay otherwise. The relay forwards packets that are encrypted
//! between the two endpoints.
//!
//! A [`Datagram`] is sent as one unidirectional stream. The sender of a
//! received datagram is the endpoint key the connection authenticated.
//! Delivery is at most once and unordered: a datagram is lost if the
//! connection fails while it is in transit, which the node's sync exchange
//! repairs.
//!
//! What an endpoint accepts is bounded by [`Limits`]: the number of
//! connections, and the rate at which each connection is read.
//!
//! The endpoint key is outside the suite system (see `docs/crypto.md`).
//! By default, a peer is reachable by an address handed to
//! [`Transport::add_peer`] or by replying on a connection the peer opened.
//! Local address advertisements and DNS lookups are configurable.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ::iroh::endpoint::{Connection, presets};
use ::iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey};
use tokio::sync::mpsc;

use crate::{Datagram, PeerId};

mod discovery;
mod tls;

/// Protocol identifier of the QUIC connections.
pub const ALPN: &[u8] = b"airc/1";

pub use crate::MAX_DATAGRAM_BYTES;

/// Received datagrams buffered before the receiving side stops reading from
/// its connections.
const INBOX: usize = 256;

/// Streams a peer may have open towards this endpoint on one connection.
const MAX_STREAMS: u32 = 16;

/// Longest time one datagram may take to arrive once its stream is open.
const STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// Open connections.
#[derive(Default)]
struct Live {
    per_peer: HashMap<EndpointId, usize>,
    /// Those accepted from endpoints the application did not name.
    unnamed: usize,
}

/// Bounds on what an endpoint accepts from others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// Connections held at once with endpoints that connected by
    /// themselves and were not given to [`Transport::add_peer`]. Further
    /// ones are closed. Connections this endpoint opens and connections
    /// with added peers do not count.
    pub max_connections: usize,
    /// Connections held at once with one endpoint.
    pub max_connections_per_peer: usize,
    /// Bytes read from one connection without delay.
    pub burst_bytes: u64,
    /// Sustained bytes per second read from one connection. Reading
    /// pauses when the allowance is used up, which slows the sender down.
    pub bytes_per_second: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: 256,
            max_connections_per_peer: 2,
            burst_bytes: 8 << 20,
            bytes_per_second: 1 << 20,
        }
    }
}

/// Transport failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The endpoint could not be created.
    #[error("bind: {0}")]
    Bind(String),
    /// A relay URL or socket address in the configuration is malformed.
    #[error("invalid address: {0}")]
    Address(String),
    /// The peer ID is not an endpoint key.
    #[error("peer ID is not an endpoint key")]
    PeerId,
    /// The datagram exceeds [`MAX_DATAGRAM_BYTES`].
    #[error("datagram too large")]
    TooLarge,
    /// The peer could not be reached.
    #[error("connect: {0}")]
    Connect(String),
    /// The peer QUIC handshake did not establish the required hybrid group.
    #[error("peer QUIC requires X25519MLKEM768")]
    HybridRequired,
    /// The connection failed while sending.
    #[error("send: {0}")]
    Send(String),
    /// The connected endpoint has peer sharing disabled.
    #[error("peer sharing is disabled at this endpoint")]
    SharingDisabled,
    /// Peer discovery did not complete.
    #[error("peer discovery did not complete")]
    Discovery,
    /// No enabled address lookup found a route to the endpoint.
    #[error("no address found for the endpoint")]
    NoAddress,
}

/// Which relays an endpoint uses.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Relays {
    /// No relay. The endpoint is reachable at its socket addresses only.
    Disabled,
    /// The public relays operated by the iroh project.
    #[default]
    Public,
    /// These relays, by URL.
    Custom(Vec<String>),
}

/// Endpoint configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Endpoint secret key. A fresh one is generated when absent, which
    /// gives the endpoint a new [`PeerId`].
    pub secret: Option<[u8; 32]>,
    /// Relays to be reachable through.
    pub relays: Relays,
    /// Whether to use IP paths. When false, all traffic goes through relays.
    pub direct: bool,
    /// Accept peer QUIC only when it negotiated X25519MLKEM768.
    pub require_hybrid: bool,
    /// Whether to share explicitly added direct peer addresses on request.
    pub share_known_peers: bool,
    /// Advertise and look up direct endpoints on the local network.
    pub discover_lan: bool,
    /// Use this DNS zone for iroh endpoint TXT lookups.
    pub dns_discovery: Option<String>,
    /// Bind IP sockets on `127.0.0.1` only. Endpoints on other machines
    /// reach this one through relays alone, and no socket listens on
    /// another interface.
    pub loopback: bool,
    /// Bounds on connections and inbound traffic.
    pub limits: Limits,
    /// Accept any TLS certificate from a relay. For tests against a relay
    /// with a self-signed certificate.
    #[cfg(feature = "test-utils")]
    pub insecure_relay_certificates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            secret: None,
            relays: Relays::default(),
            direct: true,
            require_hybrid: false,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
            loopback: false,
            limits: Limits::default(),
            #[cfg(feature = "test-utils")]
            insecure_relay_certificates: false,
        }
    }
}

/// How to reach an endpoint.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PeerAddr {
    /// The endpoint.
    pub peer: PeerId,
    /// Relays the endpoint listens on, by URL.
    pub relays: Vec<String>,
    /// Socket addresses the endpoint may be reachable at.
    pub direct: Vec<SocketAddr>,
}

impl PeerAddr {
    /// Checks the endpoint key, relay URLs, and advertised socket addresses.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(unusable) = self.direct.iter().find(|addr| !usable(addr)) {
            return Err(Error::Address(unusable.to_string()));
        }
        self.to_iroh().map(drop)
    }

    fn to_iroh(&self) -> Result<EndpointAddr, Error> {
        let mut addr = EndpointAddr::new(endpoint_id(&self.peer)?);
        for relay in &self.relays {
            addr = addr.with_relay_url(relay_url(relay)?);
        }
        for socket in &self.direct {
            addr = addr.with_ip_addr(*socket);
        }
        Ok(addr)
    }

    fn from_iroh(addr: &EndpointAddr) -> Self {
        Self {
            peer: peer_id(&addr.id),
            relays: addr.relay_urls().map(ToString::to_string).collect(),
            direct: addr.ip_addrs().copied().collect(),
        }
    }
}

fn usable(addr: &SocketAddr) -> bool {
    addr.port() != 0 && !addr.ip().is_unspecified() && !addr.ip().is_multicast()
}

fn relay_url(url: &str) -> Result<RelayUrl, Error> {
    url.parse().map_err(|_| Error::Address(url.to_owned()))
}

fn peer_id(id: &EndpointId) -> PeerId {
    PeerId(id.as_bytes().to_vec())
}

fn endpoint_id(peer: &PeerId) -> Result<EndpointId, Error> {
    let bytes: &[u8; 32] = peer.0.as_slice().try_into().map_err(|_| Error::PeerId)?;
    EndpointId::from_bytes(bytes).map_err(|_| Error::PeerId)
}

#[derive(Default)]
struct AddressBook {
    advertised: HashMap<EndpointId, EndpointAddr>,
    private: HashMap<EndpointId, EndpointAddr>,
}

impl AddressBook {
    fn contains(&self, peer: &EndpointId) -> bool {
        self.advertised.contains_key(peer) || self.private.contains_key(peer)
    }

    fn route(&self, peer: &EndpointId) -> Option<EndpointAddr> {
        match (self.advertised.get(peer), self.private.get(peer)) {
            (Some(public), Some(private)) => Some(EndpointAddr::from_parts(
                *peer,
                public.addrs.union(&private.addrs).cloned(),
            )),
            (Some(addr), None) | (None, Some(addr)) => Some(addr.clone()),
            (None, None) => None,
        }
    }
}

struct Shared {
    endpoint: Endpoint,
    require_hybrid: bool,
    /// One connection per peer, used for sending. Datagrams are received on
    /// every connection, including ones not listed here.
    connections: Mutex<HashMap<EndpointId, Connection>>,
    /// Addresses given by the application.
    addresses: Mutex<AddressBook>,
    inbox: mpsc::Sender<Datagram>,
    limits: Limits,
    share_known_peers: bool,
    live: Mutex<Live>,
    /// What this endpoint saw of each peer since it was bound.
    contacts: Mutex<HashMap<EndpointId, Contact>>,
}

/// What an endpoint saw of a peer since it was bound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    /// When a connection with the peer was last open, Unix milliseconds:
    /// when one opened or closed.
    pub connected_ms: Option<u64>,
    /// When the attempts to connect to the peer began failing, Unix
    /// milliseconds; none once a connection opens.
    pub failing_since_ms: Option<u64>,
    /// Why the last attempt to connect failed.
    pub failure: Option<String>,
}

impl Contact {
    fn clear_failure(&mut self) {
        self.failing_since_ms = None;
        self.failure = None;
    }
}

/// Paces reads from one connection with a byte allowance that refills
/// over time. Not reading is what slows a sender: its streams stay open
/// and it runs out of them.
struct ReadPacer {
    limits: Limits,
    allowance: u64,
    /// Refill earned since `refilled` and not yet a whole byte, in
    /// byte-nanoseconds per second: always below one billion.
    fraction: u128,
    refilled: Instant,
}

const NANOS_PER_SECOND: u128 = 1_000_000_000;

impl ReadPacer {
    fn new(limits: Limits, now: Instant) -> Self {
        Self {
            limits,
            allowance: limits.burst_bytes,
            fraction: 0,
            refilled: now,
        }
    }

    /// Counts `size` bytes read at `now`; the pause owed before the next
    /// read, if the allowance does not cover them.
    fn after(&mut self, size: u64, now: Instant) -> Option<Duration> {
        let rate = u128::from(self.limits.bytes_per_second);
        let elapsed = now.saturating_duration_since(self.refilled).as_nanos();
        self.refilled = self.refilled.max(now);
        let earned = elapsed.saturating_mul(rate).saturating_add(self.fraction);
        let regained = u64::try_from(earned / NANOS_PER_SECOND).unwrap_or(u64::MAX);
        self.fraction = earned % NANOS_PER_SECOND;
        self.allowance = self.allowance.saturating_add(regained);
        if self.allowance >= self.limits.burst_bytes {
            self.allowance = self.limits.burst_bytes;
            self.fraction = 0;
        }
        if self.allowance < size && rate > 0 {
            // The pause earns the missing bytes; what it earns beyond them
            // stays in `fraction`.
            let owed = u128::from(size - self.allowance) * NANOS_PER_SECOND - self.fraction;
            let wait = owed.div_ceil(rate);
            self.fraction = wait * rate - owed;
            self.allowance = 0;
            let wait = Duration::from_nanos(u64::try_from(wait).unwrap_or(u64::MAX));
            self.refilled = now + wait;
            Some(wait)
        } else {
            self.allowance = self.allowance.saturating_sub(size);
            None
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

impl Shared {
    fn opened(&self, remote: EndpointId) {
        let mut contacts = self.contacts.lock().expect("lock");
        let contact = contacts.entry(remote).or_default();
        contact.connected_ms = Some(now_ms());
        contact.clear_failure();
    }

    fn closed(&self, remote: EndpointId) {
        let mut contacts = self.contacts.lock().expect("lock");
        contacts.entry(remote).or_default().connected_ms = Some(now_ms());
    }

    fn failed(&self, remote: EndpointId, error: &Error) {
        let mut contacts = self.contacts.lock().expect("lock");
        let contact = contacts.entry(remote).or_default();
        contact.failing_since_ms.get_or_insert_with(now_ms);
        contact.failure = Some(error.to_string());
    }

    /// Counts a new connection with `remote`. `None` if a limit is
    /// reached; else whether it counts against the bound on connections
    /// with endpoints the application did not name.
    ///
    /// A connection this endpoint opened, and one with an endpoint given
    /// an application address book, is bounded per endpoint only. Unknown
    /// endpoints can therefore not take the places of chosen peers.
    fn admit(&self, remote: EndpointId, outbound: bool) -> Option<bool> {
        let named = outbound || self.addresses.lock().expect("lock").contains(&remote);
        let mut live = self.live.lock().expect("lock");
        let held = live.per_peer.get(&remote).copied().unwrap_or(0);
        if held >= self.limits.max_connections_per_peer
            || (!named && live.unnamed >= self.limits.max_connections)
        {
            return None;
        }
        live.per_peer.insert(remote, held + 1);
        if !named {
            live.unnamed += 1;
        }
        Some(!named)
    }

    fn release(&self, remote: EndpointId, connection: &Connection, unnamed: bool) {
        {
            let mut live = self.live.lock().expect("lock");
            match live.per_peer.get_mut(&remote) {
                Some(held) if *held > 1 => *held -= 1,
                _ => {
                    live.per_peer.remove(&remote);
                }
            }
            if unnamed {
                live.unnamed = live.unnamed.saturating_sub(1);
            }
        }
        self.forget(remote, connection);
    }

    /// Stops sending on `connection` if it is still the one held for
    /// `remote`; a newer connection is kept.
    fn forget(&self, remote: EndpointId, connection: &Connection) {
        let mut connections = self.connections.lock().expect("lock");
        if connections
            .get(&remote)
            .is_some_and(|held| held.stable_id() == connection.stable_id())
        {
            connections.remove(&remote);
        }
    }

    /// Makes `connection` the one used for sending unless one exists, and
    /// reads datagrams from it until it closes.
    fn adopt(self: &Arc<Self>, connection: Connection, outbound: bool) -> Result<(), Error> {
        if self.require_hybrid {
            tls::require_hybrid(&connection)?;
        }
        let remote = connection.remote_id();
        let Some(unnamed) = self.admit(remote, outbound) else {
            connection.close(1u32.into(), b"too many connections");
            return Err(Error::Connect("too many connections".to_owned()));
        };
        connection.set_max_concurrent_uni_streams(MAX_STREAMS.into());
        self.opened(remote);
        self.serve_discovery(connection.clone());
        self.connections
            .lock()
            .expect("lock")
            .entry(remote)
            .or_insert_with(|| connection.clone());
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let from = peer_id(&remote);
            let to = peer_id(&shared.endpoint.id());
            let mut pacer = ReadPacer::new(shared.limits, Instant::now());
            while let Ok(mut stream) = connection.accept_uni().await {
                // An oversized, stalled, or interrupted stream is dropped.
                let read = stream.read_to_end(MAX_DATAGRAM_BYTES);
                let Ok(Ok(bytes)) = tokio::time::timeout(STREAM_TIMEOUT, read).await else {
                    continue;
                };
                let size = bytes.len() as u64;
                let datagram = Datagram {
                    from: from.clone(),
                    to: to.clone(),
                    bytes,
                };
                if shared.inbox.send(datagram).await.is_err() {
                    break;
                }
                if let Some(wait) = pacer.after(size, Instant::now()) {
                    tokio::time::sleep(wait).await;
                }
            }
            shared.release(remote, &connection, unnamed);
            shared.closed(remote);
        });
        Ok(())
    }

    async fn connection(self: &Arc<Self>, remote: EndpointId) -> Result<Connection, Error> {
        let addr = self
            .addresses
            .lock()
            .expect("lock")
            .route(&remote)
            .unwrap_or_else(|| EndpointAddr::new(remote));
        self.dial(addr).await
    }

    async fn dial(self: &Arc<Self>, addr: EndpointAddr) -> Result<Connection, Error> {
        let remote = addr.id;
        if let Some(connection) = self.connections.lock().expect("lock").get(&remote) {
            return Ok(connection.clone());
        }
        let connected = match self.endpoint.connect(addr, ALPN).await {
            Ok(connection) => self.adopt(connection.clone(), true).map(|()| connection),
            Err(error) => Err(Error::Connect(error.to_string())),
        };
        if let Err(error) = &connected {
            self.failed(remote, error);
        }
        connected
    }

    async fn send_on(connection: &Connection, bytes: &[u8]) -> Result<(), Error> {
        let failed = |e: &dyn std::fmt::Display| Error::Send(e.to_string());
        let mut stream = connection.open_uni().await.map_err(|e| failed(&e))?;
        stream.write_all(bytes).await.map_err(|e| failed(&e))?;
        stream.finish().map_err(|e| failed(&e))
    }
}

/// Information from a completed peer QUIC handshake.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PeerConnection {
    /// TLS group actually negotiated, if the TLS session reports it.
    pub key_exchange: Option<String>,
}

/// An iroh endpoint that sends and receives [`Datagram`]s.
pub struct Transport {
    shared: Arc<Shared>,
    inbox: tokio::sync::Mutex<mpsc::Receiver<Datagram>>,
    relayed: bool,
    direct: bool,
}

impl Transport {
    /// Creates the endpoint and starts accepting connections. Must be called
    /// inside a Tokio runtime.
    pub async fn bind(config: Config) -> Result<Self, Error> {
        let relay_mode = match &config.relays {
            Relays::Disabled => RelayMode::Disabled,
            Relays::Public => RelayMode::Default,
            Relays::Custom(urls) => RelayMode::custom(
                urls.iter()
                    .map(|url| relay_url(url))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
        };
        let mut builder = Endpoint::builder(presets::Empty)
            .crypto_provider(tls::provider())
            .alpns(vec![ALPN.to_vec()])
            .relay_mode(relay_mode);
        if config.direct && config.discover_lan {
            builder = builder.address_lookup(
                iroh_mdns_address_lookup::MdnsAddressLookup::builder()
                    .service_name("airc")
                    .addr_filter(::iroh::address_lookup::AddrFilter::ip_only()),
            );
        }
        if let Some(domain) = config.dns_discovery {
            builder =
                builder.address_lookup(::iroh::address_lookup::DnsAddressLookup::builder(domain));
        }
        if let Some(secret) = &config.secret {
            builder = builder.secret_key(SecretKey::from_bytes(secret));
        }
        if !config.direct {
            builder = builder.clear_ip_transports();
        } else if config.loopback {
            builder = builder
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .map_err(|e| Error::Bind(e.to_string()))?;
        }
        #[cfg(feature = "test-utils")]
        if config.insecure_relay_certificates {
            builder = builder.ca_tls_config(::iroh::tls::CaTlsConfig::insecure_skip_verify());
        }
        let endpoint = builder
            .bind()
            .await
            .map_err(|e| Error::Bind(e.to_string()))?;

        let (sender, receiver) = mpsc::channel(INBOX);
        let shared = Arc::new(Shared {
            endpoint: endpoint.clone(),
            require_hybrid: config.require_hybrid,
            connections: Mutex::default(),
            addresses: Mutex::default(),
            inbox: sender,
            limits: config.limits,
            share_known_peers: config.share_known_peers,
            live: Mutex::default(),
            contacts: Mutex::default(),
        });
        tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                while let Some(incoming) = endpoint.accept().await {
                    let shared = Arc::clone(&shared);
                    tokio::spawn(async move {
                        if let Ok(connection) = incoming.await {
                            let _ = shared.adopt(connection, false);
                        }
                    });
                }
            }
        });
        Ok(Self {
            shared,
            inbox: tokio::sync::Mutex::new(receiver),
            relayed: config.relays != Relays::Disabled,
            direct: config.direct,
        })
    }

    /// This endpoint's ID: its public key.
    pub fn peer_id(&self) -> PeerId {
        peer_id(&self.shared.endpoint.id())
    }

    /// Waits until the endpoint is connected to a relay, after which
    /// [`Transport::addr`] names that relay. Returns at once when relays are
    /// disabled. Does not return while no configured relay is reachable.
    pub async fn online(&self) {
        if self.relayed {
            self.shared.endpoint.online().await;
        }
    }

    /// How other endpoints can reach this one, as currently known.
    pub fn addr(&self) -> PeerAddr {
        PeerAddr::from_iroh(&self.shared.endpoint.addr())
    }

    /// Records how to reach a peer. Replaces an earlier address for it,
    /// and forgets earlier failures to connect: the next attempt uses it.
    pub fn add_peer(&self, addr: &PeerAddr) -> Result<(), Error> {
        let addr = addr.to_iroh()?;
        if let Some(contact) = self.shared.contacts.lock().expect("lock").get_mut(&addr.id) {
            contact.clear_failure();
        }
        self.shared
            .addresses
            .lock()
            .expect("lock")
            .advertised
            .insert(addr.id, addr);
        Ok(())
    }

    /// Adds a route for dialing that is withheld from peer discovery.
    pub fn add_private_peer(&self, addr: &PeerAddr) -> Result<(), Error> {
        let addr = addr.to_iroh()?;
        self.shared
            .addresses
            .lock()
            .expect("lock")
            .private
            .insert(addr.id, addr);
        Ok(())
    }

    /// All explicitly configured address hints for this endpoint.
    pub fn configured_address(&self, peer: &PeerId) -> Option<PeerAddr> {
        let id = endpoint_id(peer).ok()?;
        let addr = self.shared.addresses.lock().expect("lock").route(&id)?;
        Some(PeerAddr::from_iroh(&addr))
    }

    /// Whether this endpoint has a regular address eligible for discovery.
    pub fn has_public_address(&self, peer: &PeerId) -> bool {
        endpoint_id(peer).is_ok_and(|id| {
            self.shared
                .addresses
                .lock()
                .expect("lock")
                .advertised
                .contains_key(&id)
        })
    }

    /// Whether this endpoint was explicitly added by address.
    pub fn has_address(&self, peer: &PeerId) -> bool {
        endpoint_id(peer).is_ok_and(|id| self.shared.addresses.lock().expect("lock").contains(&id))
    }

    /// Endpoints with an open connection.
    pub fn connected(&self) -> Vec<PeerId> {
        let connections = self.shared.connections.lock().expect("lock");
        connections.keys().map(peer_id).collect()
    }

    /// What this endpoint saw of a peer since it was bound.
    pub fn contact(&self, peer: &PeerId) -> Contact {
        endpoint_id(peer)
            .ok()
            .and_then(|id| self.shared.contacts.lock().expect("lock").get(&id).cloned())
            .unwrap_or_default()
    }

    /// The live connection used for sending to this peer.
    pub fn peer_connection(&self, peer: &PeerId) -> Option<PeerConnection> {
        let remote = endpoint_id(peer).ok()?;
        let connection = self
            .shared
            .connections
            .lock()
            .expect("lock")
            .get(&remote)?
            .clone();
        if connection.close_reason().is_some() {
            return None;
        }
        Some(PeerConnection {
            key_exchange: tls::group(&connection).map(|group| format!("{group:?}")),
        })
    }

    /// Sends `bytes` to `to`, connecting first if needed. One further
    /// attempt is made on a new connection if the held one has failed.
    pub async fn send(&self, to: &PeerId, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_DATAGRAM_BYTES {
            return Err(Error::TooLarge);
        }
        let remote = endpoint_id(to)?;
        let connection = self.shared.connection(remote).await?;
        if Shared::send_on(&connection, bytes).await.is_ok() {
            return Ok(());
        }
        self.shared.forget(remote, &connection);
        let connection = self.shared.connection(remote).await?;
        Shared::send_on(&connection, bytes).await
    }

    /// The next received datagram. `None` after [`Transport::close`].
    pub async fn recv(&self) -> Option<Datagram> {
        self.inbox.lock().await.recv().await
    }

    /// Closes every connection and the endpoint, after flushing what was
    /// sent.
    pub async fn close(&self) {
        self.shared.endpoint.close().await;
        self.inbox.lock().await.close();
    }
}

/// A relay for tests.
#[cfg(feature = "test-utils")]
pub mod testing {
    /// A relay on the loopback interface with a self-signed certificate. It
    /// stops when dropped.
    pub struct Relay {
        /// URL for [`super::Relays::Custom`].
        pub url: String,
        _server: Box<dyn std::any::Any + Send>,
    }

    impl Relay {
        /// Starts the relay.
        pub async fn spawn() -> Self {
            let (_, url, server) = ::iroh::test_utils::run_relay_server()
                .await
                .expect("relay starts");
            Self {
                url: url.to_string(),
                _server: Box::new(server),
            }
        }
    }
}

#[cfg(test)]
mod pacing {
    use super::*;

    #[test]
    fn reads_beyond_the_burst_wait_for_the_refill() {
        let limits = Limits {
            burst_bytes: 1_000,
            bytes_per_second: 1_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        assert_eq!(pacer.after(600, start), None);
        // 400 bytes left: 200 more are owed, a fifth of a second.
        assert_eq!(pacer.after(600, start), Some(Duration::from_millis(200)));
        // Half a second after the pause, 500 bytes have come back.
        let later = start + Duration::from_millis(700);
        assert_eq!(pacer.after(500, later), None);
        assert_eq!(pacer.after(1, later), Some(Duration::from_millis(1)));
    }

    #[test]
    fn sub_millisecond_reads_sustain_the_configured_rate() {
        let limits = Limits {
            burst_bytes: 10_000,
            bytes_per_second: 1_000_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        let mut now = start;
        let mut read = 0u64;
        // 100-byte reads every 30 microseconds ask for 3.3 MB/s.
        while now < start + Duration::from_secs(10) {
            read += 100;
            now += pacer.after(100, now).unwrap_or_default() + Duration::from_micros(30);
        }
        let seconds = now.duration_since(start).as_secs_f64();
        let rate = (read - limits.burst_bytes) as f64 / seconds;
        assert!(
            (rate - 1_000_000.0).abs() < 1_000.0,
            "{rate} bytes per second"
        );
    }

    #[test]
    fn reads_slower_than_the_rate_never_wait() {
        let limits = Limits {
            burst_bytes: 1_000,
            bytes_per_second: 1_000_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        // 400 bytes every 500 microseconds: 800 kB/s, below the rate.
        for step in 1..10_000u32 {
            let now = start + Duration::from_micros(500) * step;
            assert_eq!(pacer.after(400, now), None, "read {step}");
        }
    }
}
