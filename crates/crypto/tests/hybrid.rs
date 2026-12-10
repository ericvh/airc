//! Interoperability and encoding tests for the hybrid suite `0x0003`.

use airc_crypto::suites::Hybrid;
use airc_crypto::{
    Entropy, Error, KemCiphertext, KemPublicKey, PublicKey, Registry, Result, SecretKey, Signature,
    Suite,
};
use p384::ecdsa::Signature as P384Signature;
use p384::elliptic_curve::scalar::IsHigh;

/// Deterministic bytes from a counter and a label, through the suite hash.
struct CountingEntropy(&'static [u8], u64);

impl Entropy for CountingEntropy {
    fn fill(&mut self, destination: &mut [u8]) -> Result<()> {
        for chunk in destination.chunks_mut(32) {
            self.1 += 1;
            let block = Hybrid.hash(&[self.0, &self.1.to_le_bytes()]);
            chunk.copy_from_slice(&block.bytes[..chunk.len()]);
        }
        Ok(())
    }
}

struct FixedEntropy<'a>(&'a [u8]);

impl Entropy for FixedEntropy<'_> {
    fn fill(&mut self, destination: &mut [u8]) -> Result<()> {
        let (sample, rest) = self
            .0
            .split_at_checked(destination.len())
            .ok_or(Error::Entropy)?;
        destination.copy_from_slice(sample);
        self.0 = rest;
        Ok(())
    }
}

fn check_xwing_vectors(bytes: &[u8], expected_records: usize) {
    assert_eq!(bytes.len(), expected_records * 2464);
    // Seed, coins, public key, ciphertext, shared secret.
    for vector in bytes.as_chunks::<2464>().0 {
        let (seed, vector) = vector.split_at(32);
        let (coins, vector) = vector.split_at(64);
        let (public, vector) = vector.split_at(1216);
        let (ciphertext, shared) = vector.split_at(1120);
        let mut seed_source = FixedEntropy(seed);
        let (secret, key) = Hybrid.kem_keygen(&mut seed_source).unwrap();
        assert!(seed_source.0.is_empty());
        assert_eq!(key.bytes, public);

        let mut coin_source = FixedEntropy(coins);
        let (encapsulation, sender) = Hybrid.encapsulate(&key, &mut coin_source).unwrap();
        assert!(coin_source.0.is_empty());
        assert_eq!(encapsulation.bytes, ciphertext);
        assert_eq!(sender.expose(), shared);
        assert_eq!(
            Hybrid
                .decapsulate(&secret, &encapsulation)
                .unwrap()
                .expose(),
            shared
        );
    }
}

#[test]
fn xwing_matches_the_cfrg_draft_and_independent_circl() {
    check_xwing_vectors(include_bytes!("fixtures/hybrid/xwing-cfrg-04.bin"), 10);
    check_xwing_vectors(include_bytes!("fixtures/hybrid/xwing-circl-1.6.3.bin"), 1);
}

#[test]
fn xwing_checks_public_keys_and_propagates_entropy_failure() {
    let (_, key) = Hybrid.kem_keygen(&mut FixedEntropy(&[0; 32])).unwrap();
    let mut invalid = KemPublicKey::new(Hybrid::ID, key.bytes.clone());
    invalid.bytes[0..2].fill(0xff);
    assert_eq!(Hybrid.validate_kem_key(&invalid), Err(Error::InvalidKey));
    assert!(matches!(
        Hybrid.kem_keygen(&mut FixedEntropy(&[])),
        Err(Error::Entropy)
    ));
    assert!(matches!(
        Hybrid.encapsulate(&key, &mut FixedEntropy(&[0; 63])),
        Err(Error::Entropy)
    ));
}

#[test]
fn composite_matches_the_rfc10073_verification_vector() {
    let data = include_bytes!("fixtures/hybrid/composite-rfc10073.bin");
    let payload = b"The quick brown fox jumps over the lazy dog.";
    let (secret, data) = data.split_at(80);
    let (public, published) = data.split_at(2049);
    let secret = SecretKey::new(Hybrid::ID, secret.to_vec());
    let key = PublicKey::new(Hybrid::ID, public.to_vec());
    let published = Signature::new(Hybrid::ID, published.to_vec());

    assert_eq!(Hybrid.sig_public(&secret).unwrap(), key);
    Hybrid.validate_signing_key(&key).unwrap();
    Hybrid.verify(&key, payload, &published).unwrap();
    let signed = Hybrid.sign(&secret, payload).unwrap();
    Hybrid.verify(&key, payload, &signed).unwrap();

    // Each component must verify with the same message and suite.
    for index in [0, signed.bytes.len() - 1] {
        let mut altered = signed.clone();
        altered.bytes[index] ^= 1;
        assert_eq!(
            Hybrid.verify(&key, payload, &altered),
            Err(Error::InvalidSignature)
        );
    }
    assert_eq!(
        Hybrid.verify(&key, b"another payload", &signed),
        Err(Error::InvalidSignature)
    );
    let mut wrong_suite = signed.clone();
    wrong_suite.suite = airc_crypto::suites::PostQuantum::ID;
    assert!(matches!(
        Hybrid.verify(&key, payload, &wrong_suite),
        Err(Error::SuiteMismatch { .. })
    ));

    let mut trailing = signed.clone();
    trailing.bytes.push(0);
    assert_eq!(
        Hybrid.verify(&key, payload, &trailing),
        Err(Error::InvalidSignature)
    );
    let mut missing = signed;
    missing.bytes.truncate(3309);
    assert_eq!(
        Hybrid.verify(&key, payload, &missing),
        Err(Error::InvalidSignature)
    );

    let mut zeroed = key.bytes.to_vec();
    zeroed[1953..].fill(0);
    let invalid_point = PublicKey::new(key.suite, zeroed);
    assert_eq!(
        Hybrid.validate_signing_key(&invalid_point),
        Err(Error::InvalidKey)
    );
}

