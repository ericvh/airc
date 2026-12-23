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
//! connections, the rate at which each connection is read, the bytes
//! taken from all connections, and the work reported for each endpoint.
//! Received datagrams are handed over in fair order across endpoints (see
//! `ingress`).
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

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ::iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use ::iroh::{Endpoint, EndpointAddr, EndpointId, RelayMap, RelayMode, SecretKey};
use airc_crypto::suites::Hybrid;
use airc_crypto::{KeyFingerprint, OsEntropy, PublicKey, Registry, Suite};

use crate::{Bytes, Config, Contact, Datagram, DatagramPermit, Limits, PeerAddr, PeerId, Relays};

mod addresses;
mod admission;
mod compact;
mod dialing;
mod discovery;
mod handshake;
mod ingress;
mod lookup;
mod pacing;
mod peer_auth;
mod rate;
mod tls;

use addresses::{AddressBook, endpoint_bytes, endpoint_id, peer_id, relay_url, usable};
use admission::{Admission, Admitted, Live};
pub use compact::{CompactCancellation, CompactResponse, IncomingCompact};
use dialing::Dial;
use handshake::Handshakes;
use ingress::Ingress;
use pacing::ReadPacer;

/// Protocol identifier of connections that begin with peer authentication.
/// A dialer offers it and [`ALPN_V1`]; an acceptor selects it when offered.
pub const ALPN: &[u8] = b"airc/2";

/// Protocol identifier of connections without peer authentication, the
/// only one earlier builds offer and accept.
pub const ALPN_V1: &[u8] = b"airc/1";

pub use crate::MAX_DATAGRAM_BYTES;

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

/// The endpoint ID of the endpoint key `secret`, as [`Transport::peer_id`]
/// reports it for an endpoint bound with that key.
pub fn endpoint_of(secret: &[u8; 32]) -> PeerId {
    peer_id(&SecretKey::from_bytes(secret).public())
}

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
    /// A route from a compact token requires explicit local configuration.
    #[error("the compact exchange route is not configured")]
    CompactRoute,
    /// A peer refused or could not complete the compact exchange protocol.
    #[error("the peer did not complete compact key sharing")]
    CompactExchange,
}

