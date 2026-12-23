//! The header of an entry and the version of its envelope: the fields that a
//! step sets around a body of [`body::Case`], and how the author signs it.
//!
//! The author seals each body except a membership operation and a key
//! request, which travel unencrypted. A reader opens the signed envelope,
//! opens the sealed body, and checks the body against the version. When the
//! author cannot sign the entry, the reader gets the entry signed without
//! the checks of the author and must refuse it for the same reason.
use super::body::{
    check_author_and_reader, messages, reference, references, sealed_unchecked, signed_unchecked,
};
use super::support::{key, registry};
use super::{Protocol, body};
use airc_crypto::suites::Classic;
use airc_proto::{
    AclOp, Body, Chain, Detachable, Envelope, Error, FORWARD_VERSION, LEGACY_ENVELOPE_VERSION,
    MAX_ENVELOPE_VERSION, MsgId, Sealed, Signed, limits,
};
use cucumber::{given, then, when};

#[derive(Debug)]
pub(super) struct Case {
    /// The envelope, which holds the body before the author seals it.
    envelope: Envelope,
    /// The name of the key of the author.
    signer: &'static str,
    /// Whether the author seals the body.
    sealed: bool,
    id: Option<MsgId>,
}

impl Case {
    fn new(prepared: &body::Case) -> Self {
        let (channel, body) = prepared.prepared();
        let author = key(Classic::ID, "author").1;
        let rootless = channel.is_direct() || matches!(body, Body::Acl(AclOp::Create(..)));
        let sealed = !matches!(body, Body::Acl(_) | Body::KeyRequest { .. });
        let mut envelope = Envelope::new(channel, author, 0, None, body);
        if !rootless {
            envelope.auth = vec![reference("an ACL head")];
        }
        Self {
            envelope,
            signer: "author",
            sealed,
            id: None,
        }
    }

    /// The envelope as the author signs it.
    fn written(&self) -> Result<Envelope, Error> {
        let mut envelope = self.envelope.clone();
        if !self.sealed {
            return Ok(envelope);
        }
        let body = &self.envelope.body;
        let sealed = seal(&self.envelope)?;
        envelope.body = if envelope.version >= airc_proto::DETACHABLE_ENVELOPE_VERSION {
            Body::Detachable(Detachable::new(
                sealed,
                body.retracts().cloned(),
                envelope.channel.suite(),
                &registry(),
            )?)
        } else {
            Body::Sealed(sealed)
        };
        Ok(envelope)
    }

    fn sign(&mut self) -> Result<(), Error> {
        let registry = registry();
        let (secret, _) = key(Classic::ID, self.signer);
        let envelope = self.written()?;
        let body = &self.envelope.body;
        let mut id = None;
        let outcome = check_author_and_reader(
            envelope
                .seal(&secret, &registry)
                .and_then(|signed| envelope.opened(body).map(|()| signed)),
            |signed| {
                let verified = Envelope::open(signed, &registry)?;
                assert_eq!(verified.envelope, envelope);
                if let Some(sealed) = verified.envelope.body.sealed() {
                    let opened = sealed.open(envelope.slot(), &body::epoch(), &registry)?;
                    verified.envelope.opened(&opened)?;
                    assert_eq!(opened, *body);
                }
                id = Some(verified.id);
                Ok(())
            },
            || {
                // The version of a sealed body fails only after decryption,
                // so the author can sign that entry.
                envelope
                    .seal(&secret, &registry)
                    .unwrap_or_else(|_| signed_unchecked(&envelope, self.signer))
            },
        );
        self.id = id;
        outcome
    }

    fn set(&mut self, field: &str, value: &str) {
        let envelope = &mut self.envelope;
        match field {
            "log position" => {
                envelope.seq = match value {
                    "the largest number" => u64::MAX,
                    "the largest number - 1" => u64::MAX - 1,
                    digits => digits.parse().expect("a log position"),
                };
            }
            "previous entry" => envelope.prev = references(value).pop(),
            "previous control entry" => envelope.control_prev = references(value).pop(),
            "parents" => envelope.parents = references(value),
            "ACL references" => envelope.auth = references(value),
            "sub-channel" => envelope.sub = references(value).pop(),
            "channel" if value == "another group channel" => {
                envelope.channel = body::another_group();
            }
            "author" if value == "another identity" => {
                self.signer = "successor";
                envelope.author = key(Classic::ID, self.signer).1;
            }
            _ => panic!("an entry has no {field:?} {value:?}"),
        }
    }
}

