//! Interoperability tests for the private hybrid application suite.

#![cfg(feature = "hybrid-preview")]

use airc_crypto::suites::HybridPreview;
use airc_crypto::{
    Entropy, Error, KemPublicKey, PublicKey, Registry, Result, SecretKey, Signature, Suite,
};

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
        let (secret, key) = HybridPreview.kem_keygen(&mut seed_source).unwrap();
        assert!(seed_source.0.is_empty());
        assert_eq!(key.bytes, public);

        let mut coin_source = FixedEntropy(coins);
        let (encapsulation, sender) = HybridPreview.encapsulate(&key, &mut coin_source).unwrap();
        assert!(coin_source.0.is_empty());
        assert_eq!(encapsulation.bytes, ciphertext);
        assert_eq!(sender.expose(), shared);
        assert_eq!(
            HybridPreview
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
    let (_, key) = HybridPreview
        .kem_keygen(&mut FixedEntropy(&[0; 32]))
        .unwrap();
    let mut invalid = KemPublicKey::new(HybridPreview::ID, key.bytes.clone());
    invalid.bytes[0..2].fill(0xff);
    assert_eq!(
        HybridPreview.validate_kem_key(&invalid),
        Err(Error::InvalidKey)
    );
    assert!(matches!(
        HybridPreview.kem_keygen(&mut FixedEntropy(&[])),
        Err(Error::Entropy)
    ));
    assert!(matches!(
        HybridPreview.encapsulate(&key, &mut FixedEntropy(&[0; 63])),
        Err(Error::Entropy)
    ));
}

#[test]
fn composite_matches_the_rfc10073_verification_vector() {
    let data = include_bytes!("fixtures/hybrid/composite-rfc10073.bin");
    let payload = b"The quick brown fox jumps over the lazy dog.";
    let (secret, data) = data.split_at(80);
    let (public, published) = data.split_at(2049);
    let secret = SecretKey::new(HybridPreview::ID, secret.to_vec());
    let key = PublicKey::new(HybridPreview::ID, public.to_vec());
    let published = Signature::new(HybridPreview::ID, published.to_vec());

    assert_eq!(HybridPreview.sig_public(&secret).unwrap(), key);
    HybridPreview.validate_signing_key(&key).unwrap();
    HybridPreview.verify(&key, payload, &published).unwrap();
    let signed = HybridPreview.sign(&secret, payload).unwrap();
    HybridPreview.verify(&key, payload, &signed).unwrap();

    // Each component must verify with the same message and suite.
    for index in [0, signed.bytes.len() - 1] {
        let mut altered = signed.clone();
        altered.bytes[index] ^= 1;
        assert_eq!(
            HybridPreview.verify(&key, payload, &altered),
            Err(Error::InvalidSignature)
        );
    }
    assert_eq!(
        HybridPreview.verify(&key, b"another payload", &signed),
        Err(Error::InvalidSignature)
    );
    let mut wrong_suite = signed.clone();
    wrong_suite.suite = airc_crypto::suites::PostQuantum::ID;
    assert!(matches!(
        HybridPreview.verify(&key, payload, &wrong_suite),
        Err(Error::SuiteMismatch { .. })
    ));

    let mut trailing = signed.clone();
    trailing.bytes.push(0);
    assert_eq!(
        HybridPreview.verify(&key, payload, &trailing),
        Err(Error::InvalidSignature)
    );
    let mut missing = signed;
    missing.bytes.truncate(3309);
    assert_eq!(
        HybridPreview.verify(&key, payload, &missing),
        Err(Error::InvalidSignature)
    );

    let mut zeroed = key.bytes.to_vec();
    zeroed[1953..].fill(0);
    let invalid_point = PublicKey::new(key.suite, zeroed);
    assert_eq!(
        HybridPreview.validate_signing_key(&invalid_point),
        Err(Error::InvalidKey)
    );
}

#[test]
fn the_preview_is_absent_from_the_default_registry() {
    assert!(matches!(
        Registry::default().get(HybridPreview::ID),
        Err(Error::UnknownSuite(_))
    ));
}
