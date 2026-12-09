//! Envelope version 21: detachable bodies, edits, and retractions.

use airc_crypto::suites::Classic;
use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy};
use airc_proto::{
    Body, Chain, ChannelId, Content, DETACHABLE_ENVELOPE_VERSION, Detachable, Envelope, EpochKeys,
    MsgId, Reason, ReasonCode, Sealed, Signed, Visibility, check_edit, limits,
};

fn key(seed: &str) -> (SecretKey, PublicKey) {
    Registry::default()
        .get(Classic::ID)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
        .unwrap()
}

struct Setup {
    registry: Registry,
    channel: ChannelId,
    author: (SecretKey, PublicKey),
    epoch: MsgId,
    keys: EpochKeys,
}

fn setup() -> Setup {
    let registry = Registry::default();
    let author = key("author");
    let other = key("other");
    let channel = ChannelId::direct(&author.1, &other.1, &registry).unwrap();
    let keys =
        EpochKeys::generate(Classic::ID, &registry, &mut SeededEntropy::new(b"epoch")).unwrap();
    let epoch = MsgId(registry.get(Classic::ID).unwrap().hash(&[b"epoch"]));
    Setup {
        registry,
        channel,
        author,
        epoch,
        keys,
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
                Classic::ID,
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

#[test]
fn a_version_21_header_without_its_body_verifies_with_the_same_id() {
    let setup = setup();
    let body = chat("hello");
    assert_eq!(body.version(), DETACHABLE_ENVELOPE_VERSION);
    let full = setup.envelope(0, 10, &body);
    let opened = setup.open(&full).unwrap();
    assert!(opened.envelope.has_body());

    let header = Envelope::detach(&full).unwrap();
    assert!(header.payload().len() < full.payload().len());
    let detached = setup.open(&header).unwrap();
    assert_eq!(detached.id, opened.id);
    assert!(!detached.envelope.has_body());
    assert_eq!(Envelope::detach(&header).unwrap(), header);

    // The body is accepted later against the signed commitment.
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
    assert!(setup.open(&tampered).is_err());
}

#[test]
fn a_fork_proof_between_two_headers_is_two_signed_entries_at_one_position() {
    let setup = setup();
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

#[test]
fn version_21_admits_its_bodies_and_earlier_versions_refuse_them() {
    let setup = setup();
    let target = MsgId(setup.registry.get(Classic::ID).unwrap().hash(&[b"target"]));
    let edit = Body::Edit {
        target: target.clone(),
        text: "fixed".into(),
        mentions: Vec::new(),
    };
    let retract = Body::Retract {
        target: target.clone(),
        visibility: Visibility::Hidden,
        reason: Some(Reason {
            code: ReasonCode::PersonalData,
            text: Some("x".repeat(limits::MAX_REASON_BYTES)),
        }),
    };
    for body in [&edit, &retract] {
        let signed = setup.envelope(1, 10, body);
        let opened = setup.open(&signed).unwrap();
        assert_eq!(opened.envelope.body.retracts(), body.retracts());
        let mut earlier = opened.envelope.clone();
        earlier.version = airc_proto::OPERATOR_ENVELOPE_VERSION;
        assert!(earlier.opened(body).is_err());
        assert!(opened.envelope.opened(body).is_ok());
    }
    // The visible target must agree with the sealed retraction.
    let other = setup.open(&setup.envelope(1, 10, &edit)).unwrap();
    assert!(other.envelope.opened(&retract).is_err());
    // A reason longer than the limit is refused.
    let long = Body::Retract {
        target,
        visibility: Visibility::Shown,
        reason: Some(Reason {
            code: ReasonCode::Other,
            text: Some("x".repeat(limits::MAX_REASON_BYTES + 1)),
        }),
    };
    let envelope = Envelope::new(
        setup.channel.clone(),
        setup.author.1.clone(),
        1,
        Some(setup.epoch.clone()),
        Body::KeyRequest { delivery: None },
    );
    assert!(
        Sealed::seal(
            envelope.slot(),
            Chain::Control,
            &setup.epoch,
            &setup.keys,
            &long,
            &setup.registry
        )
        .is_err()
    );
    // A sealed body of version 21 is detachable.
    let mut plain = setup
        .open(&setup.envelope(1, 10, &chat("x")))
        .unwrap()
        .envelope;
    let Body::Detachable(held) = plain.body.clone() else {
        unreachable!()
    };
    plain.body = Body::Sealed(held.sealed);
    assert!(plain.seal(&setup.author.0, &setup.registry).is_err());
}

#[test]
fn an_edit_applies_within_the_window_to_a_chat_message_of_its_author() {
    let setup = setup();
    let original_body = chat("helo");
    let original = setup
        .open(&setup.envelope(0, 1_000, &original_body))
        .unwrap();
    let edit_body = |target: &MsgId| Body::Edit {
        target: target.clone(),
        text: "hello".into(),
        mentions: Vec::new(),
    };
    let at = |timestamp_ms: u64| {
        setup
            .open(&setup.envelope(1, timestamp_ms, &edit_body(&original.id)))
            .unwrap()
            .envelope
    };
    let check = |edit: &Envelope, body: &Body, original_body: &Body| {
        check_edit(&original.id, &original.envelope, original_body, edit, body)
    };
    let body = edit_body(&original.id);
    assert!(check(&at(1_000), &body, &original_body).is_ok());
    assert!(check(&at(1_000 + limits::EDIT_WINDOW_MS), &body, &original_body).is_ok());
    assert!(
        check(
            &at(1_000 + limits::EDIT_WINDOW_MS + 1),
            &body,
            &original_body
        )
        .is_err()
    );
    assert!(check(&at(999), &body, &original_body).is_err());
    // Only a chat message is edited.
    let reaction = Body::Reaction {
        target: original.id.clone(),
        emoji: "👍".into(),
        active: true,
    };
    assert!(check(&at(1_000), &body, &reaction).is_err());
    // An edit that names another entry, or is signed by another key.
    let elsewhere = edit_body(&MsgId(
        setup.registry.get(Classic::ID).unwrap().hash(&[b"other"]),
    ));
    assert!(check(&at(1_000), &elsewhere, &original_body).is_err());
    let mut foreign = at(1_000);
    foreign.author = key("other").1;
    assert!(check(&foreign, &body, &original_body).is_err());
}
