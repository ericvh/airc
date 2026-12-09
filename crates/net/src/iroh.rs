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
//! A connection on [`ALPN`] begins with peer authentication: each end
//! proves possession of a peer authentication key of suite `0x0003`, bound
//! to the connection's TLS exporter (see `peer_auth`). A connection on
//! [`ALPN_V1`], the only protocol of earlier builds, gives no proof.
//!
//! The endpoint key is outside the suite system (see `docs/crypto.md`).
//! By default, a peer is reachable by an address handed to
//! [`Transport::add_peer`] or by replying on a connection the peer opened.
//! Local address advertisements and DNS lookups are configurable.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ::iroh::endpoint::{ConnectOptions, Connection, RecvStream, SendStream, presets};
use ::iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use airc_crypto::suites::Hybrid;
use airc_crypto::{OsEntropy, PublicKey, Registry, Suite};
use tokio::sync::{mpsc, watch};

use crate::{Config, Contact, Datagram, Limits, PeerAddr, PeerId, Relays};

mod addresses;
mod admission;
mod discovery;
mod lookup;
mod pacing;
mod peer_auth;
mod tls;

use addresses::{AddressBook, endpoint_id, peer_id, relay_url, usable};
use admission::{Admission, Admitted, Live};
use pacing::ReadPacer;

/// Protocol identifier of connections that begin with peer authentication.
/// A dialer offers it and [`ALPN_V1`]; an acceptor selects it when offered.
pub const ALPN: &[u8] = b"airc/2";

/// Protocol identifier of connections without peer authentication, the
/// only one earlier builds offer and accept.
pub const ALPN_V1: &[u8] = b"airc/1";

pub use crate::MAX_DATAGRAM_BYTES;

/// Received datagrams buffered before the receiving side stops reading from
/// its connections.
const INBOX: usize = 256;

/// Streams a peer may have open towards this endpoint on one connection.
const MAX_STREAMS: u32 = 16;

/// Longest time one datagram may take to arrive once its stream is open.
const STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// Longest time a dial waits for the QUIC handshake.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest time from a connection's admission to the peer's verified proof.
pub const PEER_AUTH_TIMEOUT: Duration = peer_auth::TIMEOUT;

/// Longest time a dial takes before the connection is used or closed:
/// [`CONNECT_TIMEOUT`] and [`PEER_AUTH_TIMEOUT`]. A caller that bounds
/// [`Transport::send`] allows at least this much and the time to write.
pub const ADMISSION_TIMEOUT: Duration = CONNECT_TIMEOUT.saturating_add(PEER_AUTH_TIMEOUT);

/// Transport failure.
#[derive(Clone, Debug, thiserror::Error)]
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
    /// The peer QUIC handshake did not establish the required hybrid key exchange group.
    #[error("peer QUIC requires X25519MLKEM768")]
    HybridRequired,
    /// Peer authentication is required and the connection negotiated
    /// `airc/1`, which carries no proof.
    #[error("peer authentication is required and the peer gives no proof")]
    PeerAuthAbsent,
    /// Peer authentication is required and the peer's proof failed.
    #[error("peer authentication failed: {0}")]
    PeerAuthFailed(String),
    /// Peer authentication is required and no pin names the verified key
    /// for the peer's endpoint.
    #[error("no pin names the peer authentication key of the endpoint")]
    PeerAuthUnpinned,
    /// The peer authentication key is not a signing key of suite `0x0003`.
    #[error("the peer authentication key is not a suite 0x0003 signing key")]
    PeerAuthKey,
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

/// Peer authentication on one connection, as far as it went.
#[derive(Clone, Debug)]
enum Verdict {
    /// Proofs are being exchanged.
    Pending,
    /// The peer proved possession of this key.
    Verified(PublicKey),
    /// The connection negotiated `airc/1`.
    Absent,
    /// The peer's proof was refused, or none arrived in time.
    Failed(String),
}

