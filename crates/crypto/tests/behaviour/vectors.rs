//! Published hybrid suite fixtures.
use super::Crypto;
use airc_crypto::{
    Entropy, Error, KemPublicKey, PublicKey, Result, SecretKey, Signature, Suite, suites::Hybrid,
};
use cucumber::{given, then, when};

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
        assert!(sender.expose() == shared);
        assert!(
            Hybrid
                .decapsulate(&secret, &encapsulation)
                .unwrap()
                .expose()
                == shared
        );
    }
}

#[then(regex = r"^all ([0-9]+) (CFRG|CIRCL) X-Wing records match$")]
fn vectors(_: &mut Crypto, count: usize, source: String) {
    let bytes: &[u8] = match source.as_str() {
        "CFRG" => include_bytes!("../fixtures/hybrid/xwing-cfrg-04.bin"),
        "CIRCL" => include_bytes!("../fixtures/hybrid/xwing-circl-1.6.3.bin"),
        _ => unreachable!(),
    };
    check_xwing_vectors(bytes, count);
}
#[then("X-Wing rejects invalid keys and insufficient entropy")]
fn xwing(_: &mut Crypto) {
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

const PAYLOAD: &[u8] = b"The quick brown fox jumps over the lazy dog.";

#[given("the RFC 10073 composite signing example")]
fn composite(w: &mut Crypto) {
    let data = include_bytes!("../fixtures/hybrid/composite-rfc10073.bin");

    let (secret, data) = data.split_at(80);
    let (public, published) = data.split_at(2049);
    let secret = SecretKey::new(Hybrid::ID, secret.to_vec());
    let key = PublicKey::new(Hybrid::ID, public.to_vec());
    let published = Signature::new(Hybrid::ID, published.to_vec());

    assert_eq!(Hybrid.sig_public(&secret).unwrap(), key);
    Hybrid.validate_signing_key(&key).unwrap();
    w.signed = Some((secret, key, published));
}

#[then("the published and fresh signatures verify")]
fn positive(w: &mut Crypto) {
    let (secret, key, published) = w.signed.as_ref().unwrap();
    Hybrid.verify(key, PAYLOAD, published).unwrap();
    let signed = Hybrid.sign(secret, PAYLOAD).unwrap();
    Hybrid.verify(key, PAYLOAD, &signed).unwrap();
}

#[when(
    regex = r"^I change the composite (first component|second component|message|suite|length|component count|public point)$"
)]
fn change(w: &mut Crypto, part: String) {
    let (secret, key, _) = w.signed.as_ref().unwrap();
    let mut signed = Hybrid.sign(secret, PAYLOAD).unwrap();
    let mut message = PAYLOAD;
    match part.as_str() {
        "first component" => signed.bytes[0] ^= 1,
        "second component" => *signed.bytes.last_mut().unwrap() ^= 1,
        "message" => message = b"another payload",
        "suite" => signed.suite = airc_crypto::suites::PostQuantum::ID,
        "length" => signed.bytes.push(0),
        "component count" => signed.bytes.truncate(3309),
        "public point" => {
            let mut bytes = key.bytes.to_vec();
            bytes[1953..].fill(0);
            w.verification = Some(Hybrid.validate_signing_key(&PublicKey::new(key.suite, bytes)));
            return;
        }
        _ => unreachable!(),
    }
    w.verification = Some(Hybrid.verify(key, message, &signed));
}

#[then(regex = r"^composite verification reports (invalid signature|suite mismatch|invalid key)$")]
fn refused(w: &mut Crypto, expected: String) {
    let result = w.verification.as_ref().unwrap();
    let actual = match result {
        Err(Error::InvalidSignature) => "invalid signature",
        Err(Error::SuiteMismatch { .. }) => "suite mismatch",
        Err(Error::InvalidKey) => "invalid key",
        other => panic!("unexpected verification: {other:?}"),
    };
    assert_eq!(actual, expected);
}
