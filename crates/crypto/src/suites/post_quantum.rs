use ml_dsa::signature::{Keypair, Signer};
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa65, SigningKey, VerifyingKey};
use ml_kem::ml_kem_768::{Ciphertext, DecapsulationKey, EncapsulationKey};
use ml_kem::{Decapsulate, Key, KeyExport};
use zeroize::Zeroizing;

use super::{seeded_kem, symmetric};
use crate::suite::{check_suite, fixed};
use crate::{
    Digest, Entropy, Error, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result,
    SecretKey, Signature, Suite, SuiteId, SymmetricKey,
};

/// Suite `0x0002`: ML-DSA-65, ML-KEM-768, ChaCha20-Poly1305, and BLAKE3.
#[derive(Clone, Copy, Debug, Default)]
pub struct PostQuantum;

impl PostQuantum {
    /// Suite ID.
    pub const ID: SuiteId = SuiteId(0x0002);

    /// The expanded key of `secret` and its encoded verification key,
    /// derived on the key's first use and kept with it.
    fn signing_key(secret: &SecretKey) -> Result<&(SigningKey<MlDsa65>, Vec<u8>)> {
        check_suite(Self::ID, secret.suite)?;
        secret.prepared(|bytes| {
            let seed = Zeroizing::new(ml_dsa::Seed::from(fixed("signing seed", bytes)?));
            let key = SigningKey::from_seed(&seed);
            let public = key.verifying_key().encode().to_vec();
            Ok((key, public))
        })
    }

    /// The decapsulation key derived from the seed on its first use and
    /// kept with it, zeroized on drop (ADR 0089).
    fn decapsulation_key(secret: &KemSecretKey) -> Result<&DecapsulationKey> {
        check_suite(Self::ID, secret.suite)?;
        secret.prepared(|seed| {
            let seed = Zeroizing::new(fixed::<64>("KEM seed", seed)?);
            Ok(DecapsulationKey::from_seed((*seed).into()))
        })
    }

    fn verifying_key_bytes(public: &PublicKey) -> Result<EncodedVerifyingKey<MlDsa65>> {
        check_suite(Self::ID, public.suite)?;
        EncodedVerifyingKey::<MlDsa65>::try_from(&public.bytes[..]).map_err(|_| Error::InvalidKey)
    }

    fn encapsulation_key(public: &KemPublicKey) -> Result<EncapsulationKey> {
        check_suite(Self::ID, public.suite)?;
        let encoded =
            Key::<EncapsulationKey>::try_from(&public.bytes[..]).map_err(|_| Error::InvalidKey)?;
        EncapsulationKey::new(&encoded).map_err(|_| Error::InvalidKey)
    }
}

impl Suite for PostQuantum {
    fn id(&self) -> SuiteId {
        Self::ID
    }

    fn name(&self) -> &'static str {
        "ML-DSA-65/ML-KEM-768/ChaCha20-Poly1305/BLAKE3"
    }

    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)> {
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(&mut *seed)?;
        let secret = SecretKey::new(Self::ID, seed.to_vec());
        let public = self.sig_public(&secret)?;
        Ok((secret, public))
    }

    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey> {
        let (_, public) = Self::signing_key(secret)?;
        Ok(PublicKey::new(Self::ID, public.clone()))
    }

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        Self::verifying_key_bytes(public).map(drop)
    }

    fn signature_len(&self) -> usize {
        super::composite::ML_DSA_SIGNATURE_BYTES
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        let (key, _) = Self::signing_key(secret)?;
        let signature = key.try_sign(message).map_err(|_| Error::InvalidSignature)?;
        Ok(Signature::new(Self::ID, signature.encode().to_vec()))
    }

    fn sign_as(
        &self,
        secret: &SecretKey,
        signer: &PublicKey,
        message: &[u8],
    ) -> Result<Option<Signature>> {
        let (_, public) = Self::signing_key(secret)?;
        if signer.suite != Self::ID || public[..] != signer.bytes[..] {
            return Ok(None);
        }
        self.sign(secret, message).map(Some)
    }

    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        check_suite(Self::ID, signature.suite)?;
        let encoded = Self::verifying_key_bytes(public)?;
        let signature = EncodedSignature::<MlDsa65>::try_from(signature.bytes.as_slice())
            .ok()
            .and_then(|encoded| ml_dsa::Signature::<MlDsa65>::decode(&encoded))
            .ok_or(Error::InvalidSignature)?;
        if VerifyingKey::decode(&encoded).verify_with_context(message, &[], &signature) {
            Ok(())
        } else {
            Err(Error::InvalidSignature)
        }
    }

    seeded_kem::seeded_kem_methods!(
        seed: 64,
        randomness: ml_kem::B32::default(),
        ciphertext: Ciphertext,
    );

    symmetric::symmetric_methods!();
}
