/// Errors from encoding, signing, and stateless validation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A suite operation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
    /// The value could not be encoded.
    #[error("encode: {0}")]
    Encode(String),
    /// The bytes do not decode to the expected type.
    #[error("decode: {0}")]
    Decode(String),
    /// The bytes decode but are not the canonical encoding of the value.
    #[error("non-canonical encoding")]
    NonCanonical,
    /// A size limit from [`crate::limits`] is exceeded.
    #[error("{what} too large: limit {max}, found {found}")]
    TooLarge {
        /// Limited quantity.
        what: &'static str,
        /// Limit.
        max: usize,
        /// Observed value.
        found: usize,
    },
    /// The signing key is not the key the object names as its signer.
    #[error("secret key does not match the declared signer")]
    SignerMismatch,
    /// The object violates a structural rule.
    #[error("invalid: {0}")]
    Invalid(&'static str),
    /// A delegation chain does not establish the claimed principal.
    #[error("delegation chain: {0}")]
    Chain(&'static str),
}
