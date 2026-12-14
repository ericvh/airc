//! Exercise the public sealing operations with each production suite.
use super::{
    Protocol,
    signing::suite,
    support::{group, key, registry},
};
use airc_crypto::SeededEntropy;
use airc_proto::{
    AclOp, Body, Chain, ChannelId, Content, Envelope, EpochKeys, Error, KeyBundle, KeyUpdate,
    MsgId, Sealed, Slot, Wire, Wrap, limits,
};
use cucumber::{given, then};

#[given(regex = r"^the group uses the (classic|post-quantum|hybrid) suite$")]
fn group_suite(w: &mut Protocol, name: String) {
    w.sealing = Some(suite(&name));
}

fn invalid<T: std::fmt::Debug>(result: Result<T, Error>) -> &'static str {
    match result {
        Err(Error::Invalid(reason)) => reason,
        other => panic!("expected Error::Invalid, got {other:?}"),
    }
}

struct Chat {
    author: airc_crypto::PublicKey,
    channel: ChannelId,
    epoch: MsgId,
    keys: EpochKeys,
    body: Body,
    sealed: Sealed,
}

impl Chat {
    fn new(id: airc_crypto::SuiteId) -> Self {
        let author = key(id, "alice").1;
        let channel = group(&author);
        let (epoch, keys) = super::support::epoch(&channel);
        let body = Body::Chat {
            content: Content::text("the plan"),
            reply_to: None,
        };
        let slot = super::support::slot(&channel, &author);
        let sealed = Sealed::seal(slot, Chain::Content, &epoch, &keys, &body, &registry()).unwrap();
        Self {
            author,
            channel,
            epoch,
            keys,
            body,
            sealed,
        }
    }

    fn slot(&self) -> Slot<'_> {
        super::support::slot(&self.channel, &self.author)
    }
}

#[then("two short chats hide the text, have equal ciphertext lengths and open at their positions")]
fn content(w: &mut Protocol) {
    let id = w.sealing.unwrap();
    let fixture = Chat::new(id);
    let slot = fixture.slot();
    let Chat {
        sealed,
        keys,
        body,
        epoch,
        ..
    } = &fixture;
    let registry = registry();
    assert!(!sealed.ciphertext.windows(8).any(|w| w == b"the plan"));
    assert_eq!(&sealed.open(slot, keys, &registry).unwrap(), body);
    let longer = Body::Chat {
        content: Content::text("a longer plan with another sentence"),
        reply_to: None,
    };
    let later = Slot { seq: 5, ..slot };
    let comparable = Sealed::seal(later, Chain::Content, epoch, keys, &longer, &registry).unwrap();
    assert_eq!(sealed.ciphertext.len(), comparable.ciphertext.len());
    assert_eq!(comparable.open(later, keys, &registry).unwrap(), longer);

    assert!(!comparable.ciphertext.windows(8).any(|w| w == b"a longer"));
    assert!(!Body::Sealed(fixture.sealed).is_control());
}

#[then("the first chat refuses another key, a control key, another author and another position")]
fn refuse(w: &mut Protocol) {
    let id = w.sealing.unwrap();
    let fixture = Chat::new(id);
    let slot = fixture.slot();
    let registry = registry();
    let (_, bob) = key(id, "bob");
    let other = EpochKeys::generate(id, &registry, &mut SeededEntropy::new(b"other")).unwrap();
    let Chat { sealed, keys, .. } = &fixture;
    // Wrong key, a holder of the control key only, another position, another author.
    assert!(sealed.open(slot, &other, &registry).is_err());
    assert_eq!(
        invalid(sealed.open(slot, &keys.control_only(), &registry)),
        "no key for the chain"
    );
    assert!(
        sealed
            .open(Slot { seq: 5, ..slot }, keys, &registry)
            .is_err()
    );
    assert!(
        sealed
            .open(
                Slot {
                    author: &bob,
                    ..slot
                },
                keys,
                &registry
            )
            .is_err()
    );

    assert!(
        Body::Sealed(Sealed {
            chain: Chain::Control,
            ..fixture.sealed
        })
        .is_control()
    );
}

#[then("the control chain refuses a chat and a membership operation")]
fn chain(w: &mut Protocol) {
    let id = w.sealing.unwrap();
    let registry = registry();
    let author = key(id, "alice").1;
    let channel = group(&author);
    let (epoch, keys) = super::support::epoch(&channel);
    let slot = super::support::slot(&channel, &author);
    let body = Body::Chat {
        content: Content::text("the plan"),
        reply_to: None,
    };
    // The chain is fixed by the kind of body, and ACL operations are never sealed.
    assert_eq!(
        invalid(Sealed::seal(
            slot,
            Chain::Control,
            &epoch,
            &keys,
            &body,
            &registry
        )),
        "body is sealed under the wrong chain"
    );
    assert_eq!(
        invalid(Sealed::seal(
            slot,
            Chain::Control,
            &epoch,
            &keys,
            &Body::Acl(AclOp::Leave),
            &registry
        )),
        "body kind cannot be sealed"
    );
}

