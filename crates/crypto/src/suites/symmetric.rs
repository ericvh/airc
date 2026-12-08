use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use zeroize::Zeroizing;

use crate::suite::{check_suite, fixed};
use crate::{Digest, Error, Result, SuiteId, SymmetricKey};

pub(super) const KEY_BYTES: usize = 32;
pub(super) const NONCE_BYTES: usize = 12;

/// The [`Suite`](crate::Suite) methods every suite takes from this module:
/// BLAKE3 hashing and key derivation, and ChaCha20-Poly1305 sealing, under
/// the implementing suite's `ID`.
macro_rules! symmetric_methods {
    () => {
        fn hash(&self, parts: &[&[u8]]) -> Digest {
            symmetric::hash(Self::ID, parts)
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
    };
}
pub(super) use symmetric_methods;

pub(super) fn hash(suite: SuiteId, parts: &[&[u8]]) -> Digest {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    Digest::new(suite, hasher.finalize().as_bytes().to_vec())
}

pub(super) fn derive_key(suite: SuiteId, context: &str, ikm: &[u8], len: usize) -> SymmetricKey {
    let mut hasher = blake3::Hasher::new_derive_key(context);
    hasher.update(ikm);
    let mut out = Zeroizing::new(vec![0u8; len]);
    hasher.finalize_xof().fill(&mut out);
    SymmetricKey::new(suite, out.to_vec())
}

fn cipher(suite: SuiteId, key: &SymmetricKey) -> Result<ChaCha20Poly1305> {
    check_suite(suite, key.suite)?;
    let key = Zeroizing::new(fixed::<KEY_BYTES>("AEAD key", key.expose())?);
    Ok(ChaCha20Poly1305::new((&*key).into()))
}

pub(super) fn seal(
    suite: SuiteId,
    key: &SymmetricKey,
    nonce: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let nonce = fixed::<NONCE_BYTES>("nonce", nonce)?;
    cipher(suite, key)?
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}

pub(super) fn open(
    suite: SuiteId,
    key: &SymmetricKey,
    nonce: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>> {
    let nonce = fixed::<NONCE_BYTES>("nonce", nonce)?;
    cipher(suite, key)?
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}
