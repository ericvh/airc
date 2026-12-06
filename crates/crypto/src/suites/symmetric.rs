use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use zeroize::Zeroizing;

use crate::suite::{check_suite, fixed};
use crate::{Digest, Error, Result, SuiteId, SymmetricKey};

pub(super) const KEY_BYTES: usize = 32;
pub(super) const NONCE_BYTES: usize = 12;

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
            Nonce::from_slice(&nonce),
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
            Nonce::from_slice(&nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}
