use ml_dsa::signature::{Keypair, Signer};
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa65, SigningKey, VerifyingKey};
use ml_kem::ml_kem_768::{Ciphertext, DecapsulationKey, EncapsulationKey};
use ml_kem::{Decapsulate, Key, KeyExport};
use zeroize::Zeroizing;

use super::symmetric;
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

    fn signing_key(secret: &SecretKey) -> Result<SigningKey<MlDsa65>> {
        check_suite(Self::ID, secret.suite)?;
        let seed = Zeroizing::new(ml_dsa::Seed::from(fixed("signing seed", secret.expose())?));
        Ok(SigningKey::from_seed(&seed))
    }

    fn decapsulation_key(secret: &KemSecretKey) -> Result<DecapsulationKey> {
        check_suite(Self::ID, secret.suite)?;
        let seed = Zeroizing::new(fixed::<64>("KEM seed", secret.expose())?);
        Ok(DecapsulationKey::from_seed((*seed).into()))
    }

    fn verifying_key_bytes(public: &PublicKey) -> Result<EncodedVerifyingKey<MlDsa65>> {
        check_suite(Self::ID, public.suite)?;
        EncodedVerifyingKey::<MlDsa65>::try_from(public.bytes.as_slice())
            .map_err(|_| Error::InvalidKey)
    }

    fn encapsulation_key(public: &KemPublicKey) -> Result<EncapsulationKey> {
        check_suite(Self::ID, public.suite)?;
        let encoded = Key::<EncapsulationKey>::try_from(public.bytes.as_slice())
            .map_err(|_| Error::InvalidKey)?;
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
        let key = Self::signing_key(secret)?.verifying_key().encode();
        Ok(PublicKey::new(Self::ID, key.to_vec()))
    }

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        Self::verifying_key_bytes(public).map(drop)
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        let signature = Self::signing_key(secret)?
            .try_sign(message)
            .map_err(|_| Error::InvalidSignature)?;
        Ok(Signature::new(Self::ID, signature.encode().to_vec()))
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

    fn hash(&self, parts: &[&[u8]]) -> Digest {
        symmetric::hash(Self::ID, parts)
    }

    fn kem_keygen(&self, entropy: &mut dyn Entropy) -> Result<(KemSecretKey, KemPublicKey)> {
        let mut seed = Zeroizing::new([0u8; 64]);
        entropy.fill(&mut *seed)?;
        let secret = KemSecretKey::new(Self::ID, seed.to_vec());
        let public = self.kem_public(&secret)?;
        Ok((secret, public))
    }

    fn kem_public(&self, secret: &KemSecretKey) -> Result<KemPublicKey> {
        let key = Self::decapsulation_key(secret)?;
        Ok(KemPublicKey::new(
            Self::ID,
            key.encapsulation_key().to_bytes().to_vec(),
        ))
    }

    fn validate_kem_key(&self, public: &KemPublicKey) -> Result<()> {
        Self::encapsulation_key(public).map(drop)
    }

    fn encapsulate(
        &self,
        recipient: &KemPublicKey,
        entropy: &mut dyn Entropy,
    ) -> Result<(KemCiphertext, SymmetricKey)> {
        let key = Self::encapsulation_key(recipient)?;
        // ML-KEM encapsulation consumes one fresh, uniformly random 32-byte
        // string. The caller supplies OS entropy outside simulations.
        let mut randomness = Zeroizing::new(ml_kem::B32::default());
        entropy.fill(randomness.as_mut_slice())?;
        let (ciphertext, shared) = key.encapsulate_deterministic(&randomness);
        let shared = Zeroizing::new(shared);
        Ok((
            KemCiphertext::new(Self::ID, ciphertext.to_vec()),
            SymmetricKey::new(Self::ID, shared.to_vec()),
        ))
    }

    fn decapsulate(
        &self,
        secret: &KemSecretKey,
        ciphertext: &KemCiphertext,
    ) -> Result<SymmetricKey> {
        check_suite(Self::ID, ciphertext.suite)?;
        let ciphertext =
            Ciphertext::try_from(ciphertext.bytes.as_slice()).map_err(|_| Error::Decrypt)?;
        let shared = Zeroizing::new(Self::decapsulation_key(secret)?.decapsulate(&ciphertext));
        Ok(SymmetricKey::new(Self::ID, shared.to_vec()))
    }

    fn aead_key_len(&self) -> usize {
        symmetric::KEY_BYTES
    }

    fn aead_nonce_len(&self) -> usize {
        symmetric::NONCE_BYTES
    }

    fn seal(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        symmetric::seal(Self::ID, key, nonce, aad, plaintext)
    }

    fn open(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>> {
        symmetric::open(Self::ID, key, nonce, aad, ciphertext)
    }

    fn derive_key(&self, context: &str, ikm: &[u8], len: usize) -> SymmetricKey {
        symmetric::derive_key(Self::ID, context, ikm, len)
    }
}
