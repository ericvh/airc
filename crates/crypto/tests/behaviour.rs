//! Exercise public suite operations and independent interoperability vectors.
#[path = "behaviour/vectors.rs"]
mod vectors;
use airc_crypto::suites::{Classic, Hybrid, PostQuantum, insecure::Insecure};
use airc_crypto::{
    Error, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey,
    SeededEntropy, Signature, Suite, SuiteId, SymmetricKey,
};
use cucumber::{World, given, then, when};
use std::sync::Arc;

#[derive(Default, World)]
struct Crypto {
    suite: Option<SuiteId>,
    fingerprint: Option<airc_crypto::KeyFingerprint>,
    registry: Registry,
    verification: Option<Result<(), Error>>,
    signed: Option<(SecretKey, PublicKey, Signature)>,
    exchange: Option<(KemSecretKey, KemCiphertext, SymmetricKey)>,
    sealed: Option<(SymmetricKey, Vec<u8>)>,
}
impl std::fmt::Debug for Crypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crypto")
            .field("suite", &self.suite)
            .finish_non_exhaustive()
    }
}
impl Crypto {
    fn suite(&self) -> &dyn Suite {
        self.registry.get(self.suite.unwrap()).unwrap()
    }
}
#[given(regex = r"^the (classic|post-quantum|hybrid) suite$")]
fn select(w: &mut Crypto, name: String) {
    w.suite = Some(match name.as_str() {
        "classic" => Classic::ID,
        "post-quantum" => PostQuantum::ID,
        "hybrid" => Hybrid::ID,
        _ => unreachable!(),
    });
}
#[then(regex = r"^suite ([0-9]+) is named (.+)$")]
fn check_name(w: &mut Crypto, id: u16, name: String) {
    assert_eq!(w.suite().id(), SuiteId(id));
    assert_eq!(w.suite().name(), name);
}
#[then("the default registry lists only the production suites in order")]
fn production(w: &mut Crypto) {
    assert_eq!(
        w.registry.ids().collect::<Vec<_>>(),
        [Classic::ID, PostQuantum::ID, Hybrid::ID]
    );
    assert_eq!(
        w.registry.get(Insecure::ID).err(),
        Some(Error::UnknownSuite(Insecure::ID))
    );
}
#[when("I register the test suite")]
fn register(w: &mut Crypto) {
    w.registry.register(Arc::new(Insecure)).unwrap();
}
#[then("a duplicate registration fails and preserves the test suite")]
fn duplicate(w: &mut Crypto) {
    assert_eq!(
        w.registry.register(Arc::new(Insecure)),
        Err(Error::DuplicateSuite(Insecure::ID))
    );
    assert_eq!(w.registry.get(Insecure::ID).unwrap().id(), Insecure::ID);
}
#[then(expr = "a {int} byte public key displays two lowercase hex digits per byte after the suite")]
fn display(w: &mut Crypto, len: usize) {
    let bytes: Vec<_> = (0..len).map(|i| i.wrapping_mul(37) as u8).collect();
    use std::fmt::Write;
    let mut expected = format!("{:04x}:", w.suite().id().0);
    for byte in &bytes {
        write!(&mut expected, "{byte:02x}").unwrap();
    }
    assert_eq!(PublicKey::new(w.suite().id(), bytes).to_string(), expected);
}

