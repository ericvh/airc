//! Transport layer.
//!
//! The node is a state machine that consumes and produces datagrams, so a
//! transport only has to move bytes between endpoints. `sim` is the
//! in-memory transport used by tests. `iroh` is the transport for real
//! networks: QUIC between endpoint keys, directly or through a relay.

mod config;
#[cfg(feature = "iroh")]
pub mod iroh;
#[cfg(any(test, feature = "sim"))]
pub mod sim;

pub use config::{Config, Contact, Limits, PeerAddr, Relays};

use core::fmt;

/// Largest admitted peer datagram. A fork proof can carry two signed envelopes.
pub const MAX_DATAGRAM_BYTES: usize = 2 * 1024 * 1024;

/// Identifier of a transport endpoint.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub Vec<u8>);

impl fmt::Debug for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerId(")?;
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        write!(f, ")")
    }
}

/// Bytes in transit from one endpoint to another.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Datagram {
    /// Sending endpoint, as authenticated by the transport.
    pub from: PeerId,
    /// Receiving endpoint.
    pub to: PeerId,
    /// Payload.
    pub bytes: Vec<u8>,
}
