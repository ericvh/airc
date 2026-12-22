//! Route hints in an introduced contact (ADR 0094), the version 2 request
//! and capability that allow them, and the version 1 bytes they keep.
use super::{Case, LINK_SALT, case};
use crate::{Protocol, support::key};
use airc_crypto::{
    KemCiphertext, KemPublicKey, PublicKey, Registry, SecretKey, SeededEntropy, SuiteId,
    suites::{Classic, Hybrid, PostQuantum},
};
use airc_proto::{
    Error, Signable, Signed, TransportBinding, TransportKind, decode_strict, encode,
    introduction::{
        Binding, Contact, HintedContact, Link, Relay, Request,
        delivery::{Capability, Frame},
    },
    limits, signing_input,
};
use cucumber::{given, then, when};
use serde::{Deserialize, Serialize};

/// Bob's signed introduction capability and the frame that carries it.
pub(crate) struct Advertisement {
    suite: SuiteId,
    capability: Capability,
    secret: SecretKey,
    frame: Vec<u8>,
}

impl std::fmt::Debug for Advertisement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Advertisement").finish_non_exhaustive()
    }
}

fn advertisement(w: &Protocol) -> &Advertisement {
    w.advertisement.as_deref().expect("Bob advertises first")
}

fn suite(name: &str) -> SuiteId {
    match name {
        "classic" => Classic::ID,
        "hybrid" => Hybrid::ID,
        "post-quantum" => PostQuantum::ID,
        _ => unreachable!(),
    }
}

/// Route hints from a step value: `an empty list`, a count of `the most`
/// or `1 more than the most`, one hint `of the most bytes` or `of 1 more
/// than the most bytes`, `the most of the most bytes`, or quoted hints
/// separated by commas.
fn hints(value: &str) -> Vec<String> {
    let numbered = |n: usize, bytes: usize| -> Vec<String> {
        (0..n)
            .map(|i| {
                let base = format!("https://relay-{i}.example.org/");
                let pad = bytes.saturating_sub(base.len());
                format!("{base}{}", "a".repeat(pad))
            })
            .collect()
    };
    match value {
        "an empty list" => Vec::new(),
        "the most" => numbered(limits::MAX_ROUTE_HINTS, 0),
        "1 more than the most" => numbered(limits::MAX_ROUTE_HINTS + 1, 0),
        "one of the most bytes" => numbered(1, limits::MAX_ROUTE_HINT_BYTES),
        "one of 1 more than the most bytes" => numbered(1, limits::MAX_ROUTE_HINT_BYTES + 1),
        "the most of the most bytes" => {
            numbered(limits::MAX_ROUTE_HINTS, limits::MAX_ROUTE_HINT_BYTES)
        }
        quoted => quoted
            .split(", ")
            .map(|hint| {
                hint.strip_prefix('"')
                    .and_then(|hint| hint.strip_suffix('"'))
                    .expect("a quoted route hint")
                    .to_owned()
            })
            .collect(),
    }
}

fn signed(c: &Case) -> [Signed<Binding>; 2] {
    let registry = Registry::default();
    let bindings = c.result.as_ref().expect("verify the decisions first");
    bindings
        .as_ref()
        .unwrap()
        .each_ref()
        .map(|b| Signed::seal(b, &key(c.suite, "Alice").0, &registry).unwrap())
}

fn relay(c: &Case) -> &[u8] {
    c.relay
        .as_ref()
        .expect("Charlie seals first")
        .as_ref()
        .unwrap()
}

/// Bob opens relay bytes as the second leg.
fn open(c: &Case, bytes: &[u8]) -> Result<(Contact, Vec<String>), Error> {
    let [_, binding] = signed(c);
    Relay::from_bytes(bytes).and_then(|relay| {
        c.second.leg().open_contact(
            &binding,
            &relay,
            &c.second.secret,
            c.now,
            &Registry::default(),
        )
    })
}

fn charlie(c: &Case) -> Contact {
    c.first
        .disclosure
        .contact
        .open(&Registry::default())
        .unwrap()
        .value
}

/// `payload` signed by `secret` in `domain`, whatever the payload holds.
fn signed_in<T>(payload: Vec<u8>, secret: &SecretKey, domain: &str) -> Signed<T> {
    let input = signing_input(domain, &payload);
    let signature = Registry::default()
        .get(secret.suite)
        .unwrap()
        .sign(secret, &input)
        .unwrap();
    Signed::from_parts(payload, signature)
}

