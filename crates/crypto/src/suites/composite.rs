//! RFC 10073 ML-DSA-65 and ECDSA P-384 composite signatures.

use ml_dsa::{EncodedSignature, EncodedVerifyingKey, Keypair, MlDsa65, SigningKey, VerifyingKey};
use p384::ecdsa::VerifyingKey as P384VerifyingKey;
use p384::ecdsa::signature::Signer;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use p384::ecdsa::signature::Verifier;
use p384::ecdsa::{Signature as P384Signature, SigningKey as P384SigningKey};
use sha2::{Digest, Sha512};
use zeroize::Zeroizing;

use crate::suite::fixed;
use crate::{Entropy, Error, Result};

const PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const LABEL: &[u8] = b"COMPSIG-MLDSA65-ECDSA-P384-SHA512";
const ML_DSA_SEED_BYTES: usize = 32;
const P384_SCALAR_BYTES: usize = 48;
const SECRET_BYTES: usize = ML_DSA_SEED_BYTES + P384_SCALAR_BYTES;
const ML_DSA_KEY_BYTES: usize = 1952;
const P384_POINT_BYTES: usize = 97;
pub(super) const ML_DSA_SIGNATURE_BYTES: usize = 3309;
const MAX_P384_SIGNATURE_BYTES: usize = 104;
/// The longest composite signature: ML-DSA-65's and P-384's in DER.
pub(super) const SIGNATURE_BYTES: usize = ML_DSA_SIGNATURE_BYTES + MAX_P384_SIGNATURE_BYTES;

pub(super) fn generate_secret(entropy: &mut dyn Entropy) -> Result<Zeroizing<[u8; SECRET_BYTES]>> {
    let mut bytes = Zeroizing::new([0u8; SECRET_BYTES]);
    let (mldsa, p384) = bytes.split_at_mut(ML_DSA_SEED_BYTES);
    entropy.fill(mldsa)?;
    for _ in 0..128 {
        entropy.fill(p384)?;
        // Rejection sampling keeps the P-384 scalar uniform.
        if p384::SecretKey::from_slice(p384).is_ok() {
            return Ok(bytes);
        }
    }
    Err(Error::Entropy)
}

/// A decoded composite signing key with its encoded public key. Decoding
/// expands the ML-DSA seed and multiplies the P-384 base point; the suite
/// keeps the result with the secret key.
pub(super) struct Secret {
    mldsa: SigningKey<MlDsa65>,
    p384: P384SigningKey,
    public: Vec<u8>,
}

impl Secret {
    pub(super) fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != SECRET_BYTES {
            return Err(Error::InvalidKey);
        }
        let (mldsa, p384) = bytes.split_at(ML_DSA_SEED_BYTES);
        let p384 = P384SigningKey::from_slice(p384).map_err(|_| Error::InvalidKey)?;
        let seed = Zeroizing::new(ml_dsa::Seed::from(fixed("ML-DSA seed", mldsa)?));
        let mldsa = SigningKey::from_seed(&seed);
        let mut public = Vec::with_capacity(ML_DSA_KEY_BYTES + P384_POINT_BYTES);
        public.extend_from_slice(mldsa.verifying_key().encode().as_slice());
        public.extend_from_slice(p384.verifying_key().to_sec1_point(false).as_bytes());
        Ok(Self {
            mldsa,
            p384,
            public,
        })
    }

    /// The encoded public key: ML-DSA-65, then the uncompressed P-384 point.
    pub(super) fn public(&self) -> &[u8] {
        &self.public
    }

    pub(super) fn sign(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let message = signing_message(payload);
        let mldsa = self
            .mldsa
            .expanded_key()
            .sign_deterministic(&message, LABEL)
            .map_err(|_| Error::InvalidSignature)?;
        let p384: P384Signature = self
            .p384
            .try_sign(&message)
            .map_err(|_| Error::InvalidSignature)?;
        // Low S gives each signature one encoding from this signer.
        // Verification accepts either S, as RFC 10073 does.
        let p384 = p384.normalize_s().to_der();
        let mut bytes = Vec::with_capacity(ML_DSA_SIGNATURE_BYTES + p384.as_bytes().len());
        bytes.extend_from_slice(mldsa.encode().as_slice());
        bytes.extend_from_slice(p384.as_bytes());
        Ok(bytes)
    }
}

