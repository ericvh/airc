use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ed25519_dalek::Signer;
use zeroize::Zeroizing;

use crate::suite::{check_suite, fixed};
use crate::{
    Digest, Entropy, Error, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result,
    SecretKey, Signature, Suite, SuiteId, SymmetricKey,
};

const KEM_CONTEXT: &str = "airc-crypto suite 0x0001 kem v1";

/// Suite `0x0001`: Ed25519, X25519, ChaCha20-Poly1305, BLAKE3.
///
/// The KEM is an ephemeral-static X25519 exchange. The shared secret is the
/// BLAKE3 key derivation of the DH output, the ephemeral public key, and the
/// recipient public key.
#[derive(Debug, Default, Clone, Copy)]
pub struct Classic;

impl Classic {
    /// Suite ID.
    pub const ID: SuiteId = SuiteId(0x0001);
}

fn kem_secret(
    dh: &x25519_dalek::SharedSecret,
    ephemeral: &[u8; 32],
    recipient: &[u8; 32],
) -> SymmetricKey {
    let mut hasher = blake3::Hasher::new_derive_key(KEM_CONTEXT);
    hasher.update(dh.as_bytes());
    hasher.update(ephemeral);
    hasher.update(recipient);
    SymmetricKey::new(Classic::ID, hasher.finalize().as_bytes().to_vec())
}

fn cipher(key: &SymmetricKey) -> Result<ChaCha20Poly1305> {
    check_suite(Classic::ID, key.suite)?;
    let key: Zeroizing<[u8; 32]> = Zeroizing::new(fixed("AEAD key", key.expose())?);
    Ok(ChaCha20Poly1305::new((&*key).into()))
}

impl Suite for Classic {
    fn id(&self) -> SuiteId {
        Self::ID
    }