/// The result of peer authentication on a connection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PeerAuth {
    /// The peer proved possession of a key that a pin names for its
    /// endpoint.
    Authenticated(PublicKey),
    /// The peer proved possession of a key that no pin names for its
    /// endpoint.
    Unpinned(PublicKey),
    /// The connection negotiated `airc/1`: the peer gives no proof.
    Absent,
    /// The peer's proof did not verify, or none arrived in time.
    Failed(String),
}

impl PeerAuth {
    /// The result's name in diagnostics: `authenticated`, `unpinned`,
    /// `absent`, or `failed`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Authenticated(_) => "authenticated",
            Self::Unpinned(_) => "unpinned",
            Self::Absent => "absent",
            Self::Failed(_) => "failed",
        }
    }
}

struct Shared {
    endpoint: Endpoint,
    require_hybrid: bool,
    require_peer_auth: bool,
    /// Whether this endpoint offers and accepts only `airc/1`, as earlier
    /// builds do. Tests only.
    v1_only: bool,
    registry: Registry,
    /// The key this endpoint signs its proofs with.
    peer_auth_key: Mutex<airc_crypto::SecretKey>,
    /// Peer authentication keys trusted for each endpoint.
    pins: Mutex<HashMap<EndpointId, BTreeSet<PublicKey>>>,
    /// Admitted connections by stable ID.
    admitted: Mutex<HashMap<usize, Arc<Admitted>>>,
    /// One admitted connection per peer, used for sending. Datagrams are
    /// received on every connection, including ones not listed here.
    connections: Mutex<HashMap<EndpointId, Arc<Admitted>>>,
    /// Dials in progress, by peer. Locked before `connections` when both
    /// are held.
    dialing: Mutex<HashMap<EndpointId, Dial>>,
    /// Addresses given by the application.
    addresses: Mutex<AddressBook>,
    inbox: mpsc::Sender<Datagram>,
    limits: Limits,
    share_known_peers: bool,
    live: Mutex<Live>,
    /// What this endpoint saw of each peer since it was bound.
    contacts: Mutex<HashMap<EndpointId, Contact>>,
}

