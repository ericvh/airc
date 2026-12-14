use crate::{
    Digest, Entropy, Error, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result,
    SecretKey, Signature, SuiteId, SymmetricKey,
};

/// One fixed combination of signature scheme, KEM, AEAD, hash, and KDF.
///
/// Implementations reject any input tagged with a different [`SuiteId`].
pub trait Suite: Send + Sync {
    /// Identifier carried by every object this suite produces.
    fn id(&self) -> SuiteId;

    /// Human-readable name, for diagnostics.
    fn name(&self) -> &'static str;

    /// Generates a signing key pair.
    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)>;

    /// Derives the verification key of `secret`.
    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey>;

    /// Applies the suite's verification-key structure and encoding checks.
    fn validate_signing_key(&self, public: &PublicKey) -> Result<()>;

    /// Signs `message`.
    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature>;

    /// Signs `message` as `signer`: `None`, and no signature, unless
    /// `signer` is the verification key of `secret`. A suite whose key
    /// derivation is costly derives the key pair once for both.
    fn sign_as(
        &self,
        secret: &SecretKey,
        signer: &PublicKey,
        message: &[u8],
    ) -> Result<Option<Signature>> {
        if self.sig_public(secret)? != *signer {
            return Ok(None);
        }
        self.sign(secret, message).map(Some)
    }

    /// Verifies `signature` over `message`.
    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()>;

    /// The length of the longest signature this suite makes.
    fn signature_len(&self) -> usize;

    /// Hashes the concatenation of `parts`. Callers frame the parts.
    fn hash(&self, parts: &[&[u8]]) -> Digest;

    /// Generates a KEM key pair.
    fn kem_keygen(&self, entropy: &mut dyn Entropy) -> Result<(KemSecretKey, KemPublicKey)>;

    /// Derives the encapsulation key of `secret`.
    fn kem_public(&self, secret: &KemSecretKey) -> Result<KemPublicKey>;

    /// Applies the suite's encapsulation-key structure and encoding checks.
    fn validate_kem_key(&self, public: &KemPublicKey) -> Result<()>;

    /// Produces a shared secret and its encapsulation for `recipient`.
    fn encapsulate(
        &self,
        recipient: &KemPublicKey,
        entropy: &mut dyn Entropy,
    ) -> Result<(KemCiphertext, SymmetricKey)>;

    /// Recovers the shared secret from `ciphertext`.
    fn decapsulate(
        &self,
        secret: &KemSecretKey,
        ciphertext: &KemCiphertext,
    ) -> Result<SymmetricKey>;

    /// AEAD key length in bytes. KEM shared secrets have this length.
    fn aead_key_len(&self) -> usize;

    /// AEAD nonce length in bytes.
    fn aead_nonce_len(&self) -> usize;

    /// Encrypts `plaintext`, authenticating `aad`. A nonce must not repeat
    /// under one key.
    fn seal(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>>;

    /// Decrypts `ciphertext` and checks `aad`.
    fn open(
        &self,
        key: &SymmetricKey,
        nonce: &[u8],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>>;

    /// Derives `len` bytes of key material from `ikm` under `context`.
    ///
    /// `context` is a fixed, globally unique string naming the use.
    fn derive_key(&self, context: &str, ikm: &[u8], len: usize) -> SymmetricKey;
}

/// Returns an error unless `found` equals `expected`.
pub(crate) fn check_suite(expected: SuiteId, found: SuiteId) -> Result<()> {
    if expected == found {
        Ok(())
    } else {
        Err(Error::SuiteMismatch { expected, found })
    }
}

/// Converts `bytes` to a fixed-size array or reports the length error.
pub(crate) fn fixed<const N: usize>(what: &'static str, bytes: &[u8]) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| Error::InvalidLength {
        what,
        expected: N,
        found: bytes.len(),
    })
}
