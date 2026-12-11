//! Endpoint configuration and addresses. These types name what the
//! transport is given and reports; they do not need the transport itself,
//! so the daemon's settings, its clients, and address tokens use them
//! without linking iroh.

use std::net::SocketAddr;
use std::time::Duration;

use crate::PeerId;

/// Bounds on what an endpoint accepts from others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// Connections held at once with endpoints that connected by
    /// themselves and were not given to `Transport::add_peer`. Further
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
    /// Sustained bytes per second taken from all connections together.
    /// Endpoints share it in fair order.
    pub node_bytes_per_second: u64,
    /// Bytes taken from all connections together without delay.
    pub node_burst_bytes: u64,
    /// Sustained work per second that one endpoint's datagrams may cost,
    /// as the receiver reports it with `Transport::charge`: the time spent
    /// handling them, verification included, whether they were accepted or
    /// refused. An endpoint over its allowance is not read until it refills.
    pub work_per_second: Duration,
    /// Work one endpoint's datagrams may cost without delay.
    pub work_burst: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: 256,
            max_connections_per_peer: 2,
            burst_bytes: 8 << 20,
            bytes_per_second: 1 << 20,
            node_bytes_per_second: 16 << 20,
            node_burst_bytes: 32 << 20,
            work_per_second: Duration::from_millis(500),
            work_burst: Duration::from_secs(4),
        }
    }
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
    /// gives the endpoint a new [`PeerId`](crate::PeerId).
    pub secret: Option<[u8; 32]>,
    /// Relays to be reachable through.
    pub relays: Relays,
    /// Whether to use IP paths. When false, all traffic goes through relays.
    pub direct: bool,
    /// Accept peer QUIC only when it negotiated X25519MLKEM768.
    pub require_hybrid: bool,
    /// Use a peer connection only after the peer proved possession of a
    /// peer authentication key that a pin names for its endpoint.
    pub require_peer_auth: bool,
    /// The peer authentication key: a signing key of suite `0x0003`. A
    /// fresh one is generated when absent.
    #[cfg(feature = "iroh")]
    pub peer_auth: Option<airc_crypto::SecretKey>,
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
    /// Offer and accept only `airc/1` and exchange no proofs, as builds
    /// before peer authentication do. For compatibility tests.
    #[cfg(feature = "test-utils")]
    pub v1_only: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            secret: None,
            relays: Relays::default(),
            direct: true,
            require_hybrid: false,
            require_peer_auth: false,
            #[cfg(feature = "iroh")]
            peer_auth: None,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
            loopback: false,
            limits: Limits::default(),
            #[cfg(feature = "test-utils")]
            insecure_relay_certificates: false,
            #[cfg(feature = "test-utils")]
            v1_only: false,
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
    /// Whether the last attempt failed at the peer authentication boundary.
    pub authentication_failed: bool,
}

impl Contact {
    #[cfg(feature = "iroh")]
    pub(crate) fn clear_failure(&mut self) {
        self.failing_since_ms = None;
        self.failure = None;
        self.authentication_failed = false;
    }
}
