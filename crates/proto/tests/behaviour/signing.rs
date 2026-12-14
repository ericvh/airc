//! Sign, encode and verify a chat using the selected suite.
use super::{Protocol, support::*};
use airc_crypto::suites::{Classic, Hybrid, PostQuantum, insecure::Insecure};
use airc_crypto::{Digest, PublicKey, Registry, SuiteId};
use airc_proto::{
    ChannelId, Content, Envelope, Error, IdemKey, MsgId, Signable, Signed, TransportBinding,
    TransportKind, Verified, attachment_digest, decode_strict, encode, roster_id, signing_input,
};
use cucumber::{given, then, when};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(super) struct Case {
    requested: SuiteId,
    envelope: Envelope,
    signed: Signed<Envelope>,
    verified: Verified,
    result: Option<Result<Verified, Error>>,
}

pub(super) fn suite(name: &str) -> SuiteId {
    match name {
        "classic" => Classic::ID,
        "post-quantum" => PostQuantum::ID,
        "hybrid" => Hybrid::ID,
        "test" => Insecure::ID,
        _ => panic!("unknown suite"),
    }
}

#[given(regex = r"^a chat signed with the (classic|post-quantum|hybrid|test) suite$")]
fn signed(w: &mut Protocol, name: String) {
    let (secret, author) = key(suite(&name), "alice");
    let envelope = chat(&group(&author), &author, Content::text("hello"));
    let (signed, verified) = envelope
        .clone()
        .seal_verified(&secret, &registry())
        .unwrap();
    w.signing = Some(Case {
        requested: suite(&name),
        envelope,
        signed,
        verified,
        result: None,
    });
}

fn case(w: &mut Protocol) -> &mut Case {
    w.signing.as_mut().expect("signed chat")
}

#[when("the recipient decodes and opens the signed bytes")]
fn round_trip(w: &mut Protocol) {
    let c = case(w);
    let received = decode_strict(&encode(&c.signed).unwrap()).unwrap();
    c.result = Some(Envelope::open(&received, &registry()));
}

#[then("the recipient and sender see the original envelope and suite ID")]
fn received(w: &mut Protocol) {
    let c = case(w);
    let opened = c.result.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(opened.envelope, c.envelope);
    assert_eq!(opened.id.0.suite, c.requested);
    assert_eq!(c.envelope.author.suite, c.requested);
    assert_eq!(opened, &c.verified);
}

#[then("peeking and then verifying gives the same envelope and ID")]
fn peek(w: &mut Protocol) {
    let c = case(w);
    let registry = registry();
    let p = c.signed.peek(&registry).unwrap();
    assert_eq!(MsgId(p.id().clone()), c.verified.id);
    assert_eq!(p.value(), &c.envelope);
    let opened = p.open(&registry).unwrap();
    assert_eq!(MsgId(opened.id), c.verified.id);
    assert_eq!(opened.value, c.envelope);
}

#[then("signing again preserves the bytes and ID")]
fn again(w: &mut Protocol) {
    let c = case(w);
    let (secret, _) = key(c.envelope.author.suite, "alice");
    let signed = c.envelope.seal(&secret, &registry()).unwrap();
    assert_eq!(signed, c.signed);
    assert_eq!(
        Envelope::open(&signed, &registry()).unwrap().id,
        c.verified.id
    );
}

#[then("a different retry key changes the ID")]
fn retry(w: &mut Protocol) {
    let c = case(w);
    let (secret, _) = key(c.envelope.author.suite, "alice");
    let mut other = c.envelope.clone();
    other.idem = Some(IdemKey([1; 16]));
    let signed = other.seal(&secret, &registry()).unwrap();
    assert_ne!(
        Envelope::open(&signed, &registry()).unwrap().id,
        c.verified.id
    );
}

#[then("both signing paths reject a different signer")]
fn signer(w: &mut Protocol) {
    let c = case(w);
    let (other, _) = key(c.envelope.author.suite, "mallory");
    assert_eq!(
        c.envelope.seal(&other, &registry()).err(),
        Some(Error::SignerMismatch)
    );
    assert_eq!(
        c.envelope.clone().seal_verified(&other, &registry()).err(),
        Some(Error::SignerMismatch)
    );
}

