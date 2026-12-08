use ed25519_dalek::Signer;
use zeroize::Zeroizing;

use super::symmetric;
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

fn canonical_field_encoding(bytes: &[u8; 32]) -> bool {
    const MODULUS: [u8; 32] = {
        let mut modulus = [0xff; 32];
        modulus[0] = 0xed;
        modulus[31] = 0x7f;
        modulus
    };
    bytes.iter().rev().lt(MODULUS.iter().rev())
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

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        let encoded = fixed("public key", &public.bytes)?;
        let key =
            ed25519_dalek::VerifyingKey::from_bytes(&encoded).map_err(|_| Error::InvalidKey)?;
        let mut coordinate = encoded;
        coordinate[31] &= 0x7f;
        if key.is_weak() || !canonical_field_encoding(&coordinate) {
            return Err(Error::InvalidKey);
        }
        Ok(())
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        check_suite(Self::ID, secret.suite)?;
        let key = signing_key(secret)?;
        Ok(Signature::new(
            Self::ID,
            key.sign(message).to_bytes().to_vec(),
        ))
    }

    fn sign_as(
        &self,
        secret: &SecretKey,
        signer: &PublicKey,
        message: &[u8],
    ) -> Result<Option<Signature>> {
        check_suite(Self::ID, secret.suite)?;
        let key = signing_key(secret)?;
        if signer.suite != Self::ID || key.verifying_key().as_bytes()[..] != signer.bytes[..] {
            return Ok(None);
        }
        Ok(Some(Signature::new(
            Self::ID,
            key.sign(message).to_bytes().to_vec(),
        )))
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

    fn validate_kem_key(&self, public: &KemPublicKey) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        let encoded = fixed("KEM public key", &public.bytes)?;
        // The X25519 primitive accepts aliases. Key histories compare canonical
        // encodings and require a point that contributes to the shared secret.
        if !canonical_field_encoding(&encoded) || x25519_dalek::x25519([0; 32], encoded) == [0; 32]
        {
            return Err(Error::InvalidKey);
        }
        Ok(())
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

    symmetric::symmetric_methods!();
}

/// The key pair of `secret`, derived on the key's first use and kept with it:
/// the public key, which the signature and the signer comparison need, costs
/// a base-point multiplication.
fn signing_key(secret: &SecretKey) -> Result<&ed25519_dalek::SigningKey> {
    secret.prepared(|bytes| {
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(fixed("signing key", bytes)?);
        Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
    })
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
    fn a_kept_key_pair_signs_as_the_derived_one() {
        let suite = Classic;
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(b"a")).unwrap();
        let fresh = SecretKey::new(secret.suite, secret.expose().to_vec());
        let first = suite.sign_as(&secret, &public, b"m").unwrap().unwrap();
        assert_eq!(
            suite.sign_as(&secret, &public, b"m").unwrap(),
            Some(first.clone())
        );
        assert_eq!(suite.sign(&secret.clone(), b"m").unwrap(), first);
        assert_eq!(suite.sign(&fresh, b"m").unwrap(), first);
        let (_, other) = suite.sig_keygen(&mut SeededEntropy::new(b"b")).unwrap();
        assert_eq!(suite.sign_as(&secret, &other, b"m").unwrap(), None);
        assert!(matches!(
            secret.prepared(|_| Ok(0u8)),
            Err(Error::InvalidKey)
        ));
    }

    #[test]
    fn rejects_foreign_suite_tags() {
        let suite = Classic;
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(b"a")).unwrap();
        let signature = suite.sign(&secret, b"m").unwrap();
        let foreign = PublicKey::new(SuiteId(2), public.bytes.to_vec());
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
