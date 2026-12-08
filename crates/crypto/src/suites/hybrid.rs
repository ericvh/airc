//! The application hybrid suite under validation for ADR 0031.

use x_wing::kem::common::array::ArrayN;
use x_wing::kem::{Decapsulate, Decapsulator, Key, KeyExport, KeyInit};
use x_wing::{Ciphertext, DecapsulationKey, EncapsulationKey};
use zeroize::Zeroizing;

use super::{composite, seeded_kem, symmetric};
use crate::suite::{check_suite, fixed};
use crate::{
    Digest, Entropy, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result, SecretKey,
    Signature, Suite, SuiteId, SymmetricKey,
};

/// Experimental X-Wing and composite ML-DSA-65/P-384 suite.
///
/// Register explicitly in test replicas. The private suite ID is for test
/// data and is excluded from the production registry.
#[derive(Clone, Copy, Debug, Default)]
pub struct HybridPreview;

impl HybridPreview {
    /// ID in the private and test range.
    pub const ID: SuiteId = SuiteId(0xFF01);

    fn signing_key(secret: &SecretKey) -> Result<composite::Secret> {
        check_suite(Self::ID, secret.suite)?;
        composite::Secret::decode(secret.expose())
    }

    fn verifying_key(public: &PublicKey) -> Result<composite::Public> {
        check_suite(Self::ID, public.suite)?;
        composite::Public::decode(&public.bytes)
    }

    fn decapsulation_key(secret: &KemSecretKey) -> Result<DecapsulationKey> {
        check_suite(Self::ID, secret.suite)?;
        let seed = Zeroizing::new(Key::<DecapsulationKey>::from(fixed(
            "X-Wing seed",
            secret.expose(),
        )?));
        Ok(DecapsulationKey::new(&seed))
    }

    fn encapsulation_key(public: &KemPublicKey) -> Result<EncapsulationKey> {
        check_suite(Self::ID, public.suite)?;
        EncapsulationKey::try_from(public.bytes.as_slice()).map_err(|_| crate::Error::InvalidKey)
    }
}

impl Suite for HybridPreview {
    fn id(&self) -> SuiteId {
        Self::ID
    }

    fn name(&self) -> &'static str {
        "Preview ML-DSA-65+ECDSA-P-384/X-Wing/ChaCha20-Poly1305/BLAKE3"
    }

    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)> {
        let seed = composite::generate_secret(entropy)?;
        let secret = SecretKey::new(Self::ID, seed.to_vec());
        let public = self.sig_public(&secret)?;
        Ok((secret, public))
    }

    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey> {
        Ok(PublicKey::new(
            Self::ID,
            Self::signing_key(secret)?.public(),
        ))
    }

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        Self::verifying_key(public).map(drop)
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        Ok(Signature::new(
            Self::ID,
            Self::signing_key(secret)?.sign(message)?,
        ))
    }

    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        check_suite(Self::ID, signature.suite)?;
        Self::verifying_key(public)?.verify(message, &signature.bytes)
    }

    seeded_kem::seeded_kem_methods!(
        seed: x_wing::DECAPSULATION_KEY_SIZE,
        randomness: ArrayN::<u8, { x_wing::ENCAPSULATION_RANDOMNESS_SIZE }>::default(),
        ciphertext: Ciphertext,
    );

    symmetric::symmetric_methods!();
}