#[given(
    regex = r"^route hints are allowed in (both requests|the first request|the second request)$"
)]
fn allowed(w: &mut Protocol, which: String) {
    let c = case(w);
    c.allowed = match which.as_str() {
        "both requests" => [true, true],
        "the first request" => [true, false],
        _ => [false, true],
    };
    c.rebuild();
}

#[given(regex = r"^(Charlie|Bob)'s route hints are (.+)$")]
fn route_hints(w: &mut Protocol, who: String, value: String) {
    let c = case(w);
    c.hints[usize::from(who == "Bob")] = Some(hints(&value));
    c.rebuild();
}

#[when("Charlie seals the contact for Bob")]
fn seal(w: &mut Protocol) {
    let c = case(w);
    assert!(c.signing.is_none(), "Charlie's contact was not signed");
    let registry = Registry::default();
    let [binding, _] = signed(c);
    let mut entropy = SeededEntropy::new(b"route hints");
    let leg = c.first.leg();
    let result = match &c.first.hinted {
        Some(hinted) => leg.seal_contact(&binding, hinted, c.now, &registry, &mut entropy),
        None => leg.seal_contact(
            &binding,
            &c.first.disclosure,
            c.now,
            &registry,
            &mut entropy,
        ),
    };
    c.relay = Some(result.map(|relay| relay.to_bytes().unwrap()));
}

#[when(regex = r"^Charlie's relay is relabelled as version (\d+)$")]
fn relabel(w: &mut Protocol, version: u8) {
    let bytes = case(w).relay.as_mut().unwrap().as_mut().unwrap();
    // The version is the first field of the relay packet.
    bytes[0] = version;
}

#[then(regex = r"^Bob opens Charlie's contact with (the|no) route hints$")]
fn opens(w: &mut Protocol, which: String) {
    let c = case(w);
    let (contact, hints) = open(c, relay(c)).unwrap();
    assert_eq!(contact, charlie(c));
    let expected = if which == "the" {
        c.hints[0].clone().unwrap()
    } else {
        Vec::new()
    };
    assert_eq!(hints, expected);
}

#[then(regex = r"^Charlie's relay is version (\d+)$")]
fn relay_version(w: &mut Protocol, version: u8) {
    assert_eq!(relay(case(w))[0], version);
}

#[then("a changed route hint fails Charlie's signature")]
fn changed_hint(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    let signed = &c.first.hinted.as_ref().expect("Charlie has hints").contact;
    let mut value = signed.open(&registry).unwrap().value;
    value.route_hints[0] = "https://other.example.org".into();
    let forged =
        Signed::<HintedContact>::from_parts(encode(&value).unwrap(), signed.signature().clone());
    assert!(matches!(forged.open(&registry), Err(Error::Crypto(_))));
}

#[then(regex = r#"^the hinted contact is refused: "([^"]+)"$"#)]
fn refused(w: &mut Protocol, reason: String) {
    let Some(Error::Invalid(actual)) = &case(w).signing else {
        panic!("unexpected outcome {:?}", case(w).signing)
    };
    assert_eq!(*actual, reason);
}

#[then(regex = r"^the hinted contact is refused: the (.+) (?:is|are) too large$")]
fn too_large(w: &mut Protocol, what: String) {
    let Some(Error::TooLarge { what: actual, .. }) = &case(w).signing else {
        panic!("unexpected outcome {:?}", case(w).signing)
    };
    assert_eq!(*actual, what);
}

#[then(regex = r#"^sealing fails with "([^"]+)"$"#)]
fn seal_fails(w: &mut Protocol, reason: String) {
    let Some(Err(Error::Invalid(actual))) = &case(w).relay else {
        panic!("unexpected outcome {:?}", case(w).relay)
    };
    assert_eq!(*actual, reason);
}

#[then("Bob cannot open Charlie's relay")]
fn cannot_open(w: &mut Protocol) {
    let c = case(w);
    assert!(open(c, relay(c)).is_err());
}

#[then(regex = r#"^Bob cannot open Charlie's relay: "([^"]+)"$"#)]
fn cannot_open_because(w: &mut Protocol, reason: String) {
    let c = case(w);
    let error = open(c, relay(c)).unwrap_err();
    let Error::Invalid(actual) = error else {
        panic!("unexpected error {error:?}")
    };
    assert_eq!(actual, reason);
}

#[then("the first decision starts the second request with route hints allowed")]
fn inherits(w: &mut Protocol) {
    let c = case(w);
    let next = c
        .first
        .leg()
        .second_request(
            key(c.suite, "Bob").1,
            [2; 32],
            &LINK_SALT,
            1,
            &Registry::default(),
        )
        .unwrap();
    assert!(next.route_hints);
}