/// The P-384 verifying key in the form the verifier uses: AWS-LC's parsed
/// key on native targets, about four times faster than `p384` (ADR 0089);
/// `p384` in the browser, where AWS-LC does not build.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
type P384Verifier = aws_lc_rs::signature::ParsedPublicKey;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type P384Verifier = P384VerifyingKey;

pub(super) struct Public {
    mldsa: VerifyingKey<MlDsa65>,
    p384: P384Verifier,
}

impl Public {
    pub(super) fn decode(bytes: &[u8]) -> Result<Self> {
        let (mldsa, p384) = Self::split(bytes)?;
        Ok(Self {
            mldsa: VerifyingKey::decode(&mldsa),
            p384: p384_verifier(&bytes[ML_DSA_KEY_BYTES..], p384)?,
        })
    }

    /// Applies the checks of [`Public::decode`] without expanding the
    /// ML-DSA key: every encoding of the right length decodes, and the
    /// expansion costs more than the P-384 point check.
    pub(super) fn validate(bytes: &[u8]) -> Result<()> {
        Self::split(bytes).map(drop)
    }

    fn split(bytes: &[u8]) -> Result<(EncodedVerifyingKey<MlDsa65>, P384VerifyingKey)> {
        if bytes.len() != ML_DSA_KEY_BYTES + P384_POINT_BYTES {
            return Err(Error::InvalidKey);
        }
        let (mldsa, p384) = bytes.split_at(ML_DSA_KEY_BYTES);
        if p384[0] != 4 {
            return Err(Error::InvalidKey);
        }
        let p384 = P384VerifyingKey::from_sec1_bytes(p384).map_err(|_| Error::InvalidKey)?;
        let mldsa =
            EncodedVerifyingKey::<MlDsa65>::try_from(mldsa).map_err(|_| Error::InvalidKey)?;
        Ok((mldsa, p384))
    }

    pub(super) fn verify(&self, payload: &[u8], bytes: &[u8]) -> Result<()> {
        let (mldsa, p384) = bytes
            .split_at_checked(ML_DSA_SIGNATURE_BYTES)
            .ok_or(Error::InvalidSignature)?;
        if p384.len() > MAX_P384_SIGNATURE_BYTES {
            return Err(Error::InvalidSignature);
        }
        let mldsa = EncodedSignature::<MlDsa65>::try_from(mldsa)
            .ok()
            .and_then(|encoded| ml_dsa::Signature::<MlDsa65>::decode(&encoded))
            .ok_or(Error::InvalidSignature)?;
        let p384_signature = P384Signature::from_der(p384).map_err(|_| Error::InvalidSignature)?;
        if p384_signature.to_der().as_bytes() != p384 {
            return Err(Error::InvalidSignature);
        }
        let message = signing_message(payload);
        if !self.mldsa.verify_with_context(&message, LABEL, &mldsa) {
            return Err(Error::InvalidSignature);
        }
        verify_p384(&self.p384, &message, p384, &p384_signature)
    }
}

/// The verifier of the uncompressed point `point`, which `checked` decoded.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn p384_verifier(point: &[u8], _checked: P384VerifyingKey) -> Result<P384Verifier> {
    aws_lc_rs::signature::ParsedPublicKey::new(&aws_lc_rs::signature::ECDSA_P384_SHA384_ASN1, point)
        .map_err(|_| Error::InvalidKey)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn p384_verifier(_point: &[u8], checked: P384VerifyingKey) -> Result<P384Verifier> {
    Ok(checked)
}

/// Verifies the ECDSA P-384 signature over SHA-384 of `message`, given as
/// its canonical DER encoding `der` and as decoded by `p384`.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn verify_p384(
    key: &P384Verifier,
    message: &[u8],
    der: &[u8],
    _decoded: &P384Signature,
) -> Result<()> {
    key.verify_sig(message, der)
        .map_err(|_| Error::InvalidSignature)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn verify_p384(
    key: &P384Verifier,
    message: &[u8],
    _der: &[u8],
    decoded: &P384Signature,
) -> Result<()> {
    key.verify(message, decoded)
        .map_err(|_| Error::InvalidSignature)
}

fn signing_message(payload: &[u8]) -> Vec<u8> {
    // AiRC supplies an already domain-framed payload and uses an empty
    // application context. Pure ML-DSA gets the separate RFC algorithm label.
    let mut message = Vec::with_capacity(PREFIX.len() + LABEL.len() + 1 + 64);
    message.extend_from_slice(PREFIX);
    message.extend_from_slice(LABEL);
    message.push(0);
    message.extend_from_slice(&Sha512::digest(payload));
    message
}
