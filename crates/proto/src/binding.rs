use airc_crypto::{PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{Error, Result, Signable, limits};

/// Transport a node ID belongs to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum TransportKind {
    /// iroh endpoint. The node ID is a 32-byte Ed25519 public key.
    Iroh,
    /// In-process network used by tests and simulation.
    InMemory,
}

/// Statement by an application identity that a transport endpoint speaks for
/// it.
///
/// Transport keys are fixed by the transport and are outside the suite
/// system. A peer is treated as `identity` only after presenting a binding
/// for the endpoint it connected from.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TransportBinding {
    /// Application identity. Signs this statement.
    pub identity: PublicKey,
    /// Transport the node ID belongs to.
    pub transport: TransportKind,
    /// Transport-level endpoint identifier.
    #[serde(with = "airc_crypto::bytes")]
    pub node_id: Vec<u8>,
    /// End of validity, Unix milliseconds, exclusive.
    pub not_after_ms: u64,
}

impl Signable for TransportBinding {
    const DOMAIN: &'static str = "airc/transport-binding/v1";

    fn signer(&self) -> &PublicKey {
        &self.identity
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        if self.node_id.is_empty() {
            return Err(Error::Invalid("empty node ID"));
        }
        check_max("node ID", limits::MAX_NODE_ID_BYTES, self.node_id.len())
    }
}
