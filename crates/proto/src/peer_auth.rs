//! Peer authentication proofs: each end of a peer connection signs the
//! connection's TLS exporter, both endpoint keys, and its own role with a
//! peer authentication key of suite `0x0003`.

use airc_crypto::suites::Hybrid;
use airc_crypto::{PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, decode_strict, encode};
use crate::signing_input;
use crate::{Error, Result};

/// Version of [`PeerAuthProof`] and of the statement it signs.
pub const PEER_AUTH_VERSION: u8 = 1;

/// Signing domain of peer authentication proofs.
pub const PEER_AUTH_DOMAIN: &str = "airc/peer-auth/v1";

/// TLS exporter label from which the signed connection secret is derived.
/// The exporter context is empty.
pub const PEER_AUTH_EXPORTER_LABEL: &[u8] = b"EXPORTER-airc-peer-auth-v1";

/// Length of the exporter output a proof signs.
pub const PEER_AUTH_EXPORTER_BYTES: usize = 64;

/// Largest encoded proof.
pub const MAX_PEER_AUTH_PROOF_BYTES: usize = 8 * 1024;

/// End of the connection a proof speaks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PeerRole {
    /// The endpoint that opened the connection.
    Dialer,
    /// The endpoint that accepted it.
    Acceptor,
}

/// What a proof signs. Each end builds it from its own view of the
/// connection; it is never transmitted.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PeerAuthStatement {
    /// [`PEER_AUTH_VERSION`].
    pub version: u8,
    /// TLS exporter output for [`PEER_AUTH_EXPORTER_LABEL`], empty context.
    #[serde(with = "airc_crypto::bytes")]
    pub exporter: Vec<u8>,
    /// Endpoint key of the dialer.
    #[serde(with = "airc_crypto::bytes")]
    pub dialer: Vec<u8>,
    /// Endpoint key of the acceptor.
    #[serde(with = "airc_crypto::bytes")]
    pub acceptor: Vec<u8>,
    /// Role of the signer.
    pub role: PeerRole,
}

impl PeerAuthStatement {
    /// The statement of `role` on a connection between `dialer` and
    /// `acceptor` whose exporter output is `exporter`.
    pub fn new(
        exporter: &[u8; PEER_AUTH_EXPORTER_BYTES],
        dialer: &[u8],
        acceptor: &[u8],
        role: PeerRole,
    ) -> Self {
        Self {
            version: PEER_AUTH_VERSION,
            exporter: exporter.to_vec(),
            dialer: dialer.to_vec(),
            acceptor: acceptor.to_vec(),
            role,
        }
    }

    fn signing_input(&self) -> Result<Vec<u8>> {
        Ok(signing_input(PEER_AUTH_DOMAIN, &encode(self)?))
    }
}

/// One end's proof that it holds `key` on this connection.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PeerAuthProof {
    /// [`PEER_AUTH_VERSION`].
    pub version: u8,
    /// The signer's peer authentication key, suite `0x0003`.
    pub key: PublicKey,
    /// Signature over the [`PeerAuthStatement`] in [`PEER_AUTH_DOMAIN`].
    pub signature: Signature,
}

impl PeerAuthProof {
    /// Signs `statement` with `secret`, a peer authentication key.
    pub fn sign(
        secret: &SecretKey,
        statement: &PeerAuthStatement,
        registry: &Registry,
    ) -> Result<Self> {
        if secret.suite != Hybrid::ID {
            return Err(Error::Invalid(
                "peer authentication key is not suite 0x0003",
            ));
        }
        let suite = registry.get(Hybrid::ID)?;
        Ok(Self {
            version: PEER_AUTH_VERSION,
            key: suite.sig_public(secret)?,
            signature: suite.sign(secret, &statement.signing_input()?)?,
        })
    }

    /// Checks the version and the key's suite, and verifies the signature
    /// over `statement`, the statement the receiver expects of the sender.
    pub fn verify(&self, statement: &PeerAuthStatement, registry: &Registry) -> Result<()> {
        if self.version != PEER_AUTH_VERSION || statement.version != PEER_AUTH_VERSION {
            return Err(Error::Invalid("unsupported peer authentication version"));
        }
        if self.key.suite != Hybrid::ID || self.signature.suite != Hybrid::ID {
            return Err(Error::Invalid(
                "peer authentication key is not suite 0x0003",
            ));
        }
        let suite = registry.get(Hybrid::ID)?;
        suite.validate_signing_key(&self.key)?;
        suite.verify(&self.key, &statement.signing_input()?, &self.signature)?;
        Ok(())
    }

    /// The canonical encoding.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let bytes = encode(self)?;
        check_max(
            "peer authentication proof",
            MAX_PEER_AUTH_PROOF_BYTES,
            bytes.len(),
        )?;
        Ok(bytes)
    }

    /// Decodes a proof, refusing more than [`MAX_PEER_AUTH_PROOF_BYTES`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max(
            "peer authentication proof",
            MAX_PEER_AUTH_PROOF_BYTES,
            bytes.len(),
        )?;
        decode_strict(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{SeededEntropy, Suite};

    fn statement(role: PeerRole) -> PeerAuthStatement {
        PeerAuthStatement::new(&[7; 64], &[1; 32], &[2; 32], role)
    }

    #[test]
    fn a_proof_verifies_only_for_its_statement() {
        let registry = Registry::default();
        let (secret, key) = Hybrid
            .sig_keygen(&mut SeededEntropy::new(b"peer auth"))
            .unwrap();
        let proof = PeerAuthProof::sign(&secret, &statement(PeerRole::Dialer), &registry).unwrap();
        assert_eq!(proof.key, key);
        let bytes = proof.to_bytes().unwrap();
        assert!(bytes.len() <= MAX_PEER_AUTH_PROOF_BYTES);
        let decoded = PeerAuthProof::from_bytes(&bytes).unwrap();
        decoded
            .verify(&statement(PeerRole::Dialer), &registry)
            .unwrap();

        // Reflected: the same proof presented as the acceptor's.
        assert!(
            decoded
                .verify(&statement(PeerRole::Acceptor), &registry)
                .is_err()
        );
        // Another session's exporter, or other endpoint keys.
        for other in [
            PeerAuthStatement::new(&[8; 64], &[1; 32], &[2; 32], PeerRole::Dialer),
            PeerAuthStatement::new(&[7; 64], &[3; 32], &[2; 32], PeerRole::Dialer),
            PeerAuthStatement::new(&[7; 64], &[1; 32], &[3; 32], PeerRole::Dialer),
            PeerAuthStatement::new(&[7; 64], &[2; 32], &[1; 32], PeerRole::Dialer),
        ] {
            assert!(decoded.verify(&other, &registry).is_err());
        }
        let mut versioned = decoded;
        versioned.version = 2;
        assert!(
            versioned
                .verify(&statement(PeerRole::Dialer), &registry)
                .is_err()
        );
        assert!(PeerAuthProof::from_bytes(&vec![0; MAX_PEER_AUTH_PROOF_BYTES + 1]).is_err());
    }

    #[test]
    fn keys_of_other_suites_are_refused() {
        let registry = Registry::default();
        let (secret, _) = airc_crypto::suites::Classic
            .sig_keygen(&mut SeededEntropy::new(b"classic"))
            .unwrap();
        assert!(PeerAuthProof::sign(&secret, &statement(PeerRole::Dialer), &registry).is_err());
    }
}
