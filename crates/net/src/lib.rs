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

/// Immutable buffer shared between datagrams and QUIC streams.
pub use bytes::Bytes;
pub use config::{Config, Contact, Limits, PeerAddr, Relays};

use core::fmt;
use std::sync::{Arc, RwLock};

/// Largest admitted peer datagram. A fork proof can carry two signed envelopes.
pub const MAX_DATAGRAM_BYTES: usize = 2 * 1024 * 1024;

/// Identifier of a transport endpoint.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub Vec<u8>);

impl PeerId {
    /// The first four bytes in hexadecimal, enough to tell the peers of a
    /// diagnostic log apart.
    pub fn short(&self) -> impl fmt::Display + '_ {
        Short(&self.0)
    }
}

/// The first four bytes of an identifier in hexadecimal.
struct Short<'a>(&'a [u8]);

impl fmt::Display for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0.iter().take(4) {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerId(")?;
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        write!(f, ")")
    }
}

/// Permission shared by a queue and the datagrams it has handed to a
/// driver. Revocation prevents unfinished frames from being completed.
#[derive(Clone, Default)]
pub struct DatagramPermit(Arc<PermitState>);

#[derive(Default)]
struct PermitState {
    revoked: RwLock<bool>,
    #[cfg(feature = "iroh")]
    changed: tokio::sync::Notify,
}

impl DatagramPermit {
    /// Whether the permit can still be used.
    pub fn is_valid(&self) -> bool {
        !*self.0.revoked.read().expect("datagram permit")
    }

    /// Invalidates this permit and every clone of it.
    pub fn revoke(&self) {
        *self.0.revoked.write().expect("datagram permit") = true;
        #[cfg(feature = "iroh")]
        self.0.changed.notify_waiters();
    }

    #[cfg(feature = "iroh")]
    async fn revoked(&self) {
        let notified = self.0.changed.notified();
        if self.is_valid() {
            notified.await;
        }
    }

    #[cfg(feature = "iroh")]
    fn while_valid<T>(&self, operation: impl FnOnce() -> T) -> Option<T> {
        let revoked = self.0.revoked.read().expect("datagram permit");
        (!*revoked).then(operation)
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
    pub bytes: Bytes,
}