    fn name(&self) -> &'static str {
        "Ed25519/X25519/ChaCha20-Poly1305/BLAKE3"
    }

    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)> {
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(&mut *seed)?;
        let secret = SecretKey::new(Self::ID, seed.to_vec());
        let public = self.sig_public(&secret)?;
        Ok((secret, public))
    }

    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey> {
        check_suite(Self::ID, secret.suite)?;
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(fixed("signing key", secret.expose())?);
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        Ok(PublicKey::new(
            Self::ID,
            key.verifying_key().to_bytes().to_vec(),
        ))
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        check_suite(Self::ID, secret.suite)?;
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(fixed("signing key", secret.expose())?);
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        Ok(Signature::new(
            Self::ID,
            key.sign(message).to_bytes().to_vec(),
        ))
    }

    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        check_suite(Self::ID, signature.suite)?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(&fixed("public key", &public.bytes)?)
            .map_err(|_| Error::InvalidKey)?;
        let signature =
            ed25519_dalek::Signature::from_bytes(&fixed("signature", &signature.bytes)?);
        key.verify_strict(message, &signature)
            .map_err(|_| Error::InvalidSignature)
    }

    fn hash(&self, parts: &[&[u8]]) -> Digest {
        let mut hasher = blake3::Hasher::new();
        for part in parts {
            hasher.update(part);
        }
        Digest::new(Self::ID, hasher.finalize().as_bytes().to_vec())
    }

    fn kem_keygen(&self, entropy: &mut dyn Entropy) -> Result<(KemSecretKey, KemPublicKey)> {
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(&mut *seed)?;
        let secret = KemSecretKey::new(Self::ID, seed.to_vec());
        let public = self.kem_public(&secret)?;
        Ok((secret, public))
    }

    fn kem_public(&self, secret: &KemSecretKey) -> Result<KemPublicKey> {
        check_suite(Self::ID, secret.suite)?;
        let secret =
            x25519_dalek::StaticSecret::from(fixed::<32>("KEM secret key", secret.expose())?);
        let public = x25519_dalek::PublicKey::from(&secret);
        Ok(KemPublicKey::new(Self::ID, public.as_bytes().to_vec()))
    }

    fn encapsulate(
        &self,
        recipient: &KemPublicKey,
        entropy: &mut dyn Entropy,
    ) -> Result<(KemCiphertext, SymmetricKey)> {
        check_suite(Self::ID, recipient.suite)?;
        let recipient_bytes: [u8; 32] = fixed("KEM public key", &recipient.bytes)?;
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(&mut *seed)?;
        let ephemeral = x25519_dalek::StaticSecret::from(*seed);
        let ephemeral_public = x25519_dalek::PublicKey::from(&ephemeral);
        let dh = ephemeral.diffie_hellman(&x25519_dalek::PublicKey::from(recipient_bytes));
        if !dh.was_contributory() {
            return Err(Error::InvalidKey);
        }
        let shared = kem_secret(&dh, ephemeral_public.as_bytes(), &recipient_bytes);
        Ok((
            KemCiphertext::new(Self::ID, ephemeral_public.as_bytes().to_vec()),
            shared,
        ))
    }

    fn decapsulate(
        &self,
        secret: &KemSecretKey,
        ciphertext: &KemCiphertext,
    ) -> Result<SymmetricKey> {
        check_suite(Self::ID, secret.suite)?;
        check_suite(Self::ID, ciphertext.suite)?;
        let ephemeral: [u8; 32] = fixed("KEM ciphertext", &ciphertext.bytes)?;
        let secret =
            x25519_dalek::StaticSecret::from(fixed::<32>("KEM secret key", secret.expose())?);
        let recipient = x25519_dalek::PublicKey::from(&secret);
        let dh = secret.diffie_hellman(&x25519_dalek::PublicKey::from(ephemeral));
        if !dh.was_contributory() {
            return Err(Error::InvalidKey);
        }
        Ok(kem_secret(&dh, &ephemeral, recipient.as_bytes()))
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
        let nonce: [u8; 12] = fixed("nonce", nonce)?;
        cipher(key)?
            .encrypt(
                Nonce::from_slice(&nonce),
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
        let nonce: [u8; 12] = fixed("nonce", nonce)?;
        cipher(key)?
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| Error::Decrypt)
    }

    fn derive_key(&self, context: &str, ikm: &[u8], len: usize) -> SymmetricKey {
        let mut hasher = blake3::Hasher::new_derive_key(context);
        hasher.update(ikm);
        let mut out = Zeroizing::new(vec![0u8; len]);
        hasher.finalize_xof().fill(&mut out);
        SymmetricKey::new(Self::ID, out.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SeededEntropy;

    #[test]
    fn sign_and_verify() {
        let suite = Classic;
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(b"a")).unwrap();
        let signature = suite.sign(&secret, b"message").unwrap();
        suite.verify(&public, b"message", &signature).unwrap();
        assert_eq!(
            suite.verify(&public, b"other", &signature),
            Err(Error::InvalidSignature)
        );
        let (_, other) = suite.sig_keygen(&mut SeededEntropy::new(b"b")).unwrap();
        assert_eq!(
            suite.verify(&other, b"message", &signature),
            Err(Error::InvalidSignature)
        );
    }

    #[test]
    fn rejects_foreign_suite_tags() {
        let suite = Classic;
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(b"a")).unwrap();
        let signature = suite.sign(&secret, b"m").unwrap();
        let foreign = PublicKey::new(SuiteId(2), public.bytes.clone());
        assert!(matches!(
            suite.verify(&foreign, b"m", &signature),
            Err(Error::SuiteMismatch { .. })
        ));
    }

    #[test]
    fn kem_round_trip() {
        let suite = Classic;
        let (secret, public) = suite.kem_keygen(&mut SeededEntropy::new(b"r")).unwrap();
        let (ciphertext, sent) = suite
            .encapsulate(&public, &mut SeededEntropy::new(b"e"))
            .unwrap();
        let received = suite.decapsulate(&secret, &ciphertext).unwrap();
        assert_eq!(sent.expose(), received.expose());
        assert_eq!(sent.expose().len(), suite.aead_key_len());

        let (wrong, _) = suite.kem_keygen(&mut SeededEntropy::new(b"w")).unwrap();
        let other = suite.decapsulate(&wrong, &ciphertext).unwrap();
        assert_ne!(sent.expose(), other.expose());
    }

    #[test]
    fn kem_rejects_low_order_point() {
        let suite = Classic;
        let zero = KemPublicKey::new(Classic::ID, vec![0u8; 32]);
        assert_eq!(
            suite
                .encapsulate(&zero, &mut SeededEntropy::new(b"e"))
                .err(),
            Some(Error::InvalidKey)
        );
    }

    #[test]
    fn aead_round_trip_and_tamper() {
        let suite = Classic;
        let key = suite.derive_key("airc-crypto test aead", b"ikm", suite.aead_key_len());
        let nonce = [7u8; 12];
        let mut ciphertext = suite.seal(&key, &nonce, b"aad", b"plaintext").unwrap();
        assert_eq!(
            suite.open(&key, &nonce, b"aad", &ciphertext).unwrap(),
            b"plaintext"
        );
        assert_eq!(
            suite.open(&key, &nonce, b"other", &ciphertext),
            Err(Error::Decrypt)
        );
        ciphertext[0] ^= 1;
        assert_eq!(
            suite.open(&key, &nonce, b"aad", &ciphertext),
            Err(Error::Decrypt)
        );
    }

    #[test]
    fn hash_is_concatenation() {
        let suite = Classic;
        assert_eq!(suite.hash(&[b"ab", b"c"]), suite.hash(&[b"abc"]));
        assert_ne!(suite.hash(&[b"abc"]), suite.hash(&[b"abd"]));
    }
}