#[when("I sign a message with a kept key pair")]
fn sign(w: &mut Crypto) {
    let suite = w.suite();
    let (secret, key) = suite.sig_keygen(&mut SeededEntropy::new(b"a")).unwrap();
    let signature = suite.sign_as(&secret, &key, b"message").unwrap().unwrap();
    w.signed = Some((secret, key, signature));
}
#[then("the signature verifies under the original public key")]
fn verify(w: &mut Crypto) {
    let (_, key, sig) = w.signed.as_ref().unwrap();
    w.suite().verify(key, b"message", sig).unwrap();
}
#[then("the signature is no longer than the suite's signature length")]
fn length(w: &mut Crypto) {
    let (_, _, sig) = w.signed.as_ref().unwrap();
    assert!(sig.bytes.len() <= w.suite().signature_len());
}
#[then("repeated signing and deriving the key give the same signature")]
fn derived(w: &mut Crypto) {
    let suite = w.suite();
    let (secret, key, sig) = w.signed.as_ref().unwrap();
    let fresh = SecretKey::new(secret.suite, secret.expose().to_vec());
    assert_eq!(secret.prepared(|_| Ok(0u8)), Err(Error::InvalidKey));
    assert_eq!(
        suite.sign_as(secret, key, b"message").unwrap().as_ref(),
        Some(sig)
    );
    assert_eq!(&suite.sign(secret, b"message").unwrap(), sig);
    assert_eq!(&suite.sign(&fresh, b"message").unwrap(), sig);
    assert_eq!(&suite.sig_public(&fresh).unwrap(), key);
}
#[then("the signature fails for another message")]
fn wrong_message(w: &mut Crypto) {
    let (_, key, sig) = w.signed.as_ref().unwrap();
    assert_eq!(
        w.suite().verify(key, b"other", sig),
        Err(Error::InvalidSignature)
    );
}
#[then("another key cannot verify or sign as the original pair")]
fn wrong_key(w: &mut Crypto) {
    let suite = w.suite();
    let (secret, _, sig) = w.signed.as_ref().unwrap();
    let (_, other) = suite.sig_keygen(&mut SeededEntropy::new(b"b")).unwrap();
    assert_eq!(
        suite.verify(&other, b"message", sig),
        Err(Error::InvalidSignature)
    );
    assert_eq!(suite.sign_as(secret, &other, b"message").unwrap(), None);
}
#[then("a foreign public key tag gives a suite mismatch")]
fn foreign(w: &mut Crypto) {
    let (_, key, sig) = w.signed.as_ref().unwrap();
    let id = if key.suite == Classic::ID {
        PostQuantum::ID
    } else {
        Classic::ID
    };
    let other = PublicKey::new(id, key.bytes.to_vec());
    assert!(matches!(
        w.suite().verify(&other, b"message", sig),
        Err(Error::SuiteMismatch { .. })
    ));
}

#[when("a sender encapsulates a key for the recipient")]
fn send(w: &mut Crypto) {
    let suite = w.suite();
    let (secret, key) = suite.kem_keygen(&mut SeededEntropy::new(b"r")).unwrap();
    let (ciphertext, sent) = suite
        .encapsulate(&key, &mut SeededEntropy::new(b"e"))
        .unwrap();
    w.exchange = Some((secret, ciphertext, sent));
}
#[then("the recipient recovers the same key of the required length")]
fn receive(w: &mut Crypto) {
    let (secret, ciphertext, sent) = w.exchange.as_ref().unwrap();
    let received = w.suite().decapsulate(secret, ciphertext).unwrap();
    assert!(received.expose() == sent.expose());
    assert_eq!(sent.expose().len(), w.suite().aead_key_len());
}
#[then("another recipient derives a different key")]
fn other(w: &mut Crypto) {
    let (_, ciphertext, sent) = w.exchange.as_ref().unwrap();
    let (wrong, _) = w.suite().kem_keygen(&mut SeededEntropy::new(b"w")).unwrap();
    let other = w.suite().decapsulate(&wrong, ciphertext).unwrap();
    assert!(other.expose() != sent.expose());
}
#[then(regex = r"^the (zero|one|minus one) point is refused in the (public key|ciphertext)$")]
fn point(w: &mut Crypto, value: String, part: String) {
    let mut point = [0; 32];
    match value.as_str() {
        "one" => point[0] = 1,
        "minus one" => {
            point.fill(255);
            point[0] = 236;
            point[31] = 127;
        }
        "zero" => (),
        _ => unreachable!(),
    }
    if part == "public key" {
        let key = KemPublicKey::new(w.suite().id(), point.to_vec());
        assert_eq!(
            w.suite()
                .encapsulate(&key, &mut SeededEntropy::new(b"e"))
                .err(),
            Some(Error::InvalidKey)
        );
    } else {
        let (secret, ciphertext, _) = w.exchange.as_ref().unwrap();
        let mut crafted = ciphertext.clone();
        crafted
            .bytes
            .last_chunk_mut::<32>()
            .unwrap()
            .copy_from_slice(&point);
        assert!(matches!(
            w.suite().decapsulate(secret, &crafted),
            Err(Error::Decrypt)
        ));
    }
}