impl Error {
    /// Whether the peer could not establish the required authenticated connection.
    pub fn is_peer_authentication_failure(&self) -> bool {
        matches!(
            self,
            Self::PeerAuthAbsent
                | Self::PeerAuthUnpinned
                | Self::PeerAuthFailed(_)
                | Self::HybridRequired
        )
    }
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

impl Verdict {
    fn proven_key(&self) -> Option<&PublicKey> {
        match self {
            Self::Verified(key) => Some(key),
            Self::Pending | Self::Absent | Self::Failed(_) => None,
        }
    }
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
    /// The key proven on this connection, including a verified unpinned key.
    pub fn proven_key(&self) -> Option<&PublicKey> {
        match self {
            Self::Authenticated(key) | Self::Unpinned(key) => Some(key),
            Self::Absent | Self::Failed(_) => None,
        }
    }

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

#[derive(Default)]
struct PeerContact {
    info: Contact,
    retry: dialing::Retry,
}

impl PeerContact {
    fn clear_failure(&mut self) {
        self.info.clear_failure();
        self.retry = dialing::Retry::default();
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
    /// The key this endpoint signs its proofs with. Shared, not cloned,
    /// with each connection: a clone of a `SecretKey` decodes the key again
    /// at its first signature.
    peer_auth_key: Mutex<Arc<PeerAuthKey>>,
    /// Peer authentication keys trusted for each endpoint.
    pins: Mutex<HashMap<EndpointId, BTreeSet<PublicKey>>>,
    mailbox_pins: Mutex<HashMap<EndpointId, BTreeSet<PublicKey>>>,
    /// Admitted connections by stable ID.
    admitted: Mutex<HashMap<usize, Arc<Admitted>>>,
    /// One admitted connection per peer, used for sending. Datagrams are
    /// received on every connection, including ones not listed here.
    connections: Mutex<HashMap<EndpointId, Arc<Admitted>>>,
    /// Signalled when a connection in `connections` is replaced, so that a
    /// send waiting for acknowledgement on the old one can end.
    reselected: tokio::sync::Notify,
    /// The latest dial in progress to each peer. Locked before
    /// `connections` when both are held.
    dialing: Mutex<HashMap<EndpointId, Dial>>,
    /// Addresses given by the application.
    addresses: Mutex<AddressBook>,
    /// Datagrams read and not yet taken by [`Transport::recv`].
    ingress: Arc<Ingress>,
    handshakes: Arc<Handshakes>,
    limits: Limits,
    share_known_peers: bool,
    live: Mutex<Live>,
    /// What this endpoint saw of each peer since it was bound.
    // Raw keys allow scheduling checks without decompressing endpoint keys.
    contacts: Mutex<HashMap<[u8; 32], PeerContact>>,
    compact: Mutex<compact::State>,
    compact_proof_reads: tokio::sync::Semaphore,
}

/// A signing key of suite `0x0003` and its verification key.
struct PeerAuthKey {
    secret: airc_crypto::SecretKey,
    public: PublicKey,
}

impl PeerAuthKey {
    /// [`Error::PeerAuthKey`] unless `secret` is a signing key of suite
    /// `0x0003`.
    fn new(secret: airc_crypto::SecretKey) -> Result<Arc<Self>, Error> {
        if secret.suite != Hybrid::ID {
            return Err(Error::PeerAuthKey);
        }
        let public = Hybrid.sig_public(&secret).map_err(|_| Error::PeerAuthKey)?;
        Ok(Arc::new(Self { secret, public }))
    }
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

// A retry reuses the original bytes. Only QUIC takes a shared handle.
#[derive(Clone, Copy)]
enum Frame<'a> {
    Borrowed(&'a [u8]),
    Shared(&'a Bytes),
}

impl Frame<'_> {
    fn len(self) -> usize {
        match self {
            Self::Borrowed(bytes) => bytes.len(),
            Self::Shared(bytes) => bytes.len(),
        }
    }

    async fn write(self, stream: &mut SendStream) -> Result<(), Error> {
        match self {
            Self::Borrowed(bytes) => stream.write_all(bytes).await,
            Self::Shared(bytes) => stream.write_chunk(bytes.clone()).await,
        }
        .map_err(|e| Error::Send(e.to_string()))
    }
}

// The stream FIN delimits a frame, even if the first chunk fills the limit.
// Keep a single chunk in its original allocation. For fragmented frames
// compute the final size before copying the ordered chunks once.
async fn read_frame(stream: &mut RecvStream) -> Option<Bytes> {
    let Some(first) = stream.read_chunk(MAX_DATAGRAM_BYTES + 1).await.ok()? else {
        return Some(Bytes::new());
    };
    let mut remaining = MAX_DATAGRAM_BYTES.checked_sub(first.len())?;
    let Some(second) = stream.read_chunk(remaining + 1).await.ok()? else {
        return Some(first);
    };
    remaining = remaining.checked_sub(second.len())?;
    let mut chunks = Vec::with_capacity(4);
    chunks.extend([first, second]);
    while let Some(chunk) = stream.read_chunk(remaining + 1).await.ok()? {
        remaining = remaining.checked_sub(chunk.len())?;
        chunks.push(chunk);
    }
    let mut bytes = Vec::with_capacity(MAX_DATAGRAM_BYTES - remaining);
    for chunk in chunks {
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes.into())
}

impl Shared {
    /// Look up the selected connection without decoding the key or copying
    /// its routes. The dial path checks again under the dial lock on a miss.
    fn selected(&self, peer: &PeerId) -> Option<Arc<Admitted>> {
        let id = endpoint_bytes(peer).ok()?;
        self.connections
            .lock()
            .expect("lock")
            .get(id)
            .filter(|held| held.connection.close_reason().is_none())
            .cloned()
    }

    fn opened(&self, remote: EndpointId) {
        let mut contacts = self.contacts.lock().expect("lock");
        let contact = contacts.entry(*remote.as_bytes()).or_default();
        contact.info.connected_ms = Some(now_ms());
        contact.clear_failure();
    }

    fn closed(&self, remote: EndpointId) {
        let mut contacts = self.contacts.lock().expect("lock");
        contacts
            .entry(*remote.as_bytes())
            .or_default()
            .info
            .connected_ms = Some(now_ms());
    }

    fn failed(&self, remote: EndpointId, error: &Error) {
        let mut contacts = self.contacts.lock().expect("lock");
        let contact = &mut contacts.entry(*remote.as_bytes()).or_default().info;
        contact.failing_since_ms.get_or_insert_with(now_ms);
        contact.failure = Some(error.to_string());
        contact.authentication_failed = error.is_peer_authentication_failure();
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
        self.pin_match(remote, key).unwrap_or(false)
    }