#[test]
fn the_default_registry_serves_the_hybrid_suite() {
    let registry = Registry::default();
    let suite = registry.get(Hybrid::ID).unwrap();
    assert_eq!(suite.id().0, 0x0003);
    assert_eq!(
        suite.name(),
        "ML-DSA-65+ECDSA-P-384/X-Wing/ChaCha20-Poly1305/BLAKE3"
    );
}

#[test]
fn a_kept_key_pair_signs_as_the_derived_one() {
    let mut entropy = CountingEntropy(b"hybrid kept key", 0);
    let (secret, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
    let fresh = SecretKey::new(secret.suite, secret.expose().to_vec());
    let first = Hybrid.sign_as(&secret, &key, b"m").unwrap().unwrap();
    // The decoded key pair is kept with the secret key.
    assert_eq!(secret.prepared(|_| Ok(0u8)), Err(Error::InvalidKey));
    assert_eq!(Hybrid.sign(&secret, b"m").unwrap(), first);
    assert_eq!(Hybrid.sign(&fresh, b"m").unwrap(), first);
    assert_eq!(Hybrid.sig_public(&fresh).unwrap(), key);
    Hybrid.verify(&key, b"m", &first).unwrap();
    let (_, other) = Hybrid.sig_keygen(&mut entropy).unwrap();
    assert_eq!(Hybrid.sign_as(&secret, &other, b"m").unwrap(), None);
}

/// Length of the ML-DSA-65 component at the start of a composite signature.
const ML_DSA_SIGNATURE_BYTES: usize = 3309;

fn ecdsa_component(signature: &Signature) -> P384Signature {
    P384Signature::from_der(&signature.bytes[ML_DSA_SIGNATURE_BYTES..]).unwrap()
}

#[test]
fn ecdsa_signs_with_low_s_and_verification_accepts_high_s() {
    let mut entropy = CountingEntropy(b"hybrid low s", 0);
    let (secret, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
    let mut high_s_verified = false;
    for n in 0..32u8 {
        let payload = [n; 16];
        let signed = Hybrid.sign(&secret, &payload).unwrap();
        let ecdsa = ecdsa_component(&signed);
        assert!(!bool::from(ecdsa.s().is_high()), "high S emitted");
        assert_eq!(ecdsa.normalize_s(), ecdsa);

        // The same signature with S replaced by n - S.
        let (r, s) = ecdsa.split_scalars();
        let high = P384Signature::from_scalars(r, -s).unwrap();
        assert!(bool::from(high.s().is_high()));
        let mut reencoded = signed.bytes[..ML_DSA_SIGNATURE_BYTES].to_vec();
        reencoded.extend_from_slice(high.to_der().as_bytes());
        let reencoded = Signature::new(Hybrid::ID, reencoded);
        Hybrid.verify(&key, &payload, &reencoded).unwrap();
        high_s_verified = true;
    }
    assert!(high_s_verified);
}

#[test]
fn xwing_refuses_a_non_contributory_x25519_share() {
    let mut entropy = CountingEntropy(b"hybrid non-contributory", 0);
    let (secret, key) = Hybrid.kem_keygen(&mut entropy).unwrap();
    let (encapsulation, shared) = Hybrid.encapsulate(&key, &mut entropy).unwrap();
    assert_eq!(
        Hybrid
            .decapsulate(&secret, &encapsulation)
            .unwrap()
            .expose(),
        shared.expose()
    );

    // The X25519 share is the last 32 bytes. Zero, one, and the other
    // small-order points give an all-zero X25519 result.
    let low_order: [[u8; 32]; 2] = [[0; 32], {
        let mut one = [0; 32];
        one[0] = 1;
        one
    }];
    for point in low_order {
        let mut bytes = encapsulation.bytes.clone();
        let at = bytes.len() - 32;
        bytes[at..].copy_from_slice(&point);
        let crafted = KemCiphertext::new(Hybrid::ID, bytes);
        assert!(matches!(
            Hybrid.decapsulate(&secret, &crafted),
            Err(Error::Decrypt)
        ));
    }
}

/// Writes composite signatures for verification by other implementations
/// (`scripts/composite-interop.py`). Each record is the public key, the
/// payload length as 4 little-endian bytes, the payload, the signature
/// length as 4 little-endian bytes, and the signature.
#[test]
#[ignore = "requires AIRC_TEST_COMPOSITE_VECTORS naming a file to write"]
fn export_composite_signatures_for_other_implementations() {
    let path = std::env::var_os("AIRC_TEST_COMPOSITE_VECTORS").expect("supply an output path");
    let mut out = Vec::new();
    for key_index in 0..4u8 {
        let mut entropy = CountingEntropy(b"hybrid interop", u64::from(key_index) << 32);
        let (secret, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        for n in 0..64u16 {
            let payload: Vec<u8> = (0..usize::from(n) * 7)
                .map(|i| (i as u8) ^ key_index)
                .collect();
            let signed = Hybrid.sign(&secret, &payload).unwrap();
            out.extend_from_slice(&key.bytes);
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&payload);
            out.extend_from_slice(&(signed.bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&signed.bytes);
        }
    }
    std::fs::write(path, out).unwrap();
}
