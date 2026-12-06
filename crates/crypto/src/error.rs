use crate::SuiteId;

/// Errors returned by suite operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// No suite with this ID is registered.
    #[error("unknown suite {0}")]
    UnknownSuite(SuiteId),
    /// An object tagged with one suite was passed to another.
    #[error("suite mismatch: expected {expected}, found {found}")]
    SuiteMismatch {
        /// Suite performing the operation.
        expected: SuiteId,
        /// Suite the object is tagged with.
        found: SuiteId,
    },
    /// A key, signature, nonce, or ciphertext has the wrong length.
    #[error("invalid {what} length: expected {expected}, found {found}")]
    InvalidLength {
        /// Kind of object.
        what: &'static str,
        /// Length the suite requires.
        expected: usize,
        /// Length supplied.
        found: usize,
    },
    /// Key bytes do not encode a valid key.
    #[error("invalid key")]
    InvalidKey,
    /// Signature verification failed.
    #[error("invalid signature")]
    InvalidSignature,
    /// AEAD authentication failed.
    #[error("decryption failed")]
    Decrypt,
    /// The entropy source failed.
    #[error("entropy source failed")]
    Entropy,
    /// A suite with this ID is already registered.
    #[error("suite {0} already registered")]
    DuplicateSuite(SuiteId),
}
