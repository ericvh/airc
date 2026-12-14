use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha384};
use zeroize::Zeroize;

use crate::PublicKey;

/// A complete SHA-384 fingerprint used to authenticate shared key material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyFingerprint([u8; 32], [u8; 16]);

impl KeyFingerprint {
    /// Hashes a protocol domain and length-delimited canonical fields.
    pub fn of(domain: &str, fields: &[&[u8]]) -> Self {
        let mut hash = Sha384::new();
        for part in std::iter::once(domain.as_bytes()).chain(fields.iter().copied()) {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        Self::from_bytes(hash.finalize().into())
    }

    /// Identifies the full suite-tagged peer authentication key.
    pub fn peer_auth(key: &PublicKey) -> Self {
        Self::of(
            "airc/peer-auth-key-fingerprint/v1",
            &[&key.suite.0.to_be_bytes(), &key.bytes],
        )
    }

    /// Constructs a fingerprint from all 48 digest bytes.
    pub fn from_bytes(bytes: [u8; 48]) -> Self {
        let (prefix, suffix) = bytes.split_at(32);
        Self(prefix.try_into().unwrap(), suffix.try_into().unwrap())
    }

    /// Returns all 48 digest bytes in order.
    pub fn to_bytes(self) -> [u8; 48] {
        let mut bytes = [0; 48];
        bytes[..32].copy_from_slice(&self.0);
        bytes[32..].copy_from_slice(&self.1);
        bytes
    }
}

/// A compact capability's 32-byte bearer secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactSecret([u8; 32]);

impl CompactSecret {
    /// Generates a fresh bearer secret from the operating system.
    pub fn generate() -> crate::Result<Self> {
        let mut secret = Self([0; 32]);
        crate::Entropy::fill(&mut crate::OsEntropy, &mut secret.0)?;
        Ok(secret)
    }

    /// Derives the issuer's local verifier for an invitation.
    pub fn invitation_verifier(&self) -> KeyFingerprint {
        KeyFingerprint::of("airc/compact-invitation-secret/v4", &[&self.0])
    }

    /// Derives the issuer's local verifier for a contact lookup.
    pub fn contact_verifier(&self) -> KeyFingerprint {
        KeyFingerprint::of("airc/compact-contact-secret/v3", &[&self.0])
    }
}

impl std::fmt::Debug for CompactSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompactSecret(..)")
    }
}

impl Drop for CompactSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
