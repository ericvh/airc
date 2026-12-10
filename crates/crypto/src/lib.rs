//! Cipher-suite abstraction.
//!
//! A [`Suite`] bundles a signature scheme, a KEM, an AEAD, a hash, and a KDF
//! under one [`SuiteId`]. Keys, signatures, digests, and ciphertexts carry the
//! suite ID they belong to, so no caller assumes a length or an algorithm.
//!
//! Suites are never negotiated. A channel pins one suite at creation and every
//! object in that channel must carry the same ID.

pub mod bytes;
mod entropy;
mod error;
mod fingerprint;
mod registry;
mod suite;
pub mod suites;
mod types;

#[cfg(any(test, feature = "test-utils"))]
pub use entropy::SeededEntropy;
pub use entropy::{Entropy, OsEntropy};
pub use error::Error;
pub use fingerprint::{CompactSecret, KeyFingerprint};
pub use registry::Registry;
pub use suite::Suite;
pub use types::{
    Digest, DigestBytes, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, SecretKey,
    Signature, SuiteId, SymmetricKey,
};

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;
