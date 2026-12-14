//! Envelope version 21: detachable bodies, edits, and retractions.

use super::{Protocol, signing::suite, support::key};
use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy};
use airc_proto::{
    Body, Chain, ChannelId, Content, DETACHABLE_ENVELOPE_VERSION, Detachable, Envelope, EpochKeys,
    Error, MsgId, Reason, ReasonCode, Sealed, Signed, Visibility, check_edit, limits,
};
use cucumber::{given, then, when};

pub(super) struct Setup {
    registry: Registry,
    channel: ChannelId,
    author: (SecretKey, PublicKey),
    epoch: MsgId,
    keys: EpochKeys,
}

#[given(regex = r"^a direct conversation using the (classic|post-quantum|hybrid) suite$")]
fn prepare(w: &mut Protocol, name: String) {
    let id = suite(&name);
    let registry = Registry::default();
    let author = key(id, "author");
    let other = key(id, "other");
    let channel = ChannelId::direct(&author.1, &other.1, &registry).unwrap();
    let keys = EpochKeys::generate(id, &registry, &mut SeededEntropy::new(b"epoch")).unwrap();
    let epoch = MsgId(registry.get(id).unwrap().hash(&[b"epoch"]));
    w.revisions = Some(Box::new(Setup {
        registry,
        channel,
        author,
        epoch,
        keys,
    }));
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conversation")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

impl Setup {
    /// A signed version 21 envelope of the author at `seq` with `body`
    /// sealed and detachable, written at `timestamp_ms`.
    fn envelope(&self, seq: u64, timestamp_ms: u64, body: &Body) -> Signed<Envelope> {
        let mut envelope = Envelope::new(
            self.channel.clone(),
            self.author.1.clone(),
            seq,
            (seq > 0).then(|| self.epoch.clone()),
            Body::KeyRequest { delivery: None },
        );
        let chain = if body.is_control() {
            Chain::Control
        } else {
            Chain::Content
        };
        let sealed = Sealed::seal(
            envelope.slot(),
            chain,
            &self.epoch,
            &self.keys,
            body,
            &self.registry,
        )
        .unwrap();
        envelope.version = body.version();
        envelope.timestamp_ms = timestamp_ms;
        envelope.body = Body::Detachable(
            Detachable::new(
                sealed,
                body.retracts().cloned(),
                self.channel.suite(),
                &self.registry,
            )
            .unwrap(),
        );
        envelope.seal(&self.author.0, &self.registry).unwrap()
    }

    fn open(&self, signed: &Signed<Envelope>) -> airc_proto::Result<airc_proto::Verified> {
        Envelope::open(signed, &self.registry)
    }
}

fn chat(text: &str) -> Body {
    Body::Chat {
        content: Content::text(text),
        reply_to: None,
    }
}

#[then("removing the ciphertext preserves the signature and message ID")]
fn detached(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let body = chat("hello");
    assert_eq!(body.version(), DETACHABLE_ENVELOPE_VERSION);
    let full = setup.envelope(0, 10, &body);
    let opened = setup.open(&full).unwrap();
    assert!(opened.envelope.has_body());

    let header = Envelope::detach(&full).unwrap();
    assert!(header.payload().len() < full.payload().len());
    assert_eq!(header.signature(), full.signature());
    let detached = setup.open(&header).unwrap();
    assert_eq!(detached.id, opened.id);
    assert!(!detached.envelope.has_body());
    assert_eq!(Envelope::detach(&header).unwrap(), header);
}

#[then("the original ciphertext opens but a changed ciphertext is refused")]
fn ciphertext(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let body = chat("hello");
    let full = setup.envelope(0, 10, &body);
    let opened = setup.open(&full).unwrap();
    let Body::Detachable(held) = &opened.envelope.body else {
        panic!("version 21 seals detachable bodies")
    };
    let slot = opened.envelope.slot();
    assert_eq!(
        held.sealed
            .open(slot, &setup.keys, &setup.registry)
            .unwrap(),
        body
    );

    // A body that does not match the commitment is refused.
    let mut forged: Envelope = airc_proto::decode_strict(full.payload()).unwrap();
    if let Body::Detachable(held) = &mut forged.body {
        held.sealed.ciphertext[0] ^= 1;
    }
    let tampered = Signed::from_parts(
        airc_proto::encode(&forged).unwrap(),
        full.signature().clone(),
    );
    assert_eq!(
        setup.open(&tampered).unwrap_err(),
        Error::Invalid("body does not match its commitment")
    );
}

#[then("a fork between two headers at one position survives wire encoding")]
fn fork(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let first = Envelope::detach(&setup.envelope(3, 10, &chat("one"))).unwrap();
    let second = Envelope::detach(&setup.envelope(3, 11, &chat("two"))).unwrap();
    let (a, b) = (setup.open(&first).unwrap(), setup.open(&second).unwrap());
    assert_ne!(a.id, b.id);
    assert_eq!(
        (&a.envelope.author, a.envelope.seq),
        (&b.envelope.author, b.envelope.seq)
    );
    let wire = airc_proto::Wire::Fork { first, second };
    let decoded = airc_proto::Wire::from_bytes(&wire.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded, wire);
}

fn revisions(setup: &Setup) -> (Body, Body) {
    let target = MsgId(
        setup
            .registry
            .get(setup.channel.suite())
            .unwrap()
            .hash(&[b"target"]),
    );
    let edit = Body::Edit {
        target: target.clone(),
        text: "fixed".into(),
        mentions: Vec::new(),
    };
    let retract = Body::Retract {
        target,
        visibility: Visibility::Hidden,
        reason: Some(Reason {
            code: ReasonCode::PersonalData,
            text: Some("x".repeat(limits::MAX_REASON_BYTES)),
        }),
    };
    (edit, retract)
}

#[then(
    "the detachable version accepts edits and retractions and the operator version refuses both"
)]
fn versions(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let (edit, retract) = revisions(setup);
    for body in [&edit, &retract] {
        assert_eq!(body.version(), DETACHABLE_ENVELOPE_VERSION);
        let signed = setup.envelope(1, 10, body);
        let opened = setup.open(&signed).unwrap();
        assert_eq!(opened.envelope.body.retracts(), body.retracts());
        let mut earlier = opened.envelope.clone();
        earlier.version = airc_proto::OPERATOR_ENVELOPE_VERSION;
        assert_eq!(
            earlier.opened(body),
            Err(Error::Invalid("body is not of the envelope version"))
        );
        assert!(opened.envelope.opened(body).is_ok());
    }
}