#[given(
    regex = r"^Bob advertises introductions in the (classic|post-quantum|hybrid) suite (with|without) route hints$"
)]
fn advertise(w: &mut Protocol, name: String, support: String) {
    let suite = suite(&name);
    let registry = Registry::default();
    let (secret, bob) = key(suite, "Bob");
    let (_, kem) = registry
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(b"capability"))
        .unwrap();
    let capability = Capability {
        route: TransportBinding {
            identity: bob,
            transport: TransportKind::InMemory,
            node_id: b"endpoint-Bob".to_vec(),
            not_after_ms: 100,
        },
        kem,
        route_hints: support == "with",
    };
    let frame = Frame::advertise(&capability, &secret, &registry).unwrap();
    w.advertisement = Some(Box::new(Advertisement {
        suite,
        capability,
        secret,
        frame,
    }));
}

/// Alice opens an advertisement frame.
fn open_frame(suite: SuiteId, frame: &[u8]) -> Result<Capability, Error> {
    let registry = Registry::default();
    let (kem, _) = registry
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(b"Alice"))
        .unwrap();
    match Frame::open(frame, &key(suite, "Alice").1, &kem, &registry)? {
        Frame::Advertise(capability) => Ok(capability),
        Frame::Sealed(_) => panic!("an advertisement opened as a sealed control"),
    }
}

#[then(regex = r"^Alice opens Bob's advertisement (with|without) route hints$")]
fn opens_advertisement(w: &mut Protocol, support: String) {
    let a = advertisement(w);
    let capability = open_frame(a.suite, &a.frame).unwrap();
    assert_eq!(capability.route_hints, support == "with");
    assert_eq!(encode(&capability).unwrap(), encode(&a.capability).unwrap());
}

#[then("Bob's advertisement is an introduction frame of version 1")]
fn frame_version(w: &mut Protocol) {
    let frame = &advertisement(w).frame;
    assert!(Frame::recognizes(frame));
    assert_eq!(frame[OLD_FRAMES.len()], 1);
}

/// The signed statement of a scenario: Alice's first request, or Bob's
/// capability, its payload and its signer.
fn statement(w: &mut Protocol, name: &str) -> (Vec<u8>, SecretKey) {
    match name {
        "request" => {
            let c = case(w);
            (c.first.request.payload().to_vec(), key(c.suite, "Alice").0)
        }
        _ => {
            let a = advertisement(w);
            let signed = Signed::seal(&a.capability, &a.secret, &Registry::default()).unwrap();
            (signed.payload().to_vec(), a.secret.clone())
        }
    }
}

/// Opens `payload` signed in `domain` as the statement `name`, returning
/// whether it allows route hints.
fn open_statement(
    name: &str,
    payload: Vec<u8>,
    secret: &SecretKey,
    domain: &str,
) -> Result<bool, Error> {
    let registry = Registry::default();
    match name {
        "request" => signed_in::<Request>(payload, secret, domain)
            .open(&registry)
            .map(|opened| opened.value.route_hints),
        _ => signed_in::<Capability>(payload, secret, domain)
            .open(&registry)
            .map(|opened| opened.value.route_hints),
    }
}

fn domain(name: &str, route_hints: bool, w: &mut Protocol) -> &'static str {
    match name {
        "request" if route_hints => case(w)
            .first
            .request
            .open(&Registry::default())
            .unwrap()
            .value
            .domain(),
        "request" => Request::DOMAIN,
        _ if route_hints => advertisement(w).capability.domain(),
        _ => Capability::DOMAIN,
    }
}

#[then(regex = r"^the (request|advertisement) with route hints opens with route hints$")]
fn statement_opens(w: &mut Protocol, name: String) {
    let (payload, secret) = statement(w, &name);
    let domain = domain(&name, true, w);
    assert_ne!(domain, domain_v1(&name));
    assert_eq!(open_statement(&name, payload, &secret, domain), Ok(true));
}

fn domain_v1(name: &str) -> &'static str {
    if name == "request" {
        Request::DOMAIN
    } else {
        Capability::DOMAIN
    }
}

#[then(
    regex = r"^the (request|advertisement) with route hints signed in the version 1 domain is refused$"
)]
fn version_1_domain(w: &mut Protocol, name: String) {
    let (payload, secret) = statement(w, &name);
    assert!(matches!(
        open_statement(&name, payload, &secret, domain_v1(&name)),
        Err(Error::Crypto(_))
    ));
}

