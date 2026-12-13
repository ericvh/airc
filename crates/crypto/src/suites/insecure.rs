//! Toy suite for tests of suite-agnostic code. Provides no security.
//!
//! The "public" key equals the secret key, so anyone can forge signatures.
//! Lengths differ from every production suite: 16-byte keys, 24-byte
//! signatures, 48-byte digests, 8-byte KEM ciphertexts.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

use crate::suite::{check_suite, fixed};
use crate::{
    Digest, Entropy, Error, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result,
    SecretKey, Signature, Suite, SuiteId, SymmetricKey,
};

/// Suite `0xFFFF`. Test use only.
#[derive(Debug, Default, Clone, Copy)]
pub struct Insecure;

impl Insecure {
    /// Suite ID.
    pub const ID: SuiteId = SuiteId(0xFFFF);
}

fn xof(context: &str, parts: &[&[u8]], len: usize) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new_derive_key(context);
    for part in parts {
        hasher.update(part);
    }
    let mut out = vec![0u8; len];
    hasher.finalize_xof().fill(&mut out);
    out
}

fn tag(key: &[u8], message: &[u8]) -> Vec<u8> {
    xof("airc-crypto insecure sig", &[key, message], 24)
}

impl Suite for Insecure {
    fn id(&self) -> SuiteId {
        Self::ID
    }

    fn name(&self) -> &'static str {
        "insecure test suite"
    }

    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)> {
        let mut key = [0u8; 16];
        entropy.fill(&mut key)?;
        Ok((
            SecretKey::new(Self::ID, key.to_vec()),
            PublicKey::new(Self::ID, key.to_vec()),
        ))
    }

    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey> {
        check_suite(Self::ID, secret.suite)?;
        let key: [u8; 16] = fixed("signing key", secret.expose())?;
        Ok(PublicKey::new(Self::ID, key.to_vec()))
    }

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        fixed::<16>("public key", &public.bytes).map(drop)
    }

    fn signature_len(&self) -> usize {
        24
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        check_suite(Self::ID, secret.suite)?;
        let key: [u8; 16] = fixed("signing key", secret.expose())?;
        Ok(Signature::new(Self::ID, tag(&key, message)))
    }

    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        check_suite(Self::ID, signature.suite)?;
        let key: [u8; 16] = fixed("public key", &public.bytes)?;
        if tag(&key, message) == signature.bytes {
            Ok(())
        } else {
            Err(Error::InvalidSignature)
        }
    }

    fn hash(&self, parts: &[&[u8]]) -> Digest {
        Digest::new(Self::ID, xof("airc-crypto insecure hash", parts, 48))
    }

    fn kem_keygen(&self, entropy: &mut dyn Entropy) -> Result<(KemSecretKey, KemPublicKey)> {
        let mut key = [0u8; 16];
        entropy.fill(&mut key)?;
        Ok((
            KemSecretKey::new(Self::ID, key.to_vec()),
            KemPublicKey::new(Self::ID, key.to_vec()),
        ))
    }

    fn kem_public(&self, secret: &KemSecretKey) -> Result<KemPublicKey> {
        check_suite(Self::ID, secret.suite)?;
        Ok(KemPublicKey::new(Self::ID, secret.expose().to_vec()))
    }

    fn validate_kem_key(&self, public: &KemPublicKey) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        fixed::<16>("KEM public key", &public.bytes).map(drop)
    }

    fn encapsulate(
        &self,
        recipient: &KemPublicKey,
        entropy: &mut dyn Entropy,
    ) -> Result<(KemCiphertext, SymmetricKey)> {
        check_suite(Self::ID, recipient.suite)?;
        let mut ciphertext = [0u8; 8];
        entropy.fill(&mut ciphertext)?;
        let shared = xof(
            "airc-crypto insecure kem",
            &[&recipient.bytes, &ciphertext],
            32,
        );
        Ok((
            KemCiphertext::new(Self::ID, ciphertext.to_vec()),
            SymmetricKey::new(Self::ID, shared),
        ))
    }

    fn decapsulate(
        &self,
        secret: &KemSecretKey,
        ciphertext: &KemCiphertext,
    ) -> Result<SymmetricKey> {
        check_suite(Self::ID, secret.suite)?;
        check_suite(Self::ID, ciphertext.suite)?;
        let shared = xof(
            "airc-crypto insecure kem",
            &[secret.expose(), &ciphertext.bytes],
            32,
        );
        Ok(SymmetricKey::new(Self::ID, shared))
    }

    fn aead_key_len(&self) -> usize {
        32
    }

    fn aead_nonce_len(&self) -> usize {
        12
    }

    fn seal(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        check_suite(Self::ID, key.suite)?;
        let key: [u8; 32] = fixed("AEAD key", key.expose())?;
        let nonce: [u8; 12] = fixed("nonce", nonce)?;
        ChaCha20Poly1305::new((&key).into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| Error::Decrypt)
    }

    fn open(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>> {
        check_suite(Self::ID, key.suite)?;
        let key: [u8; 32] = fixed("AEAD key", key.expose())?;
        let nonce: [u8; 12] = fixed("nonce", nonce)?;
        ChaCha20Poly1305::new((&key).into())
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| Error::Decrypt)
    }

    fn derive_key(&self, context: &str, ikm: &[u8], len: usize) -> SymmetricKey {
        SymmetricKey::new(Self::ID, xof(context, &[ikm], len))
    }
}