/// The body of `envelope`, sealed for its log position. A reader must also
/// refuse to open a body that the author cannot seal.
fn seal(envelope: &Envelope) -> Result<Sealed, Error> {
    let (registry, keys, body) = (registry(), body::epoch(), &envelope.body);
    let chain = if body.is_control() {
        Chain::Control
    } else {
        Chain::Content
    };
    let sealed = Sealed::seal(
        envelope.slot(),
        chain,
        &reference("an epoch"),
        &keys,
        body,
        &registry,
    );
    if let Err(refusal) = &sealed {
        let received = sealed_unchecked(envelope.slot(), chain, body);
        assert_eq!(
            received.open(envelope.slot(), &keys, &registry).as_ref(),
            Err(refusal),
            "the author and reader refused the body differently"
        );
    }
    sealed
}

fn case(world: &mut Protocol) -> &mut Case {
    world.entry.as_mut().expect("name an entry first")
}

#[given(regex = r"^a (group|direct) channel entry with (.+)$")]
fn prepare(world: &mut Protocol, channel: String, kind: String) {
    let body = body::Case::new(&kind, channel == "direct");
    world.entry = Some(Box::new(Case::new(&body)));
}

#[given(regex = r"^the entry's (.+?) (?:is|are) (.+)$")]
fn set(world: &mut Protocol, field: String, value: String) {
    case(world).set(&field, &value);
}

#[given(regex = r"^the entry has (the most|1 more than the most) (parents|ACL references)$")]
fn has(world: &mut Protocol, count: String, field: String) {
    let envelope = &mut case(world).envelope;
    let (held, most) = match field.as_str() {
        "parents" => (&mut envelope.parents, limits::MAX_PARENTS),
        _ => (&mut envelope.auth, limits::MAX_AUTH),
    };
    let extra = usize::from(count != "the most");
    *held = messages()[..most + extra].to_vec();
}

#[given("the author does not seal the body")]
fn unsealed(world: &mut Protocol) {
    case(world).sealed = false;
}

#[given("the author seals the body")]
fn sealed(world: &mut Protocol) {
    case(world).sealed = true;
}

#[when("the author signs the entry")]
fn sign(world: &mut Protocol) {
    let outcome = case(world).sign();
    world.outcome = Some(outcome);
}

#[when(
    regex = r"^the author writes the body in (version \d+|the version after the newest|the version before the oldest)$"
)]
fn write_in(world: &mut Protocol, version: String) {
    let mut entry = Case::new(world.case.as_ref().expect("name a body first"));
    entry.envelope.version = match version.as_str() {
        "the version after the newest" => MAX_ENVELOPE_VERSION + 1,
        "the version before the oldest" => LEGACY_ENVELOPE_VERSION.min(FORWARD_VERSION) - 1,
        numbered => numbered["version ".len()..].parse().unwrap(),
    };
    world.outcome = Some(entry.sign());
}

#[then(regex = r"^the author writes it in version (\d+)$")]
fn written_in(world: &mut Protocol, version: u8) {
    let mut entry = Case::new(world.case.as_ref().expect("name a body first"));
    assert_eq!(entry.envelope.version, version);
    entry.sign().unwrap();
}

/// The entry with the body of the scenario in an envelope of `version`,
/// signed without the checks of the author.
fn unchecked(world: &Protocol, version: u8) -> (Envelope, Signed<Envelope>) {
    let mut entry = Case::new(world.case.as_ref().expect("name a body first"));
    entry.envelope.version = version;
    let signed = signed_unchecked(&entry.envelope, entry.signer);
    (entry.envelope, signed)
}

#[then(regex = r#"^the author cannot write it in version (\d+): "([^"]+)"$"#)]
fn author_refuses(world: &mut Protocol, version: u8, reason: String) {
    let (envelope, _) = unchecked(world, version);
    let (secret, _) = key(Classic::ID, "author");
    match envelope.seal(&secret, &registry()) {
        Err(Error::Invalid(found)) => assert_eq!(found, reason),
        other => panic!("expected the refusal {reason:?}, got {other:?}"),
    }
}

#[then(regex = r"^a reader cannot decode it from an entry of version (\d+)$")]
fn reader_cannot_decode(world: &mut Protocol, version: u8) {
    let (_, signed) = unchecked(world, version);
    match Envelope::open(&signed, &registry()) {
        Err(Error::Decode(_)) => {}
        other => panic!("expected a decoding error, got {other:?}"),
    }
}

#[then(regex = r"^it is a (control|content) entry$")]
fn control(world: &mut Protocol, expected: String) {
    let (_, body) = world.case.as_ref().expect("name a body first").prepared();
    assert_eq!(body.is_control(), expected == "control");
}

#[then("the same entry without the sub-channel has another ID")]
fn tag_is_signed(world: &mut Protocol) {
    let entry = case(world);
    let tagged = entry.id.clone().expect("sign the entry first");
    entry.envelope.sub = None;
    entry.sign().unwrap();
    assert_ne!(entry.id, Some(tagged));
}