/// When a contact changed: Unix milliseconds.
#[allow(
    clippy::disallowed_methods,
    reason = "the transport's clock; it depends on no crate with one"
)]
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

    /// Stops sending on `connection` if it is still the one held for
    /// `remote`; a newer connection is kept.
    fn forget(&self, remote: EndpointId, connection: &Connection) {
        let mut connections = self.connections.lock().expect("lock");
        if connections
            .get(&remote)
            .is_some_and(|held| held.connection.stable_id() == connection.stable_id())
        {
            connections.remove(&remote);
        }
    }

    /// Whether a pin names `key` for `remote`.
    fn pinned(&self, remote: &EndpointId, key: &PublicKey) -> bool {
        self.pins
            .lock()
            .expect("lock")
            .get(remote)
            .is_some_and(|keys| keys.contains(key))
    }

    /// The result of peer authentication for `verdict` on a connection
    /// with `remote`.
    fn judge(&self, remote: &EndpointId, verdict: &Verdict) -> Option<PeerAuth> {
        Some(match verdict {
            Verdict::Pending => return None,
            Verdict::Verified(key) => {
                if self.pinned(remote, key) {
                    PeerAuth::Authenticated(key.clone())
                } else {
                    PeerAuth::Unpinned(key.clone())
                }
            }
            Verdict::Absent => PeerAuth::Absent,
            Verdict::Failed(reason) => PeerAuth::Failed(reason.clone()),
        })
    }

    /// Whether required mode admits a connection with `remote` whose
    /// peer authentication ended in `verdict`.
    fn admissible(&self, remote: &EndpointId, verdict: &Verdict) -> Result<(), Error> {
        match self.judge(remote, verdict) {
            Some(PeerAuth::Authenticated(_)) => Ok(()),
            Some(PeerAuth::Unpinned(_)) => Err(Error::PeerAuthUnpinned),
            Some(PeerAuth::Absent) => Err(Error::PeerAuthAbsent),
            Some(PeerAuth::Failed(reason)) => Err(Error::PeerAuthFailed(reason)),
            None => Err(Error::PeerAuthFailed("no result".to_owned())),
        }
    }

    /// Closes `connection` for `error`, which required peer authentication
    /// refused.
    fn refuse(&self, connection: &Connection, error: Error) -> Error {
        tracing::debug!(peer = %connection.remote_id(), %error);
        connection.close(3u32.into(), error.to_string().as_bytes());
        self.failed(connection.remote_id(), &error);
        error
    }

    /// Exchanges proofs on the connection of `admitted` and records the
    /// verdict. `opened` is the dialer's peer authentication stream.
    /// Returns the verdict and whether this end gave its proof: an acceptor
    /// in required mode withholds it from a dialer whose verified key no
    /// pin names.
    fn authenticate(
        self: &Arc<Self>,
        admitted: Arc<Admitted>,
        opened: Option<(SendStream, RecvStream)>,
    ) -> impl Future<Output = (Verdict, bool)> + Send + 'static {
        let shared = Arc::clone(self);
        async move {
            let connection = &admitted.connection;
            let secret = shared.peer_auth_key.lock().expect("lock").clone();
            let local = shared.endpoint.id();
            let answered = AtomicBool::new(true);
            let exchange = async {
                match opened {
                    Some(streams) => {
                        peer_auth::dial(connection, streams, local, &secret, &shared.registry).await
                    }
                    None => {
                        // In required mode only a dialer whose verified key
                        // a pin names receives this endpoint's proof.
                        let remote = connection.remote_id();
                        let answers = |key: Option<&PublicKey>| {
                            let answers = !shared.require_peer_auth
                                || key.is_some_and(|key| shared.pinned(&remote, key));
                            answered.store(answers, Ordering::Relaxed);
                            answers
                        };
                        peer_auth::accept(connection, local, &secret, &shared.registry, answers)
                            .await
                    }
                }
            };
            let verdict = match tokio::time::timeout(peer_auth::TIMEOUT, exchange).await {
                Ok(Ok(key)) => Verdict::Verified(key),
                Ok(Err(reason)) => Verdict::Failed(reason),
                Err(_) => Verdict::Failed("no proof within 10 s".to_owned()),
            };
            tracing::debug!(peer = %connection.remote_id(), ?verdict, "peer authentication");
            admitted.set_verdict(verdict.clone());
            (verdict, answered.into_inner())
        }
    }

    /// Admits `connection` and reads datagrams from it until it closes. It
    /// becomes the one used for sending unless one exists.
    ///
    /// On `airc/2` the proofs are exchanged first. With required peer
    /// authentication, a connection on `airc/1`, a refused proof, or an
    /// unpinned key closes the connection before it is used for sending or
    /// any datagram is read from it. Otherwise datagrams pass during the
    /// exchange and the verdict is recorded.
    async fn adopt(self: &Arc<Self>, connection: Connection, outbound: bool) -> Result<(), Error> {
        if self.require_hybrid {
            tls::require_hybrid(&connection)?;
        }
        let remote = connection.remote_id();
        let v2 = !self.v1_only && connection.alpn() == ALPN;
        if self.require_peer_auth && !v2 {
            return Err(self.refuse(&connection, Error::PeerAuthAbsent));
        }
        let verdict = if v2 {
            Verdict::Pending
        } else {
            Verdict::Absent
        };
        let Some(admission) = self.admit(&connection, outbound, verdict) else {
            connection.close(1u32.into(), b"too many connections");
            return Err(Error::Connect("too many connections".to_owned()));
        };
        connection.set_max_concurrent_uni_streams(MAX_STREAMS.into());
        // The admission ends before the refusal closes the connection.
        let abandon = |admission: Admission, error: Error| {
            drop(admission);
            self.refuse(&connection, error)
        };
        let authentication = if v2 {
            // The dialer opens the peer authentication stream before
            // anything else can open a bidirectional stream.
            let opened = if outbound {
                match tokio::time::timeout(PEER_AUTH_TIMEOUT, connection.open_bi()).await {
                    Ok(Ok(streams)) => Some(streams),
                    Ok(Err(error)) => {
                        let reason = format!("stream failed: {error}");
                        return Err(abandon(admission, Error::PeerAuthFailed(reason)));
                    }
                    Err(_) => {
                        let reason = "no stream within 10 s".to_owned();
                        return Err(abandon(admission, Error::PeerAuthFailed(reason)));
                    }
                }
            } else {
                None
            };
            Some(self.authenticate(Arc::clone(&admission.entry), opened))
        } else {
            None
        };
        if self.require_peer_auth {
            let (verdict, answered) = authentication
                .expect("required mode admits airc/2 only")
                .await;
            // A pin added after the decision to withhold this end's proof
            // does not admit the connection: the dialer refuses it.
            let admitted = match verdict {
                Verdict::Verified(_) if !answered => Err(Error::PeerAuthUnpinned),
                _ => self.admissible(&remote, &verdict),
            };
            if let Err(error) = admitted {
                return Err(abandon(admission, error));
            }
            self.serve(admission, true);
            return Ok(());
        }
        match authentication {
            Some(authentication) if !outbound => {
                // The acceptor answers peer discovery once the first
                // bidirectional stream, the proof, is taken.
                self.serve(admission, false);
                let shared = Arc::clone(self);
                tokio::spawn(async move {
                    authentication.await;
                    shared.serve_discovery(connection);
                });
            }
            Some(authentication) => {
                self.serve(admission, true);
                tokio::spawn(authentication);
            }
            None => self.serve(admission, true),
        }
        Ok(())
    }

    /// Uses an admitted connection: for sending unless one is held for its
    /// peer, for peer discovery when `discovery`, and for reading datagrams
    /// until it closes, which ends the admission.
    fn serve(self: &Arc<Self>, admission: Admission, discovery: bool) {
        let connection = admission.entry.connection.clone();
        let remote = connection.remote_id();
        self.opened(remote);
        if discovery {
            self.serve_discovery(connection.clone());
        }
        self.connections
            .lock()
            .expect("lock")
            .entry(remote)
            .or_insert_with(|| Arc::clone(&admission.entry));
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
            drop(admission);
            shared.closed(remote);
        });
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

    /// The connection held for `addr`'s endpoint, else the result of a
    /// dial. Concurrent callers share one dial, so they take one place of
    /// [`Limits::max_connections_per_peer`].
    async fn dial(self: &Arc<Self>, addr: EndpointAddr) -> Result<Connection, Error> {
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

    async fn send_on(connection: &Connection, bytes: &[u8]) -> Result<(), Error> {
        let failed = |e: &dyn std::fmt::Display| Error::Send(e.to_string());
        let mut stream = connection.open_uni().await.map_err(|e| failed(&e))?;
        stream.write_all(bytes).await.map_err(|e| failed(&e))?;
        stream.finish().map_err(|e| failed(&e))
    }
}