const NONCE: [u8; 12] = [7; 12];
#[when("I seal plaintext with associated data")]
fn seal(w: &mut Crypto) {
    let suite = w.suite();
    let key = suite.derive_key("airc-crypto test aead", b"ikm", suite.aead_key_len());
    let bytes = suite.seal(&key, &NONCE, b"aad", b"plaintext").unwrap();
    w.sealed = Some((key, bytes));
}
#[then("opening restores the plaintext")]
fn open(w: &mut Crypto) {
    let (key, bytes) = w.sealed.as_ref().unwrap();
    assert_eq!(
        w.suite().open(key, &NONCE, b"aad", bytes).unwrap(),
        b"plaintext"
    );
}
#[then(regex = r"^changing the (associated data|ciphertext) prevents opening$")]
fn change(w: &mut Crypto, field: String) {
    let (key, bytes) = w.sealed.as_ref().unwrap();
    let mut changed = bytes.clone();
    let aad: &[u8] = if field == "ciphertext" {
        changed[0] ^= 1;
        b"aad"
    } else {
        b"other"
    };
    assert_eq!(
        w.suite().open(key, &NONCE, aad, &changed),
        Err(Error::Decrypt)
    );
}
#[then("the digest depends on the bytes and ignores chunk boundaries")]
fn hash(w: &mut Crypto) {
    let suite = w.suite();
    assert_eq!(suite.hash(&[b"ab", b"c"]), suite.hash(&[b"abc"]));
    assert_ne!(suite.hash(&[b"abc"]), suite.hash(&[b"abd"]));
}

#[when("I fingerprint the peer authentication key")]
fn fingerprint(w: &mut Crypto) {
    let key = PublicKey::new(w.suite().id(), (0..32).collect());
    w.fingerprint = Some(airc_crypto::KeyFingerprint::peer_auth(&key));
}

fn fixture_secret() -> airc_crypto::CompactSecret {
    use serde::{
        Deserialize,
        de::value::{Error, SeqDeserializer},
    };
    let bytes = SeqDeserializer::<_, Error>::new(0_u8..32);
    airc_crypto::CompactSecret::deserialize(SeqDeserializer::new(std::iter::once(bytes))).unwrap()
}

#[when(regex = r"^I derive the compact (invitation|contact) verifier$")]
fn verifier(w: &mut Crypto, usage: String) {
    let secret = fixture_secret();
    w.fingerprint = Some(match usage.as_str() {
        "invitation" => secret.invitation_verifier(),
        "contact" => secret.contact_verifier(),
        _ => unreachable!(),
    });
}

#[then(regex = r"^the fingerprint is ([0-9a-f]+)$")]
fn pinned(w: &mut Crypto, expected: String) {
    let actual = w.fingerprint.unwrap().to_bytes();
    assert_eq!(hex::ToHex::encode_hex::<String>(&actual), expected);
}

#[then("debug output hides the compact secret")]
fn redacted(_: &mut Crypto) {
    assert!(format!("{:?}", fixture_secret()) == "CompactSecret(..)");
}

#[test]
fn scenarios() {
    cucumber::Features::<Crypto>::new("AIRC_CRYPTO_SCENARIO", FEATURES).run_blocking();
}
const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Crypto, FEATURES);
