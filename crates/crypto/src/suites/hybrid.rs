//! Suite `0x0003`: composite ML-DSA-65 and ECDSA P-384 signatures with
//! X-Wing recipient encapsulation (ADR 0031).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use x_wing::kem::common::array::ArrayN;
use x_wing::kem::{Decapsulator, Key, KeyExport, KeyInit, TryDecapsulate};
use x_wing::{Ciphertext, DecapsulationKeyRejectNonContrib, EncapsulationKey};
use zeroize::Zeroizing;

use super::{composite, seeded_kem, symmetric};
use crate::suite::{check_suite, fixed};
use crate::{
    Digest, Entropy, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Result, SecretKey,
    Signature, Suite, SuiteId, SymmetricKey,
};

/// Most decoded verifying keys kept. A key is about 2 KB encoded and
/// decoded; when the bound is reached all are dropped and decoded again
/// as they are used.
const MAX_VERIFYING_KEYS: usize = 1_024;

/// Decoded verifying keys by their encoding.
type VerifyingKeys = Mutex<HashMap<Arc<[u8]>, Arc<composite::Public>>>;

/// Decoded verifying keys, shared by every use of the suite in the
/// process. Public keys only.
static VERIFYING_KEYS: OnceLock<VerifyingKeys> = OnceLock::new();

/// Suite `0x0003`: RFC 10073 `id-MLDSA65-ECDSA-P384-SHA512` signatures,
/// X-Wing (CFRG draft -04) encapsulation, ChaCha20-Poly1305, and BLAKE3.
///
/// The ECDSA component signs with low S and verifies either S, as RFC
/// 10073 does. Decapsulation rejects a ciphertext whose X25519 share gives
/// a non-contributory result.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hybrid;

impl Hybrid {
    /// Suite ID.
    pub const ID: SuiteId = SuiteId(0x0003);

    /// The decoded key pair of `secret`, derived on the key's first use and
    /// kept with it: decoding costs about as much as an ML-DSA signature.
    fn signing_key(secret: &SecretKey) -> Result<&composite::Secret> {
        check_suite(Self::ID, secret.suite)?;
        secret.prepared(composite::Secret::decode)
    }

    /// The decoded verifying key of `public`, kept in [`VERIFYING_KEYS`]:
    /// decoding expands the ML-DSA matrix and decompresses the P-384
    /// point, and an author's entries arrive together (ADR 0089).
    fn verifying_key(public: &PublicKey) -> Result<Arc<composite::Public>> {
        check_suite(Self::ID, public.suite)?;
        let keys = VERIFYING_KEYS.get_or_init(Mutex::default);
        if let Some(decoded) = keys.lock().expect("verifying keys").get(&public.bytes) {
            return Ok(Arc::clone(decoded));
        }
        let decoded = Arc::new(composite::Public::decode(&public.bytes)?);
        let mut held = keys.lock().expect("verifying keys");
        if held.len() >= MAX_VERIFYING_KEYS {
            held.clear();
        }
        held.insert(Arc::clone(&public.bytes), Arc::clone(&decoded));
        Ok(decoded)
    }

    /// The decapsulation key derived from the seed on its first use and
    /// kept with it, zeroized on drop (ADR 0089).
    fn decapsulation_key(secret: &KemSecretKey) -> Result<&DecapsulationKeyRejectNonContrib> {
        check_suite(Self::ID, secret.suite)?;
        secret.prepared(|seed| {
            let seed = Zeroizing::new(Key::<DecapsulationKeyRejectNonContrib>::from(fixed(
                "X-Wing seed",
                seed,
            )?));
            Ok(DecapsulationKeyRejectNonContrib::new(&seed))
        })
    }

    fn encapsulation_key(public: &KemPublicKey) -> Result<EncapsulationKey> {
        check_suite(Self::ID, public.suite)?;
        EncapsulationKey::try_from(public.bytes.as_slice()).map_err(|_| crate::Error::InvalidKey)
    }
}

impl Suite for Hybrid {
    fn id(&self) -> SuiteId {
        Self::ID
    }

    fn name(&self) -> &'static str {
        "ML-DSA-65+ECDSA-P-384/X-Wing/ChaCha20-Poly1305/BLAKE3"
    }

    fn sig_keygen(&self, entropy: &mut dyn Entropy) -> Result<(SecretKey, PublicKey)> {
        let seed = composite::generate_secret(entropy)?;
        let secret = SecretKey::new(Self::ID, seed.to_vec());
        let public = self.sig_public(&secret)?;
        Ok((secret, public))
    }

    fn sig_public(&self, secret: &SecretKey) -> Result<PublicKey> {
        Ok(PublicKey::new(
            Self::ID,
            Self::signing_key(secret)?.public().to_vec(),
        ))
    }

    fn validate_signing_key(&self, public: &PublicKey) -> Result<()> {
        check_suite(Self::ID, public.suite)?;
        composite::Public::validate(&public.bytes)
    }

    fn sign(&self, secret: &SecretKey, message: &[u8]) -> Result<Signature> {
        Ok(Signature::new(
            Self::ID,
            Self::signing_key(secret)?.sign(message)?,
        ))
    }

    fn signature_len(&self) -> usize {
        super::composite::SIGNATURE_BYTES
    }

    fn sign_as(
        &self,
        secret: &SecretKey,
        signer: &PublicKey,
        message: &[u8],
    ) -> Result<Option<Signature>> {
        let key = Self::signing_key(secret)?;
        if signer.suite != Self::ID || key.public() != &signer.bytes[..] {
            return Ok(None);
        }
        Ok(Some(Signature::new(Self::ID, key.sign(message)?)))
    }

    fn verify(&self, public: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        check_suite(Self::ID, signature.suite)?;
        Self::verifying_key(public)?.verify(message, &signature.bytes)
    }

    seeded_kem::seeded_kem_methods!(
        seed: x_wing::DECAPSULATION_KEY_SIZE,
        randomness: ArrayN::<u8, { x_wing::ENCAPSULATION_RANDOMNESS_SIZE }>::default(),
        ciphertext: Ciphertext,
        decapsulate: fallible,
    );

    symmetric::symmetric_methods!();
}
