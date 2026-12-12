//! Versioned messages and public key material for compact exchanges.

use airc_crypto::suites::Hybrid;
use airc_crypto::{CompactSecret, KemPublicKey, KeyFingerprint, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::{ChannelId, Delegation, Error, MsgId, Result, Signable, Signed, encode};

/// The signing key, KEM key, and delegation evidence of a hybrid identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactBundle {
    /// The signing identity.
    pub identity: PublicKey,
    /// The key that protects key wraps for this identity.
    pub kem_key: KemPublicKey,
    /// The identity's delegation chain, root first.
    pub chain: Vec<Signed<Delegation>>,
}

impl ContactBundle {
    /// Identifies this exact canonical contact bundle.
    pub fn fingerprint(&self) -> Result<KeyFingerprint> {
        Ok(KeyFingerprint::of(
            "airc/contact-bundle-fingerprint/v1",
            &[&encode(self)?],
        ))
    }

    /// Checks key shape and suite. Membership checks verify the delegation chain.
    pub fn validate(&self, registry: &Registry) -> Result<()> {
        if self.identity.suite != Hybrid::ID || self.kem_key.suite != Hybrid::ID {
            return Err(Error::Invalid("compact contact requires hybrid keys"));
        }
        let suite = registry.get(Hybrid::ID)?;
        suite.validate_signing_key(&self.identity)?;
        suite.validate_kem_key(&self.kem_key)?;
        crate::encoding::check_max(
            "delegation chain",
            crate::limits::MAX_CHAIN_LINKS,
            self.chain.len(),
        )
    }
}

/// Signed admission request carried exclusively on a compact connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactJoin {
    /// Endpoint of the issuer, as named by the token.
    pub issuer: [u8; 32],
    /// Hybrid group channel the holder asks to join.
    pub channel: ChannelId,
    /// Signing identity and delivery key of the holder.
    pub holder: ContactBundle,
    /// Full invitation secret.
    pub secret: CompactSecret,
}

impl Signable for CompactJoin {
    const DOMAIN: &'static str = "airc/join/v2";
    const MAX_PAYLOAD_BYTES: usize = crate::limits::MAX_COMPACT_EXCHANGE_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.holder.identity
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.channel.is_direct() || self.channel.suite() != Hybrid::ID {
            return Err(Error::Invalid("compact invitations require a hybrid group"));
        }
        self.holder.validate(registry)
    }
}

/// Request on the authenticated compact exchange stream.
#[derive(Serialize, Deserialize)]
pub enum ExchangeRequest {
    /// Redeem a compact invitation.
    Join(Signed<CompactJoin>),
    /// Resolve an issued compact contact.
    Contact(CompactSecret),
}

/// Result returned on the same authenticated compact exchange stream.
#[derive(Serialize, Deserialize)]
pub enum ExchangeReply {
    /// Durable membership grant, which also replicates through channel sync.
    Joined(MsgId),
    /// Verified later by the holder against its token's fingerprint.
    Contact(ContactBundle),
    /// Invalid, expired, withdrawn, or exhausted capability.
    Refused,
    /// The lifecycle proof follows on a separate stream in compact protocol 2.
    Lifecycle(crate::lifecycle::LifecycleProofRef),
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::suites::Classic;

    #[test]
    fn a_contact_fingerprint_commits_to_the_canonical_bundle() {
        // Short fields fix the encoding independently of generated suite keys.
        let bundle = ContactBundle {
            identity: PublicKey::new(Hybrid::ID, vec![0xa1, 0xa2]),
            kem_key: KemPublicKey::new(Hybrid::ID, vec![0xb1, 0xb2, 0xb3]),
            chain: Vec::new(),
        };
        let fingerprint = bundle.fingerprint().unwrap();
        assert_eq!(
            fingerprint.to_bytes(),
            [
                0x6a, 0x4d, 0xed, 0x8a, 0x00, 0x3a, 0x82, 0x2f, 0xc7, 0xb4, 0x2c, 0x9f, 0xb8, 0x8b,
                0xaa, 0xa1, 0x31, 0x9b, 0xe8, 0x67, 0xea, 0xd2, 0x7e, 0x69, 0xd1, 0xe9, 0xd1, 0xdd,
                0xc4, 0xee, 0xa6, 0x86, 0x67, 0x25, 0xd2, 0x63, 0xe9, 0x22, 0x80, 0x36, 0x00, 0x37,
                0x80, 0x09, 0x8a, 0x50, 0xf5, 0x4f
            ]
        );
        let different_suite = ContactBundle {
            identity: PublicKey::new(Classic::ID, bundle.identity.bytes.to_vec()),
            ..bundle.clone()
        };
        let different_delivery_key = ContactBundle {
            kem_key: KemPublicKey::new(Hybrid::ID, vec![0xb1, 0xb2, 0xb4]),
            ..bundle
        };
        assert_ne!(different_suite.fingerprint().unwrap(), fingerprint);
        assert_ne!(different_delivery_key.fingerprint().unwrap(), fingerprint);
        assert!(different_suite.validate(&Registry::default()).is_err());
    }
}