#[then("the addressed recipient alone opens the original key bundle")]
fn wrap(w: &mut Protocol) {
    let id = w.sealing.unwrap();
    let registry = registry();
    let suite = registry.get(id).unwrap();
    let mut entropy = SeededEntropy::new(b"wrap");
    let (_, author) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, recipient) = suite.sig_keygen(&mut entropy).unwrap();
    let (secret, public) = suite.kem_keygen(&mut entropy).unwrap();
    let (other_secret, _) = suite.kem_keygen(&mut entropy).unwrap();
    let channel = ChannelId::Group(suite.hash(&[b"original"]));
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(id, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel: &channel,
        author: &author,
        seq: 14,
    };
    let wrap = Wrap::seal(
        slot,
        airc_proto::Recipient::Key(recipient),
        &public,
        &bundle,
        &registry,
        &mut entropy,
    )
    .unwrap();

    assert!(wrap.open(slot, &other_secret, &registry).is_err());
    let wrapped = Wrapped {
        channel,
        author,
        secret,
        wrap,
    };
    assert_eq!(
        wrapped
            .wrap
            .open(wrapped.slot(), &wrapped.secret, &registry)
            .unwrap(),
        bundle
    );
    w.wrap = Some(Box::new(wrapped));
}

pub(super) struct Wrapped {
    channel: ChannelId,
    author: airc_crypto::PublicKey,
    secret: airc_crypto::KemSecretKey,
    wrap: Wrap,
}

impl std::fmt::Debug for Wrapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wrapped")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

impl Wrapped {
    fn slot(&self) -> Slot<'_> {
        Slot {
            channel: &self.channel,
            author: &self.author,
            seq: 14,
        }
    }
}

#[then("a changed channel, author, position or recipient prevents opening the wrap")]
fn context(w: &mut Protocol) {
    let registry = registry();
    let wrapped = w.wrap.as_ref().unwrap();
    let slot = wrapped.slot();
    let other = ChannelId::Group(
        registry
            .get(wrapped.channel.suite())
            .unwrap()
            .hash(&[b"other"]),
    );
    let wrap = &wrapped.wrap;
    for wrong in [
        Slot {
            channel: &other,
            ..slot
        },
        Slot {
            author: wrap.recipient.key().unwrap(),
            ..slot
        },
        Slot { seq: 15, ..slot },
    ] {
        assert!(wrap.open(wrong, &wrapped.secret, &registry).is_err());
    }

    let mut misaddressed = wrap.clone();
    misaddressed.recipient = airc_proto::Recipient::Key(wrapped.author.clone());
    assert!(misaddressed.open(slot, &wrapped.secret, &registry).is_err());
}

#[then("changing the first or last encapsulation byte prevents opening the wrap")]
fn altered(w: &mut Protocol) {
    let wrapped = w.wrap.as_ref().unwrap();
    let wrap = &wrapped.wrap;
    for index in [0, wrap.encapsulation.bytes.len() - 1] {
        let mut altered = wrap.clone();
        altered.encapsulation.bytes[index] ^= 1;
        assert!(
            altered
                .open(wrapped.slot(), &wrapped.secret, &registry())
                .is_err()
        );
    }
}

#[then("a signed epoch update with the most wraps fits and survives wire encoding")]
fn maximum(w: &mut Protocol) {
    let id = w.sealing.unwrap();
    let registry = registry();
    let suite = registry.get(id).unwrap();
    let mut entropy = SeededEntropy::new(b"maximum recipients");
    let (secret, author) = suite.sig_keygen(&mut entropy).unwrap();
    let channel = ChannelId::Group(suite.hash(&[b"large group"]));
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(id, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel: &channel,
        author: &author,
        seq: 0,
    };
    let mut wraps: Vec<_> = (0..limits::MAX_WRAPS)
        .map(|_| {
            let (_, recipient) = suite.sig_keygen(&mut entropy).unwrap();
            let (_, kem) = suite.kem_keygen(&mut entropy).unwrap();
            Wrap::seal(
                slot,
                airc_proto::Recipient::Key(recipient),
                &kem,
                &bundle,
                &registry,
                &mut entropy,
            )
            .unwrap()
        })
        .collect();
    wraps.sort_unstable_by(|a, b| a.recipient.cmp(&b.recipient));

    let body = Body::Acl(AclOp::Rekey(KeyUpdate { fresh: true, wraps }));
    let envelope = Envelope {
        auth: vec![MsgId(suite.hash(&[b"previous ACL head"]))],
        ..Envelope::new(channel.clone(), author.clone(), 0, None, body)
    };
    let signed = envelope.seal(&secret, &registry).unwrap();
    let bytes = Wire::Envelopes(vec![signed.clone()]).to_bytes().unwrap();
    assert!(bytes.len() <= limits::MAX_ENVELOPE_BYTES);
    assert_eq!(
        Wire::from_bytes(&bytes).unwrap(),
        Wire::Envelopes(vec![signed.clone()])
    );
    assert_eq!(
        Envelope::open(&signed, &registry).unwrap().envelope,
        envelope
    );
}