#[when(
    regex = r"^the recipient opens (a changed payload|a changed signature|a signed trailing byte|the chat with the default registry)$"
)]
fn forged(w: &mut Protocol, kind: String) {
    let c = case(w);
    let mut bytes = c.signed.payload().to_vec();
    let mut signature = c.signed.signature().clone();
    let mut reg = registry();
    match kind.as_str() {
        "a changed payload" => *bytes.last_mut().unwrap() ^= 1,
        "a changed signature" => signature.bytes[0] ^= 1,
        "a signed trailing byte" => {
            bytes.push(0);
            let id = c.envelope.author.suite;
            signature = reg
                .get(id)
                .unwrap()
                .sign(
                    &key(id, "alice").0,
                    &signing_input(Envelope::DOMAIN, &bytes),
                )
                .unwrap();
        }
        "the chat with the default registry" => reg = Registry::default(),
        _ => unreachable!(),
    }
    c.result = Some(Envelope::open(&Signed::from_parts(bytes, signature), &reg));
}

#[then(regex = r"^opening fails with (invalid signature|noncanonical bytes|unknown test suite)$")]
fn failure(w: &mut Protocol, reason: String) {
    let actual = case(w)
        .result
        .as_ref()
        .unwrap()
        .as_ref()
        .expect_err("must refuse");
    let expected = match reason.as_str() {
        "invalid signature" => Error::Crypto(airc_crypto::Error::InvalidSignature),
        "noncanonical bytes" => Error::NonCanonical,
        "unknown test suite" => Error::Crypto(airc_crypto::Error::UnknownSuite(Insecure::ID)),
        _ => unreachable!(),
    };
    assert_eq!(*actual, expected);
}

#[when("the signer uses the envelope domain for a transport binding")]
fn domain(w: &mut Protocol) {
    let c = case(w);
    let reg = registry();
    let (secret, identity) = key(c.envelope.author.suite, "alice");
    let binding = TransportBinding {
        identity,
        transport: TransportKind::Iroh,
        node_id: vec![9; 32],
        not_after_ms: 10,
    };
    let signed = Signed::seal(&binding, &secret, &reg).unwrap();
    assert_eq!(signed.open(&reg).unwrap().value, binding);
    let wrong = reg
        .get(secret.suite)
        .unwrap()
        .sign(&secret, &signing_input(Envelope::DOMAIN, signed.payload()))
        .unwrap();
    w.outcome = Some(
        Signed::<TransportBinding>::from_parts(signed.payload().to_vec(), wrong)
            .open(&reg)
            .map(drop),
    );
}

#[then("the transport binding has an invalid signature")]
fn wrong_domain(w: &mut Protocol) {
    assert_eq!(
        w.outcome(),
        &Err(Error::Crypto(airc_crypto::Error::InvalidSignature))
    );
}

#[when("a test suite author signs for a classic channel")]
fn mismatch(w: &mut Protocol) {
    let (secret, outsider) = key(Insecure::ID, "bob");
    let channel = group(&key(Classic::ID, "alice").1);
    w.outcome = Some(
        chat(&channel, &outsider, Content::text("hello"))
            .seal(&secret, &registry())
            .map(drop),
    );
}

#[when(
    regex = r"^I compute the (classic|post-quantum|hybrid) commitment for (two voters|no voters|the attachment)$"
)]
fn commitment(w: &mut Protocol, name: String, what: String) {
    let id = suite(&name);
    let registry = Registry::default();
    let digest = if what == "the attachment" {
        attachment_digest(registry.get(id).unwrap(), b"hello attachment")
    } else {
        let channel = ChannelId::Group(Digest::new(id, vec![7; 32]));
        let owner = PublicKey::new(id, vec![2; 32]);
        let voters = if what == "two voters" {
            BTreeMap::from([
                (PublicKey::new(id, vec![1; 32]), owner.clone()),
                (PublicKey::new(id, vec![3; 32]), owner),
            ])
        } else {
            BTreeMap::new()
        };
        roster_id(&channel, &voters, &registry).unwrap().0
    };
    assert_eq!(digest.suite, id);
    w.digest = Some(digest);
}

#[then(regex = r"^the commitment bytes are ([0-9a-f]+)$")]
fn pinned(w: &mut Protocol, expected: String) {
    use std::fmt::Write;
    let mut hex = String::new();
    for b in w.digest.as_ref().unwrap().bytes.as_slice() {
        write!(&mut hex, "{b:02x}").unwrap();
    }
    assert_eq!(hex, expected);
}