    /// Whether the applicable pin source names this key, if one exists.
    fn pin_match(&self, remote: &EndpointId, key: &PublicKey) -> Option<bool> {
        self.explicit_pin_match(remote, key).or_else(|| {
            self.mailbox_pins
                .lock()
                .expect("lock")
                .get(remote)
                .map(|keys| keys.contains(key))
        })
    }

    fn explicit_pin_match(&self, remote: &EndpointId, key: &PublicKey) -> Option<bool> {
        let fingerprint = self.compact.lock().expect("lock").matches_pin(remote, key);
        fingerprint.or_else(|| {
            self.pins
                .lock()
                .expect("lock")
                .get(remote)
                .map(|keys| keys.contains(key))
        })
    }

    fn requires_peer_auth(&self, remote: &EndpointId) -> bool {
        self.require_peer_auth
            || self.mailbox_pins.lock().expect("lock").contains_key(remote)
            || self.compact.lock().expect("lock").has_fingerprint(remote)
    }

    /// The result of peer authentication for `verdict` on a connection
    /// with `remote`.
    fn judge(&self, remote: &EndpointId, verdict: Verdict) -> Option<PeerAuth> {
        Some(match verdict {
            Verdict::Pending => return None,
            Verdict::Verified(key) => {
                if self.pinned(remote, &key) {
                    PeerAuth::Authenticated(key)
                } else {
                    PeerAuth::Unpinned(key)
                }
            }
            Verdict::Absent => PeerAuth::Absent,
            Verdict::Failed(reason) => PeerAuth::Failed(reason),
        })
    }

