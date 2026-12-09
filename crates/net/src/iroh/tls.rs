//! Peer QUIC provider and negotiated key exchange group inspection.

use std::sync::Arc;

use ::iroh::endpoint::Connection;
use noq::crypto::rustls::HandshakeData;
use noq::rustls::{NamedGroup, crypto};

use super::Error;

pub(super) fn provider() -> Arc<crypto::CryptoProvider> {
    // The provider also serves relay TLS and DNS. Require hybrid at the
    // peer connection boundary so those clients can reach classical servers.
    let mut provider = crypto::aws_lc_rs::default_provider();
    provider
        .kx_groups
        .sort_by_key(|group| group.name() != NamedGroup::X25519MLKEM768);
    Arc::new(provider)
}

pub(super) fn group(connection: &Connection) -> Option<NamedGroup> {
    connection
        .handshake_data()?
        .downcast::<HandshakeData>()
        .ok()?
        .negotiated_key_exchange_group
}

pub(super) fn require_hybrid(connection: &Connection) -> Result<(), Error> {
    let negotiated = group(connection);
    if negotiated == Some(NamedGroup::X25519MLKEM768) {
        return Ok(());
    }
    let error = Error::HybridRequired;
    tracing::debug!(peer = %connection.remote_id(), ?negotiated, %error);
    connection.close(2u32.into(), error.to_string().as_bytes());
    Err(error)
}
