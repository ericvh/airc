//! Peer authentication on `airc/2`: one bidirectional stream, opened by the
//! dialer as its first, carries one [`PeerAuthProof`] each way.
//!
//! The dialer writes [`STREAM_TYPE`] and its proof and finishes its side.
//! The acceptor reads it, writes its own proof, and finishes; with required
//! peer authentication it writes its proof only to a dialer whose verified
//! key a pin names, and closes the connection otherwise. Each proof
//! signs the connection's TLS exporter output, both endpoint keys, and the
//! signer's role, so a proof from another connection, for other endpoints,
//! or reflected back to its signer does not verify.

use std::time::Duration;

use ::iroh::EndpointId;
use ::iroh::endpoint::{Connection, RecvStream, SendStream};
use airc_crypto::{PublicKey, Registry, SecretKey};
use airc_proto::{
    MAX_PEER_AUTH_PROOF_BYTES, PEER_AUTH_EXPORTER_BYTES, PEER_AUTH_EXPORTER_LABEL, PeerAuthProof,
    PeerAuthStatement, PeerRole,
};

/// First byte of the peer authentication stream. A discovery request
/// begins with the ASCII text of its protocol name.
pub(super) const STREAM_TYPE: u8 = 0x01;

/// Longest time from the connection's admission to a verified proof.
pub(super) const TIMEOUT: Duration = Duration::from_secs(10);

/// Bytes read from the peer authentication stream: the type and a proof.
const MAX_STREAM_BYTES: usize = 1 + MAX_PEER_AUTH_PROOF_BYTES;

/// Why a peer's proof was refused.
pub(super) type Refusal = String;

fn exporter(connection: &Connection) -> Result<[u8; PEER_AUTH_EXPORTER_BYTES], Refusal> {
    let mut output = [0u8; PEER_AUTH_EXPORTER_BYTES];
    connection
        .export_keying_material(&mut output, PEER_AUTH_EXPORTER_LABEL, &[])
        .map_err(|_| "the TLS exporter is unavailable".to_owned())?;
    Ok(output)
}

/// The statement `role` signs on `connection`, which `local` dialed when
/// `outbound`.
fn statement(
    connection: &Connection,
    local: EndpointId,
    outbound: bool,
    role: PeerRole,
) -> Result<PeerAuthStatement, Refusal> {
    let remote = connection.remote_id();
    let (dialer, acceptor) = if outbound {
        (local, remote)
    } else {
        (remote, local)
    };
    Ok(PeerAuthStatement::new(
        &exporter(connection)?,
        dialer.as_bytes(),
        acceptor.as_bytes(),
        role,
    ))
}

fn sign(
    connection: &Connection,
    local: EndpointId,
    outbound: bool,
    secret: &SecretKey,
    registry: &Registry,
) -> Result<Vec<u8>, Refusal> {
    let role = if outbound {
        PeerRole::Dialer
    } else {
        PeerRole::Acceptor
    };
    let statement = statement(connection, local, outbound, role)?;
    PeerAuthProof::sign(secret, &statement, registry)
        .and_then(|proof| proof.to_bytes())
        .map_err(|error| format!("signing failed: {error}"))
}

/// Verifies the peer's proof against the statement of the peer's role.
fn verify(
    connection: &Connection,
    local: EndpointId,
    outbound: bool,
    bytes: &[u8],
    registry: &Registry,
) -> Result<PublicKey, Refusal> {
    let role = if outbound {
        PeerRole::Acceptor
    } else {
        PeerRole::Dialer
    };
    let proof = PeerAuthProof::from_bytes(bytes).map_err(|error| format!("malformed: {error}"))?;
    let statement = statement(connection, local, outbound, role)?;
    proof
        .verify(&statement, registry)
        .map_err(|error| format!("proof refused: {error}"))?;
    Ok(proof.key)
}