#[then("a retraction with the longest reason needs its visible target")]
fn target(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let (edit, retract) = revisions(setup);
    let missing = setup.open(&setup.envelope(1, 10, &edit)).unwrap();
    let present = setup.open(&setup.envelope(1, 10, &retract)).unwrap();
    let mismatch = Err(Error::Invalid(
        "retraction target differs from the envelope's",
    ));
    assert_eq!(missing.envelope.opened(&retract), mismatch);
    assert_eq!(present.envelope.opened(&retract), Ok(()));
    let mut changed = retract;
    let Body::Retract { target, .. } = &mut changed else {
        unreachable!()
    };
    *target = setup.epoch.clone();
    assert_eq!(present.envelope.opened(&changed), mismatch);
}

#[then("a reason one byte over the limit cannot be sealed")]
fn reason(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let (_, mut long) = revisions(setup);
    let Body::Retract {
        reason: Some(Reason {
            text: Some(text), ..
        }),
        ..
    } = &mut long
    else {
        unreachable!()
    };
    text.push('x');
    let envelope = Envelope::new(
        setup.channel.clone(),
        setup.author.1.clone(),
        1,
        Some(setup.epoch.clone()),
        Body::KeyRequest { delivery: None },
    );
    assert_eq!(
        Sealed::seal(
            envelope.slot(),
            Chain::Control,
            &setup.epoch,
            &setup.keys,
            &long,
            &setup.registry
        )
        .unwrap_err(),
        Error::TooLarge {
            what: "reason text",
            max: limits::MAX_REASON_BYTES,
            found: limits::MAX_REASON_BYTES + 1
        }
    );
}

#[then("a chat without a detachable commitment cannot use the detachable version")]
fn commitment(w: &mut Protocol) {
    let setup = w.revisions.as_ref().unwrap();
    let mut plain = setup
        .open(&setup.envelope(1, 10, &chat("x")))
        .unwrap()
        .envelope;
    let Body::Detachable(held) = plain.body.clone() else {
        unreachable!()
    };
    plain.body = Body::Sealed(held.sealed);
    assert_eq!(
        plain.seal(&setup.author.0, &setup.registry).unwrap_err(),
        Error::Invalid("a sealed body of version 21 and later is detachable")
    );
}

#[when(regex = r"^the author edits the chat (at the original time|at the end of the window)$")]
#[when(regex = r"^the proposed edit is (.+)$")]
fn edit(w: &mut Protocol, change: String) {
    let setup = w.revisions.as_ref().unwrap();
    let mut original_body = chat("helo");
    let start = 1_000;
    let original = setup
        .open(&setup.envelope(0, start, &original_body))
        .unwrap();
    let mut body = Body::Edit {
        target: original.id.clone(),
        text: "hello".into(),
        mentions: Vec::new(),
    };
    let time = match change.as_str() {
        "one millisecond too early" => start - 1,
        "at the end of the window" => start + limits::EDIT_WINDOW_MS,
        "one millisecond too late" => start + limits::EDIT_WINDOW_MS + 1,
        _ => start,
    };
    let mut proposed = setup
        .open(&setup.envelope(1, time, &body))
        .unwrap()
        .envelope;
    let other = key(setup.channel.suite(), "other").1;
    match change.as_str() {
        "for a reaction" => {
            original_body = Body::Reaction {
                target: original.id.clone(),
                emoji: "👍".into(),
                active: true,
            }
        }
        "for a different message" => {
            let Body::Edit { target, .. } = &mut body else {
                unreachable!()
            };
            *target = setup.epoch.clone();
        }
        "by a different author" => proposed.author = other,
        "in another channel" => proposed.channel = super::support::group(&other),
        "in another sub-channel" => proposed.sub = Some(setup.epoch.clone()),
        "a chat instead of an edit" => body = chat("hello"),
        "one millisecond too early"
        | "one millisecond too late"
        | "at the original time"
        | "at the end of the window" => {}
        _ => panic!("unknown edit case"),
    }
    w.outcome = Some(check_edit(
        &original.id,
        &original.envelope,
        &original_body,
        &proposed,
        &body,
    ));
}
