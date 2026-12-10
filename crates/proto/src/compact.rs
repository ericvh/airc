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
}
