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

#[cfg(test)]
mod tests {
    use super::{CompactSecret, KeyFingerprint};
    use crate::{PublicKey, SuiteId};

    #[test]
    fn peer_auth_fingerprint_has_a_fixed_encoding() {
        let key = PublicKey::new(SuiteId(3), (0..32).collect());
        let fingerprint = KeyFingerprint::peer_auth(&key);
        assert_eq!(
            fingerprint.to_bytes(),
            [
                0xd3, 0xc0, 0x16, 0xde, 0x48, 0x70, 0xfb, 0xc7, 0x9b, 0x02, 0x73, 0x42, 0x13, 0x86,
                0x50, 0x80, 0x18, 0x65, 0x9e, 0x43, 0x12, 0x79, 0x8a, 0x9c, 0xcb, 0x94, 0x15, 0x7d,
                0x70, 0x58, 0xac, 0xf0, 0x82, 0xff, 0xdf, 0x04, 0x5e, 0x31, 0x87, 0x02, 0x1b, 0x59,
                0xe0, 0xcf, 0x93, 0x14, 0x63, 0xef,
            ],
        );
        let differently_tagged = PublicKey::new(SuiteId(2), (0..32).collect());
        assert_ne!(fingerprint, KeyFingerprint::peer_auth(&differently_tagged));
    }

    #[test]
    fn compact_secret_verifiers_have_separate_fixed_encodings() {
        let secret = CompactSecret(std::array::from_fn(|index| u8::try_from(index).unwrap()));
        assert_eq!(
            secret.invitation_verifier().to_bytes(),
            [
                0x7c, 0xc3, 0xdd, 0xd1, 0x09, 0xc9, 0x4e, 0x9c, 0xa7, 0xae, 0xb6, 0xf5, 0x7c, 0x4d,
                0x50, 0xea, 0x86, 0xb0, 0x67, 0xf4, 0x17, 0xcc, 0x96, 0xd0, 0xf0, 0x9d, 0xb1, 0x3e,
                0x7f, 0x74, 0xf0, 0xbd, 0xda, 0x5b, 0x7f, 0x6e, 0x13, 0x33, 0x79, 0x5f, 0x95, 0x35,
                0xbf, 0xd1, 0x38, 0xe2, 0x89, 0x3e
            ]
        );
        assert_eq!(
            secret.contact_verifier().to_bytes(),
            [
                0x2b, 0xc8, 0x55, 0x66, 0x08, 0x53, 0x9f, 0x1f, 0xd9, 0x85, 0x33, 0xae, 0x82, 0xb2,
                0x2b, 0xdd, 0x12, 0x28, 0xf4, 0x8f, 0x59, 0xeb, 0x46, 0x4a, 0x9c, 0x87, 0xb0, 0xcd,
                0xbf, 0xea, 0xaa, 0x6e, 0xf7, 0xac, 0xac, 0x4f, 0x87, 0x47, 0x96, 0xd4, 0xdc, 0xba,
                0x19, 0x84, 0x39, 0x91, 0xad, 0x03
            ]
        );
        assert_eq!(format!("{secret:?}"), "CompactSecret(..)");
    }
}