#[then(regex = r"^the (request|advertisement) payload followed by the byte (\d+) is refused$")]
fn trailing(w: &mut Protocol, name: String, byte: u8) {
    let (mut payload, secret) = statement(w, &name);
    payload.push(byte);
    assert!(open_statement(&name, payload, &secret, domain_v1(&name)).is_err());
}

// What builds before route hints declare: the same fields, domains and
// frame, without the flag.

#[derive(Serialize, Deserialize)]
struct OldRequest {
    introducer: PublicKey,
    recipient: PublicKey,
    nonce: [u8; 32],
    expires_ms: u64,
    link: Link,
}

impl Signable for OldRequest {
    const DOMAIN: &'static str = "airc/introduction/request/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.introducer
    }
    fn validate(&self, _: &Registry) -> airc_proto::Result<()> {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct OldCapability {
    route: TransportBinding,
    kem: KemPublicKey,
}

impl Signable for OldCapability {
    const DOMAIN: &'static str = "airc/introduction/capability/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.route.identity
    }
    fn validate(&self, _: &Registry) -> airc_proto::Result<()> {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
enum OldPacket {
    Advertise(Signed<OldCapability>),
    Sealed(KemCiphertext, #[serde(with = "airc_crypto::bytes")] Vec<u8>),
}

const OLD_FRAMES: &[u8] = b"\0AIRC\x0b";

/// Opens an advertisement as a build before route hints does.
fn old_advertisement(frame: &[u8]) -> Result<(), Error> {
    let body = frame
        .strip_prefix(OLD_FRAMES)
        .and_then(|rest| rest.strip_prefix(&[1]))
        .ok_or(Error::Invalid("unsupported introduction frame"))?;
    match decode_strict::<OldPacket>(body)? {
        OldPacket::Advertise(signed) => signed.open(&Registry::default()).map(|_| ()),
        OldPacket::Sealed(..) => panic!("not an advertisement"),
    }
}

fn old_request(signed: &Signed<Request>) -> Result<(), Error> {
    Signed::<OldRequest>::from_parts(signed.payload().to_vec(), signed.signature().clone())
        .open(&Registry::default())
        .map(|_| ())
}

#[then(
    regex = r"^a build before route hints refuses the (request|advertisement) with route hints$"
)]
fn old_build_refuses(w: &mut Protocol, name: String) {
    let result = if name == "request" {
        old_request(&case(w).first.request)
    } else {
        old_advertisement(&advertisement(w).frame)
    };
    assert_eq!(result, Err(Error::NonCanonical));
}

/// Bytes recorded from the build before route hints.
fn recorded(name: &str) -> Vec<u8> {
    let hex = include_str!("../../features/introduction/version-1-statements.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .expect("a recorded statement");
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[then(
    regex = r"^this build writes and opens the recorded version 1 (first request|second request|contact|relay|advertisement)$"
)]
fn recorded_version_1(w: &mut Protocol, name: String) {
    let registry = Registry::default();
    let bytes = recorded(&name.replace(' ', "-"));
    match name.as_str() {
        "first request" | "second request" => {
            let c = case(w);
            let own = if name == "first request" {
                &c.first.request
            } else {
                &c.second.request
            };
            assert_eq!(encode(own).unwrap(), bytes);
            let opened = decode_strict::<Signed<Request>>(&bytes)
                .unwrap()
                .open(&registry)
                .unwrap();
            assert_eq!(opened, own.open(&registry).unwrap());
            assert!(!opened.value.route_hints);
            old_request(&decode_strict(&bytes).unwrap()).unwrap();
        }
        "contact" => {
            let c = case(w);
            assert_eq!(encode(&c.first.disclosure.contact).unwrap(), bytes);
            let opened = decode_strict::<Signed<Contact>>(&bytes)
                .unwrap()
                .open(&registry)
                .unwrap()
                .value;
            assert_eq!(opened, charlie(c));
        }
        "relay" => {
            let c = case(w);
            let [binding, _] = signed(c);
            let written = c
                .first
                .leg()
                .seal_contact(
                    &binding,
                    &c.first.disclosure,
                    c.now,
                    &registry,
                    &mut SeededEntropy::new(b"relay seals"),
                )
                .unwrap();
            assert_eq!(written.to_bytes().unwrap(), bytes);
            assert_eq!(open(c, &bytes).unwrap(), (charlie(c), Vec::new()));
        }
        _ => {
            let a = advertisement(w);
            assert_eq!(a.frame, bytes);
            let capability = open_frame(a.suite, &bytes).unwrap();
            assert!(!capability.route_hints);
            old_advertisement(&bytes).unwrap();
        }
    }
}