/// The result of a dial in progress: `None` until it ends.
type Dial = watch::Receiver<Option<Result<Connection, Error>>>;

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

/// Information from a completed peer QUIC handshake.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PeerConnection {
    /// TLS key exchange group actually negotiated, if the TLS session
    /// reports it.
    pub key_exchange: Option<String>,
    /// The result of peer authentication; none while proofs are exchanged.
    pub peer_auth: Option<PeerAuth>,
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
        #[cfg(feature = "test-utils")]
        let v1_only = config.v1_only;
        #[cfg(not(feature = "test-utils"))]
        let v1_only = false;
        let peer_auth_key = match config.peer_auth {
            Some(secret) => secret,
            None => {
                Hybrid
                    .sig_keygen(&mut OsEntropy)
                    .map_err(|e| Error::Bind(e.to_string()))?
                    .0
            }
        };
        if peer_auth_key.suite != Hybrid::ID || Hybrid.sig_public(&peer_auth_key).is_err() {
            return Err(Error::PeerAuthKey);
        }
        // An acceptor selects the first of its protocols that the dialer
        // offers.
        let alpns = if v1_only {
            vec![ALPN_V1.to_vec()]
        } else {
            vec![ALPN.to_vec(), ALPN_V1.to_vec()]
        };
        let mut builder = Endpoint::builder(presets::Empty)
            .crypto_provider(tls::provider())
            .alpns(alpns)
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
            require_peer_auth: config.require_peer_auth && !v1_only,
            v1_only,
            registry: Registry::default(),
            peer_auth_key: Mutex::new(peer_auth_key),
            pins: Mutex::default(),
            admitted: Mutex::default(),
            connections: Mutex::default(),
            dialing: Mutex::default(),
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
                            let _ = shared.adopt(connection, false).await;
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
        endpoint_id(peer).map_or_else(|_| Contact::default(), |id| self.contact_of(&id))
    }

    /// The live connection used for sending to this peer.
    pub fn peer_connection(&self, peer: &PeerId) -> Option<PeerConnection> {
        self.connection_of(&endpoint_id(peer).ok()?)
    }

    /// [`Self::peer_connection`] and [`Self::contact`] of one peer, reading
    /// its endpoint ID once: reading one decompresses its key, which costs
    /// more than both lookups.
    pub fn peer_state(&self, peer: &PeerId) -> (Option<PeerConnection>, Contact) {
        match endpoint_id(peer) {
            Ok(id) => (self.connection_of(&id), self.contact_of(&id)),
            Err(_) => (None, Contact::default()),
        }
    }

    fn contact_of(&self, id: &EndpointId) -> Contact {
        let contacts = self.shared.contacts.lock().expect("lock");
        contacts.get(id).cloned().unwrap_or_default()
    }

    fn connection_of(&self, remote: &EndpointId) -> Option<PeerConnection> {
        let held = Arc::clone(self.shared.connections.lock().expect("lock").get(remote)?);
        if held.connection.close_reason().is_some() {
            return None;
        }
        Some(PeerConnection {
            key_exchange: tls::group(&held.connection).map(|group| format!("{group:?}")),
            peer_auth: self.shared.judge(remote, &held.verdict()),
        })
    }

    /// The verification key of this endpoint's peer authentication key.
    pub fn peer_auth_key(&self) -> PublicKey {
        let secret = self.shared.peer_auth_key.lock().expect("lock");
        Hybrid
            .sig_public(&secret)
            .expect("the key was checked when it was set")
    }

    /// Signs later proofs with `secret`, a signing key of suite `0x0003`.
    /// Connections already authenticated keep their result.
    pub fn set_peer_auth_key(&self, secret: airc_crypto::SecretKey) -> Result<(), Error> {
        if secret.suite != Hybrid::ID || Hybrid.sig_public(&secret).is_err() {
            return Err(Error::PeerAuthKey);
        }
        *self.shared.peer_auth_key.lock().expect("lock") = secret;
        Ok(())
    }

    /// Replaces the pins: the peer authentication keys trusted for each
    /// endpoint. With required peer authentication, a connection whose
    /// verified key no pin names any more is closed.
    pub fn set_pins(&self, pins: impl IntoIterator<Item = (PeerId, PublicKey)>) {
        let mut map: HashMap<EndpointId, BTreeSet<PublicKey>> = HashMap::new();
        for (peer, key) in pins {
            if let Ok(id) = endpoint_id(&peer) {
                map.entry(id).or_default().insert(key);
            }
        }
        *self.shared.pins.lock().expect("lock") = map;
        if !self.shared.require_peer_auth {
            return;
        }
        let refused: Vec<_> = self
            .shared
            .admitted
            .lock()
            .expect("lock")
            .values()
            .filter(|admitted| {
                let verdict = admitted.verdict();
                matches!(verdict, Verdict::Verified(_))
                    && self.shared.admissible(&admitted.remote, &verdict).is_err()
            })
            .map(|admitted| (admitted.remote, admitted.connection.clone()))
            .collect();
        for (remote, connection) in refused {
            self.shared.forget(remote, &connection);
            self.shared.refuse(&connection, Error::PeerAuthUnpinned);
        }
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