    /// Whether required mode admits a connection with `remote` whose
    /// peer authentication ended in `verdict`.
    fn admissible(&self, remote: &EndpointId, verdict: Verdict) -> Result<(), Error> {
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
            let key = Arc::clone(&shared.peer_auth_key.lock().expect("lock"));
            let secret = &key.secret;
            let local = shared.endpoint.id();
            let answered = AtomicBool::new(true);
            let exchange = async {
                match opened {
                    Some(streams) => {
                        peer_auth::dial(connection, streams, local, secret, &shared.registry).await
                    }
                    None => {
                        // In required mode only a dialer whose verified key
                        // a pin names receives this endpoint's proof.
                        let remote = connection.remote_id();
                        let answers = |key: Option<&PublicKey>| {
                            let answers = !shared.requires_peer_auth(&remote)
                                || key.is_some_and(|key| shared.pinned(&remote, key));
                            answered.store(answers, Ordering::Relaxed);
                            answers
                        };
                        peer_auth::accept(connection, local, secret, &shared.registry, answers)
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
        if self.require_hybrid
            || self
                .compact
                .lock()
                .expect("lock")
                .has_fingerprint(&connection.remote_id())
        {
            tls::require_hybrid(&connection)?;
        }
        let remote = connection.remote_id();
        let v2 = !self.v1_only && connection.alpn() == ALPN;
        let require_peer_auth = self.requires_peer_auth(&remote);
        if require_peer_auth && !v2 {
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
        if require_peer_auth {
            let (verdict, answered) = authentication
                .expect("required mode admits airc/2 only")
                .await;
            // A pin added after the decision to withhold this end's proof
            // does not admit the connection: the dialer refuses it.
            let admitted = match verdict {
                Verdict::Verified(_) if !answered => Err(Error::PeerAuthUnpinned),
                _ => self.admissible(&remote, verdict),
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
        admission.entry.mark_serving();
        self.opened(remote);
        if discovery {
            self.serve_discovery(connection.clone());
        }
        self.connections
            .lock()
            .expect("lock")
            .entry(remote)
            .and_modify(|held| {
                if held.connection.close_reason().is_some() {
                    *held = Arc::clone(&admission.entry);
                    self.reselected.notify_waiters();
                }
            })
            .or_insert_with(|| Arc::clone(&admission.entry));
        // Publish only after admission and insertion. An incoming connection
        // can satisfy the request while our outgoing handshake is pending.
        let ready = self
            .dialing
            .lock()
            .expect("lock")
            .get_mut(&remote)
            .and_then(|dial| dial.ready.take());
        if let Some(ready) = ready {
            // A full queue is safe: periodic sync also sees the connection.
            let _ = ready.try_send(peer_id(&remote));
        }
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let from = peer_id(&remote);
            let to = peer_id(&shared.endpoint.id());
            let _flow = shared.ingress.open(&from, admission.named());
            let mut selected = false;
            let mut pacer = ReadPacer::new(shared.limits, Instant::now());
            while let Ok(mut stream) = connection.accept_uni().await {
                // An oversized, stalled, or interrupted stream is dropped.
                let read = read_frame(&mut stream);
                let Ok(Some(bytes)) = tokio::time::timeout(STREAM_TIMEOUT, read).await else {
                    continue;
                };
                // A restarted peer can open a fresh connection before the old
                // QUIC session times out. Prefer a live return path once it
                // proves the same peer key. Never displace a different proof.
                if !selected && let Some(key) = admission.entry.proven_key() {
                    let mut connections = shared.connections.lock().expect("lock");
                    if let Some(held) = connections.get_mut(&remote)
                        && held.proven_key().as_ref() == Some(&key)
                    {
                        *held = Arc::clone(&admission.entry);
                        selected = true;
                        shared.reselected.notify_waiters();
                    }
                }
                let size = bytes.len() as u64;
                let datagram = Datagram {
                    from: from.clone(),
                    to: to.clone(),
                    bytes,
                };
                let queued = ingress::Queued {
                    datagram,
                    verdict: Arc::clone(&admission.entry.verdict),
                };
                if shared.ingress.push(queued).await.is_err() {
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

    async fn send_on(
        &self,
        connection: &Connection,
        bytes: Frame<'_>,
        permit: Option<&DatagramPermit>,
    ) -> Result<(), Error> {
        let Some(permit) = permit else {
            return self.send_frame(connection, bytes, None).await;
        };
        tokio::select! {
            biased;
            () = permit.revoked() => Ok(()),
            sent = self.send_frame(connection, bytes, Some(permit)) => sent,
        }
    }

    /// Whether a connection other than `connection` is now held for its
    /// peer.
    fn replaced(&self, connection: &Connection) -> bool {
        self.connections
            .lock()
            .expect("lock")
            .get(&connection.remote_id())
            .is_some_and(|held| held.connection.stable_id() != connection.stable_id())
    }

    /// Waits until another connection is held for the peer of
    /// `connection`.
    async fn until_replaced(&self, connection: &Connection) {
        loop {
            let reselected = self.reselected.notified();
            if self.replaced(connection) {
                return;
            }
            reselected.await;
        }
    }

    async fn send_frame(
        &self,
        connection: &Connection,
        bytes: Frame<'_>,
        permit: Option<&DatagramPermit>,
    ) -> Result<(), Error> {
        let failed = |e: &dyn std::fmt::Display| Error::Send(e.to_string());
        let stream = connection.open_uni().await.map_err(|e| failed(&e))?;
        let mut pending = PendingDatagram(Some(stream));
        if permit.is_some_and(|permit| !permit.is_valid()) {
            return Ok(());
        }
        let stream = pending.0.as_mut().expect("open stream");
        if let Some(permit) = permit {
            let mut write = pin!(bytes.write(stream));
            // Each poll may admit bytes to QUIC. Serialize every admission
            // and the final completion with revocation.
            let written = poll_fn(|cx| {
                permit
                    .while_valid(|| write.as_mut().poll(cx))
                    .map_or(Poll::Ready(None), |poll| poll.map(Some))
            })
            .await;
            let Some(written) = written else {
                return Ok(());
            };
            written?;
        } else {
            bytes.write(stream).await?;
        }
        let mut finish = || -> Result<SendStream, Error> {
            let mut stream = pending.0.take().expect("open stream");
            stream.finish().map_err(|e| failed(&e))?;
            Ok(stream)
        };
        let stream = match permit {
            Some(permit) => match permit.while_valid(finish) {
                Some(finished) => finished?,
                None => return Ok(()),
            },
            None => finish()?,
        };
        // The send ends when the receiver has acknowledged every byte, so
        // that a driver's bytes in flight are on the link, not in QUIC's
        // buffers (ADR 0086). A stopped stream was refused and is not sent
        // again. A peer that moved to a newer connection does not
        // acknowledge on this one, which lives until its idle timeout, so
        // the send fails and a retry takes the newer connection.
        let acked = if self.replaced(connection) {
            stream.stopped().await
        } else {
            tokio::select! {
                acked = stream.stopped() => acked,
                () = self.until_replaced(connection) => {
                    return Err(Error::Send("the peer moved to a newer connection".to_owned()));
                }
            }
        };
        acked.map(|_| ()).map_err(|e| failed(&e))
    }
}

/// Resets an unfinished frame even if its send future is canceled. Iroh
/// otherwise finishes the stream when the send half is dropped.
struct PendingDatagram(Option<SendStream>);

impl Drop for PendingDatagram {
    fn drop(&mut self) {
        if let Some(stream) = self.0.as_mut() {
            let _ = stream.reset(0u8.into());
        }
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
    relays: Relays,
    direct: bool,
    loopback: bool,
    relay_map: RelayMap,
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
        let peer_auth_key = PeerAuthKey::new(match config.peer_auth {
            Some(secret) => secret,
            None => {
                Hybrid
                    .sig_keygen(&mut OsEntropy)
                    .map_err(|e| Error::Bind(e.to_string()))?
                    .0
            }
        })?;
        // An acceptor selects the first of its protocols that the dialer
        // offers.
        let alpns = if v1_only {
            vec![ALPN_V1.to_vec()]
        } else {
            vec![
                ALPN.to_vec(),
                ALPN_V1.to_vec(),
                compact::ALPN_LIFECYCLE.to_vec(),
                compact::ALPN.to_vec(),
            ]
        };
        let relay_map = relay_mode.relay_map();
        let mut builder = Endpoint::builder(presets::Empty)
            .crypto_provider(tls::provider())
            .alpns(alpns)
            .early_data(false)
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

        let shared = Arc::new(Shared {
            endpoint,
            require_hybrid: config.require_hybrid,
            require_peer_auth: config.require_peer_auth && !v1_only,
            v1_only,
            registry: Registry::default(),
            peer_auth_key: Mutex::new(peer_auth_key),
            pins: Mutex::default(),
            mailbox_pins: Mutex::default(),
            admitted: Mutex::default(),
            connections: Mutex::default(),
            reselected: tokio::sync::Notify::new(),
            dialing: Mutex::default(),
            addresses: Mutex::default(),
            ingress: Ingress::new(config.limits),
            handshakes: Arc::new(Handshakes::new(&config.limits)),
            limits: config.limits,
            share_known_peers: config.share_known_peers,
            live: Mutex::default(),
            contacts: Mutex::default(),
            compact: Mutex::default(),
            compact_proof_reads: tokio::sync::Semaphore::new(compact::MAX_PROOF_READS),
        });
        tokio::spawn(Arc::clone(&shared).accept());
        Ok(Self {
            shared,
            relays: config.relays,
            direct: config.direct,
            loopback: config.loopback,
            relay_map,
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
        if self.relays != Relays::Disabled {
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
        self.clear_peer_failure(&addr.id);
        self.shared
            .addresses
            .lock()
            .expect("lock")
            .add_advertised(addr);
        Ok(())
    }

    /// Returns true when a sync can be built immediately. Otherwise start
    /// a dial if due and notify the driver on admission. Use the scheduled
    /// round time for `at` so timer jitter cannot cost a whole retry round.
    pub fn connect_for_sync(
        &self,
        peer: &PeerId,
        at: Instant,
        max_secs: u32,
        ready: &tokio::sync::mpsc::Sender<PeerId>,
    ) -> bool {
        // A send can already be dialing. Register the notification on
        // that dial even when its next retry would not yet be due.
        if self
            .shared
            .contacts
            .lock()
            .expect("lock")
            .get(peer.0.as_slice())
            .is_some_and(|contact| !contact.retry.pending && !contact.retry.due(at, max_secs))
        {
            return false;
        }
        if self.shared.selected(peer).is_some() {
            return true;
        }
        let Ok(remote) = endpoint_id(peer) else {
            return false;
        };
        matches!(
            self.shared
                .begin_dial(self.shared.route(remote), Some(ready), at),
            dialing::DialState::Connected(_)
        )
    }

    /// Whether a scheduled sync can start another connection attempt.
    /// Explicit operations may still dial immediately.
    #[cfg(feature = "test-utils")]
    pub fn retry_due(&self, peer: &PeerId, at: Instant, max_secs: u32) -> bool {
        self.shared
            .contacts
            .lock()
            .expect("lock")
            .get(peer.0.as_slice())
            .is_none_or(|contact| contact.retry.due(at, max_secs))
    }

    /// Clears dial backoff for a peer without changing its saved routes.
    pub fn retry_peer(&self, peer: &PeerId) {
        if let Ok(id) = endpoint_id(peer) {
            self.clear_peer_failure(&id);
        }
    }

    fn clear_peer_failure(&self, endpoint: &EndpointId) {
        if let Some(contact) = self
            .shared
            .contacts
            .lock()
            .expect("lock")
            .get_mut(endpoint.as_bytes())
        {
            contact.clear_failure();
        }
    }

    /// Adds a route for dialing that is withheld from peer discovery.
    pub fn add_private_peer(&self, addr: &PeerAddr) -> Result<(), Error> {
        let addr = addr.to_iroh()?;
        self.shared
            .addresses
            .lock()
            .expect("lock")
            .add_private(addr);
        Ok(())
    }

    /// All explicitly configured address hints for this endpoint.
    pub fn configured_address(&self, peer: &PeerId) -> Option<PeerAddr> {
        let id = endpoint_bytes(peer).ok()?;
        let addr = self.shared.addresses.lock().expect("lock").route(id)?;
        Some(PeerAddr::from_iroh(&addr))
    }

    /// Whether this endpoint has a regular address eligible for discovery.
    pub fn has_public_address(&self, peer: &PeerId) -> bool {
        endpoint_bytes(peer).is_ok_and(|id| {
            self.shared
                .addresses
                .lock()
                .expect("lock")
                .advertised()
                .contains_key(id)
        })
    }

    /// Whether this endpoint was explicitly added by address.
    pub fn has_address(&self, peer: &PeerId) -> bool {
        endpoint_bytes(peer)
            .is_ok_and(|id| self.shared.addresses.lock().expect("lock").contains(id))
    }

    /// Whether a dial to `peer` is in progress. For tests only.
    #[cfg(feature = "test-utils")]
    pub fn is_dialing(&self, peer: &PeerId) -> bool {
        endpoint_id(peer).is_ok_and(|id| self.shared.is_dialing(&id))
    }

    /// Endpoints with an open connection.
    pub fn connected(&self) -> Vec<PeerId> {
        let connections = self.shared.connections.lock().expect("lock");
        connections
            .iter()
            .filter(|(_, held)| held.connection.close_reason().is_none())
            .map(|(id, _)| peer_id(id))
            .collect()
    }

    /// What this endpoint saw of a peer since it was bound.
    pub fn contact(&self, peer: &PeerId) -> Contact {
        let Ok(id) = endpoint_bytes(peer) else {
            return Contact::default();
        };
        self.shared
            .contacts
            .lock()
            .expect("lock")
            .get(id)
            .map_or_default(|peer| peer.info.clone())
    }

    /// The live connection used for sending to this peer.
    pub fn peer_connection(&self, peer: &PeerId) -> Option<PeerConnection> {
        let held = self.shared.selected(peer)?;
        Some(PeerConnection {
            key_exchange: held.key_exchange(),
            peer_auth: self.shared.judge(&held.remote, held.verdict()),
        })
    }

    /// Key proven on the current connection to this endpoint.
    pub fn proven_peer_key(&self, peer: &PeerId) -> Option<PublicKey> {
        self.shared
            .connections
            .lock()
            .expect("lock")
            .get(endpoint_bytes(peer).ok()?)?
            .proven_key()
    }

    /// Keys proven on the open connections currently selected for sending.
    pub fn proven_peer_keys(&self) -> BTreeMap<PeerId, PublicKey> {
        self.shared
            .connections
            .lock()
            .expect("lock")
            .values()
            .filter_map(|held| Some((peer_id(&held.remote), held.proven_key()?)))
            .collect()
    }

    /// [`Self::peer_connection`] and [`Self::contact`] of one peer.
    pub fn peer_state(&self, peer: &PeerId) -> (Option<PeerConnection>, Contact) {
        (self.peer_connection(peer), self.contact(peer))
    }

    /// The verification key of this endpoint's peer authentication key.
    pub fn peer_auth_key(&self) -> PublicKey {
        self.shared
            .peer_auth_key
            .lock()
            .expect("lock")
            .public
            .clone()
    }

    /// Signs later proofs with `secret`, a signing key of suite `0x0003`.
    /// Connections already authenticated keep their result.
    pub fn set_peer_auth_key(&self, secret: airc_crypto::SecretKey) -> Result<(), Error> {
        *self.shared.peer_auth_key.lock().expect("lock") = PeerAuthKey::new(secret)?;
        self.shared.compact.lock().expect("lock").close_all();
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
        self.enforce_current_pins();
    }

    fn enforce_current_pins(&self) {
        let refused: Vec<_> = self
            .shared
            .admitted
            .lock()
            .expect("lock")
            .values()
            .filter(|admitted| {
                let verdict = admitted.verdict();
                self.shared.requires_peer_auth(&admitted.remote)
                    && !matches!(verdict, Verdict::Pending)
                    && (self.shared.admissible(&admitted.remote, verdict).is_err()
                        || self
                            .shared
                            .compact
                            .lock()
                            .expect("lock")
                            .has_fingerprint(&admitted.remote)
                            && tls::require_hybrid(&admitted.connection).is_err())
            })
            .map(|admitted| (admitted.remote, admitted.connection.clone()))
            .collect();
        for (remote, connection) in refused {
            self.shared.forget(remote, &connection);
            self.shared.refuse(&connection, Error::PeerAuthUnpinned);
        }
    }

    /// Installs channel-authorized mailbox routes without publishing them
    /// through peer discovery. Automatically dial only configured relay URLs
    /// or loopback addresses on a loopback-only transport. At most 32
    /// distinct eligible endpoints are kept, each with its allowed hints.
    pub fn set_mailbox_routes(&self, mailboxes: Vec<(PeerAddr, PublicKey)>) -> Vec<PeerId> {
        const MAX_ENDPOINTS: usize = 32;
        let mut routes = HashMap::<EndpointId, EndpointAddr>::new();
        let mut pins = HashMap::<EndpointId, BTreeSet<PublicKey>>::new();
        for (mut addr, key) in mailboxes {
            let Ok(id) = endpoint_id(&addr.peer) else {
                continue;
            };
            if self.shared.explicit_pin_match(&id, &key) == Some(false) {
                continue;
            }
            if pins.len() == MAX_ENDPOINTS && !pins.contains_key(&id) {
                continue;
            }
            addr.relays
                .retain(|url| relay_url(url).is_ok_and(|url| self.relay_map.contains(&url)));
            addr.direct
                .retain(|address| self.loopback && address.ip().is_loopback() && usable(address));
            if (!addr.relays.is_empty() || !addr.direct.is_empty())
                && let Ok(route) = addr.to_iroh()
            {
                routes
                    .entry(id)
                    .and_modify(|held| held.addrs.extend(route.addrs.iter().cloned()))
                    .or_insert(route);
            }
            pins.entry(id).or_default().insert(key);
        }
        let peers = pins.keys().map(peer_id).collect();
        self.shared
            .addresses
            .lock()
            .expect("lock")
            .set_sponsored(routes);
        let mut previous = self.shared.mailbox_pins.lock().expect("lock");
        if *previous != pins {
            *previous = pins;
            drop(previous);
            self.enforce_current_pins();
        }
        peers
    }

    /// Sends `bytes` to `to`, connecting first if needed, and returns once
    /// the receiver has acknowledged every byte. One further attempt is
    /// made on a new connection if the held one has failed.
    pub async fn send(&self, to: &PeerId, bytes: &[u8]) -> Result<(), Error> {
        self.send_if(to, Frame::Borrowed(bytes), None).await
    }

    async fn send_if(
        &self,
        to: &PeerId,
        bytes: Frame<'_>,
        permit: Option<&DatagramPermit>,
    ) -> Result<(), Error> {
        if permit.is_some_and(|permit| !permit.is_valid()) {
            return Ok(());
        }
        if bytes.len() > MAX_DATAGRAM_BYTES {
            return Err(Error::TooLarge);
        }
        let connection = match self.shared.selected(to) {
            Some(held) => held.connection.clone(),
            None => self.shared.connection(endpoint_id(to)?).await?,
        };
        if self
            .shared
            .send_on(&connection, bytes, permit)
            .await
            .is_ok()
        {
            return Ok(());
        }
        if permit.is_some_and(|permit| !permit.is_valid()) {
            return Ok(());
        }
        let remote = connection.remote_id();
        self.shared.forget(remote, &connection);
        let connection = self.shared.connection(remote).await?;
        self.shared.send_on(&connection, bytes, permit).await
    }

    /// Sends a datagram requiring a peer authentication proof on an already
    /// open connection that proved the expected key. An absent requirement
    /// uses [`Self::send`].
    pub async fn send_with_peer_proof(
        &self,
        to: &PeerId,
        bytes: &[u8],
        required_proof: Option<KeyFingerprint>,
    ) -> Result<(), Error> {
        self.send_with_peer_proof_if(to, bytes, required_proof, None)
            .await
    }

    /// Sends while the caller's queued datagram remains authorized. Checks
    /// again as bytes enter the stream and before completing the frame.
    /// A revoked send returns success without finishing the datagram.
    pub async fn send_with_peer_proof_if(
        &self,
        to: &PeerId,
        bytes: &[u8],
        required_proof: Option<KeyFingerprint>,
        permit: Option<&DatagramPermit>,
    ) -> Result<(), Error> {
        self.send_frame_if(to, Frame::Borrowed(bytes), required_proof, permit)
            .await
    }

    /// Sends a queued datagram using its shared payload. The same proof
    /// and revocation checks apply as in [`Self::send_with_peer_proof_if`].
    pub async fn send_datagram(
        &self,
        datagram: &Datagram,
        required_proof: Option<KeyFingerprint>,
        permit: &DatagramPermit,
    ) -> Result<(), Error> {
        self.send_frame_if(
            &datagram.to,
            Frame::Shared(&datagram.bytes),
            required_proof,
            Some(permit),
        )
        .await
    }

    async fn send_frame_if(
        &self,
        to: &PeerId,
        bytes: Frame<'_>,
        required_proof: Option<KeyFingerprint>,
        permit: Option<&DatagramPermit>,
    ) -> Result<(), Error> {
        let Some(required_proof) = required_proof else {
            return self.send_if(to, bytes, permit).await;
        };
        if permit.is_some_and(|permit| !permit.is_valid()) {
            return Ok(());
        }
        if bytes.len() > MAX_DATAGRAM_BYTES {
            return Err(Error::TooLarge);
        }
        let remote = endpoint_id(to)?;
        let eligible = |held: &Admitted| {
            held.remote == remote
                && held.proves(required_proof, |key| {
                    self.shared
                        .pin_match(&remote, key)
                        .unwrap_or(!self.shared.require_peer_auth)
                })
                && (!self
                    .shared
                    .compact
                    .lock()
                    .expect("lock")
                    .has_fingerprint(&remote)
                    || tls::require_hybrid(&held.connection).is_ok())
        };
        let connection = self
            .shared
            .connections
            .lock()
            .expect("lock")
            .get(&remote)
            .filter(|held| eligible(held))
            .map(|held| held.connection.clone());
        let connection = connection
            .or_else(|| {
                self.shared
                    .admitted
                    .lock()
                    .expect("lock")
                    .values()
                    .find(|held| eligible(held))
                    .map(|held| held.connection.clone())
            })
            .ok_or(Error::PeerAuthUnpinned)?;
        self.shared.send_on(&connection, bytes, permit).await
    }

    /// The next received datagram. `None` after [`Transport::close`].
    ///
    /// Endpoints are served in fair order, by the bytes of their datagrams
    /// and the work reported with [`Transport::charge`]. Endpoints this one
    /// added by address or dialed share the service equally with all
    /// others while both have datagrams waiting. Datagrams wait for the
    /// node-wide byte allowance and for their endpoint's work allowance of
    /// [`Limits`].
    pub async fn recv(&self) -> Option<Datagram> {
        self.shared
            .ingress
            .recv()
            .await
            .map(|queued| queued.datagram)
    }

    /// Receives the next datagram together with the key proven on the
    /// connection that delivered it. The key is absent while a proof is
    /// pending, when it failed, or when the connection gave no proof.
    pub async fn recv_with_peer_key(&self) -> Option<(Datagram, Option<PublicKey>)> {
        let queued = self.shared.ingress.recv().await?;
        let key = queued.verdict.lock().expect("lock").proven_key().cloned();
        Some((queued.datagram, key))
    }

    /// Counts `work` done for a datagram received from `peer`, such as the
    /// time spent verifying it, against the peer's work allowance and its
    /// place in the order of [`Transport::recv`]. Owner quotas, which meter
    /// stored entries, are apart from it.
    pub fn charge(&self, peer: &PeerId, work: Duration) {
        self.shared.ingress.charge(peer, work);
    }

    /// Closes every connection and the endpoint, after flushing what was
    /// sent.
    pub async fn close(&self) {
        self.shared.endpoint.close().await;
        self.shared.ingress.close();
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