/// The dialer's half: writes its proof on the opened stream and verifies
/// the acceptor's.
pub(super) async fn dial(
    connection: &Connection,
    (mut send, mut recv): (SendStream, RecvStream),
    local: EndpointId,
    secret: &SecretKey,
    registry: &Registry,
) -> Result<PublicKey, Refusal> {
    let mut bytes = vec![STREAM_TYPE];
    bytes.extend(sign(connection, local, true, secret, registry)?);
    let failed = |error: &dyn std::fmt::Display| format!("stream failed: {error}");
    send.write_chunk(bytes.into())
        .await
        .map_err(|e| failed(&e))?;
    send.finish().map_err(|e| failed(&e))?;
    let reply = recv
        .read_to_end(MAX_PEER_AUTH_PROOF_BYTES)
        .await
        .map_err(|e| failed(&e))?;
    verify(connection, local, true, &reply, registry)
}

/// The acceptor's half: accepts the first bidirectional stream, verifies
/// the dialer's proof, and answers with its own when `answers` admits the
/// verified key, or the refusal (`None`). Compatibility mode answers every
/// dialer, so that the dialer records a result; required mode answers only
/// a dialer whose key a pin names, and others do not learn the acceptor's
/// key.
pub(super) async fn accept(
    connection: &Connection,
    local: EndpointId,
    secret: &SecretKey,
    registry: &Registry,
    answers: impl FnOnce(Option<&PublicKey>) -> bool,
) -> Result<PublicKey, Refusal> {
    let failed = |error: &dyn std::fmt::Display| format!("stream failed: {error}");
    let (mut send, mut recv) = connection.accept_bi().await.map_err(|e| failed(&e))?;
    let bytes = recv
        .read_to_end(MAX_STREAM_BYTES)
        .await
        .map_err(|e| failed(&e))?;
    let verdict = match bytes.split_first() {
        Some((&STREAM_TYPE, proof)) => verify(connection, local, false, proof, registry),
        _ => Err("the first stream is not a peer authentication stream".to_owned()),
    };
    if !answers(verdict.as_ref().ok()) {
        return verdict;
    }
    let mine = sign(connection, local, false, secret, registry)?;
    send.write_chunk(mine.into())
        .await
        .map_err(|e| failed(&e))?;
    send.finish().map_err(|e| failed(&e))?;
    verdict
}

#[cfg(test)]
mod tests {
    use ::iroh::{Endpoint, RelayMode, endpoint::presets};
    use airc_crypto::{SeededEntropy, Suite, suites::Hybrid};

    use super::*;
    use crate::iroh::{compact::ALPN, tls};

    #[tokio::test]
    async fn a_proof_verifies_only_with_its_own_connections_exporter() {
        let bind = || {
            Endpoint::builder(presets::Empty)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
                .relay_mode(RelayMode::Disabled)
                .crypto_provider(tls::provider())
                .early_data(false)
                .alpns(vec![ALPN.to_vec()])
                .bind()
        };
        let (dialer, acceptor) = tokio::join!(bind(), bind());
        let (dialer, acceptor) = (dialer.unwrap(), acceptor.unwrap());
        let connect = || async {
            let inbound = async { acceptor.accept().await.unwrap().await.unwrap() };
            let (outbound, inbound) = tokio::join!(dialer.connect(acceptor.addr(), ALPN), inbound);
            (outbound.unwrap(), inbound)
        };
        tokio::time::timeout(TIMEOUT, async {
            let (outbound, inbound) = connect().await;
            let registry = Registry::default();
            let (secret, key) = Hybrid
                .sig_keygen(&mut SeededEntropy::new(b"compact session proof"))
                .unwrap();
            let proof = sign(&outbound, dialer.id(), true, &secret, &registry).unwrap();
            assert_eq!(
                verify(&inbound, acceptor.id(), false, &proof, &registry).unwrap(),
                key
            );

            let (_next_outbound, next_inbound) = connect().await;
            assert!(verify(&next_inbound, acceptor.id(), false, &proof, &registry).is_err());
        })
        .await
        .unwrap();
    }
}
