//! Protocol cases that are not in `tests/features/`: post-quantum bodies, key
//! updates, encodings, and introduction frames.

#[allow(dead_code, reason = "the behaviour runner uses the other fixtures")]
mod support;
use airc_crypto::suites::Classic;
use airc_crypto::{KemPublicKey, KemSecretKey, PublicKey, SeededEntropy};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, Content, Envelope, EpochKeys, Grant, HistoryAccess, KeyBundle,
    KeyUpdate, Mention, MentionTarget, ParticipantKind, Role, Sealed, Signed, Slot, Wrap,
    decode_strict, encode,
};

use airc_proto::verify_chain;
use support::*;
fn kem(seed: &str) -> (KemSecretKey, KemPublicKey) {
    registry()
        .get(Classic::ID)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(seed.as_bytes()))
        .unwrap()
}

/// The key update of a new epoch at entry 0 of `author`, wrapped to `recipients`, which it
/// names by fingerprint when `named`.
fn update(
    channel: &ChannelId,
    author: &PublicKey,
    recipients: &[(&PublicKey, &KemPublicKey)],
    named: bool,
) -> KeyUpdate {
    let registry = registry();
    let mut entropy = SeededEntropy::new(b"keys");
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(channel.suite(), &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel,
        author,
        seq: 0,
    };
    let mut wraps: Vec<Wrap> = recipients
        .iter()
        .map(|(recipient, kem)| {
            Wrap::seal(
                slot,
                airc_proto::Recipient::of(recipient, named),
                kem,
                &bundle,
                &registry,
                &mut entropy,
            )
            .unwrap()
        })
        .collect();
    wraps.sort_by(|a, b| a.recipient.cmp(&b.recipient));
    KeyUpdate { fresh: true, wraps }
}

#[test]
fn post_quantum_bodies_support_large_owner_lists_and_mention_sets() {
    use airc_crypto::suites::PostQuantum;
    use airc_proto::{
        Consistency, Electorate, QuorumDeclaration, QuorumKind, QuorumOp, Threshold, limits,
    };

    let registry = registry();
    let (secret, author) = key(PostQuantum::ID, "pq author");
    let channel = group(&author);
    let (epoch, keys) = epoch(&channel);
    let mut owners: Vec<_> = (0..40)
        .map(|index| key(PostQuantum::ID, &format!("pq owner {index}")).1)
        .collect();
    owners.sort_unstable();
    let declaration = Body::Quorum(Box::new(QuorumOp::Declare {
        declaration: QuorumDeclaration {
            name: "quorum".into(),
            electorate: Electorate::Owners(owners),
            threshold: Threshold::TwoThirds,
            consistency: Consistency::Strict,
            kind: QuorumKind::Vote { deadline_ms: 10 },
        },
        roster: epoch.clone(),
    }));
    let declaration_slot = Slot {
        channel: &channel,
        author: &author,
        seq: 0,
    };
    let sealed = Sealed::seal(
        declaration_slot,
        Chain::Control,
        &epoch,
        &keys,
        &declaration,
        &registry,
    )
    .unwrap();
    let signed = Envelope {
        auth: vec![epoch.clone()],
        ..Envelope::new(
            channel.clone(),
            author.clone(),
            0,
            None,
            Body::Sealed(sealed),
        )
    }
    .seal(&secret, &registry)
    .unwrap();
    let relay = Body::Quorum(Box::new(QuorumOp::DeclarationProof(signed)));
    let relay_slot = Slot {
        seq: 1,
        ..declaration_slot
    };
    let sealed =
        Sealed::seal(relay_slot, Chain::Control, &epoch, &keys, &relay, &registry).unwrap();
    assert_eq!(sealed.open(relay_slot, &keys, &registry).unwrap(), relay);

    let chat = Body::Chat {
        content: Content {
            text: "x".repeat(limits::MAX_TEXT_BYTES),
            mentions: vec![
                Mention {
                    target: MentionTarget::Identity(author.clone()),
                    span: None
                };
                limits::MAX_MENTIONS
            ],
            attachments: Vec::new(),
        },
        reply_to: None,
    };
    let chat_slot = Slot {
        seq: 2,
        ..declaration_slot
    };
    let sealed = Sealed::seal(chat_slot, Chain::Content, &epoch, &keys, &chat, &registry).unwrap();
    assert_eq!(sealed.open(chat_slot, &keys, &registry).unwrap(), chat);
}

#[test]
fn grant_carries_history_mode_and_chain() {
    let registry = registry();
    let (owner_secret, owner) = key(Classic::ID, "bob");
    let (admin_secret, admin) = key(Classic::ID, "alice");
    let (_, agent) = key(Classic::ID, "bot");
    let channel = group(&admin);
    let chain = vec![Signed::seal(&delegation(&owner, &agent), &owner_secret, &registry).unwrap()];

    for history in [HistoryAccess::FromGrant, HistoryAccess::Full] {
        let envelope = entry(
            &channel,
            &admin,
            Body::Acl(AclOp::Grant(Grant {
                subject: agent.clone(),
                chain: chain.clone(),
                role: Role::Writer,
                history,
                kem_key: kem("bot").1,
                keys: KeyUpdate::default(),
            })),
        );
        let signed = envelope.seal(&admin_secret, &registry).unwrap();
        let verified = Envelope::open(&signed, &registry).unwrap();
        let Body::Acl(AclOp::Grant(grant)) = verified.envelope.body else {
            panic!("not a grant");
        };
        assert_eq!(grant.history, history);
        let principal = verify_chain(
            &grant.chain,
            &grant.subject,
            Some(&channel),
            1_500,
            &registry,
        )
        .unwrap();
        assert_eq!(principal.owner, owner);
        assert_eq!(principal.kind, Some(ParticipantKind::Agent));
    }
    assert!(HistoryAccess::Full > HistoryAccess::FromGrant);
    assert!(Role::Admin > Role::Writer && Role::Writer > Role::Reader);
}

#[test]
fn version_22_key_updates_name_their_recipients() {
    let registry = registry();
    let suite = registry.get(airc_crypto::suites::Hybrid::ID).unwrap();
    let (secret, admin) = suite.sig_keygen(&mut SeededEntropy::new(b"admin")).unwrap();
    let channel = group(&admin);
    let members: Vec<_> = (0..airc_proto::limits::MAX_WRAPS as u16)
        .map(|n| {
            let seed = n.to_be_bytes();
            let key = suite.sig_keygen(&mut SeededEntropy::new(&seed)).unwrap().1;
            let (kem_secret, kem) = suite
                .kem_keygen(&mut SeededEntropy::new(&[seed[0], seed[1], 1]))
                .unwrap();
            (key, kem, kem_secret)
        })
        .collect();
    let recipients: Vec<_> = members.iter().map(|(key, kem, _)| (key, kem)).collect();
    let rekey = |named| {
        entry(
            &channel,
            &admin,
            Body::Acl(AclOp::Rekey(update(&channel, &admin, &recipients, named))),
        )
    };
    let named = rekey(true);
    assert_eq!(named.version, airc_proto::NAMED_RECIPIENTS_ENVELOPE_VERSION);
    let sealed = named.seal(&secret, &registry).unwrap();
    let keyed = rekey(false).seal(&secret, &registry).unwrap();
    // Each recipient is named in 48 bytes instead of carrying its key.
    let key = encode(&admin).unwrap().len();
    let fingerprint = 48;
    assert_eq!(
        keyed.payload().len() - sealed.payload().len(),
        members.len() * (key - fingerprint)
    );
    let opened = Envelope::open(&sealed, &registry).unwrap().envelope;
    assert_eq!(opened, named);
    let Body::Acl(AclOp::Rekey(keys)) = &opened.body else {
        panic!("a rekey")
    };
    // A recipient finds its wrap by its name and opens it.
    let (member, _, kem_secret) = &members[7];
    assert!(keys.is_for(members.iter().map(|(key, _, _)| key)));
    let wrap = keys
        .wraps
        .iter()
        .find(|wrap| wrap.recipient.is(member))
        .unwrap();
    assert!(wrap.open(opened.slot(), kem_secret, &registry).is_ok());
    // Names belong to version 22 alone, and keys to the versions before.
    let mut early = named;
    early.version = airc_proto::OPERATOR_ENVELOPE_VERSION;
    assert!(early.seal(&secret, &registry).is_err());
    let mut late = rekey(false);
    late.version = airc_proto::NAMED_RECIPIENTS_ENVELOPE_VERSION;
    assert!(late.seal(&secret, &registry).is_err());
    // A direct channel's key updates carry the parties' keys.
    let (other_secret, other) = suite.sig_keygen(&mut SeededEntropy::new(b"other")).unwrap();
    let direct = ChannelId::direct(&admin, &other, &registry).unwrap();
    let kems: Vec<_> = [b"a kem", b"b kem"]
        .map(|seed| suite.kem_keygen(&mut SeededEntropy::new(seed)).unwrap().1)
        .to_vec();
    let parties = [(&admin, &kems[0]), (&other, &kems[1])];
    let mut named_direct = Envelope::new(
        direct.clone(),
        admin.clone(),
        0,
        None,
        Body::Acl(AclOp::Rekey(update(&direct, &admin, &parties, true))),
    );
    assert!(named_direct.seal(&secret, &registry).is_err());
    named_direct.body = Body::Acl(AclOp::Rekey(update(&direct, &admin, &parties, false)));
    named_direct.version = named_direct.body.version();
    assert!(named_direct.seal(&secret, &registry).is_ok());
    let _ = other_secret;
}

#[test]
fn the_operator_role_keeps_earlier_permission_bytes_and_has_its_own_rank() {
    assert_eq!(encode(&Role::Reader).unwrap(), [0]);
    assert_eq!(encode(&Role::Writer).unwrap(), [1]);
    assert_eq!(encode(&Role::Admin).unwrap(), [2]);
    assert_eq!(encode(&Role::Operator).unwrap(), [3]);
    assert!(
        Role::Reader < Role::Writer
            && Role::Writer < Role::Operator
            && Role::Operator < Role::Admin
    );
}

#[test]
fn an_inline_digest_encodes_as_its_byte_vector() {
    use airc_crypto::Digest;
    for len in [0, 1, 32, 64] {
        let bytes: Vec<u8> = (0..len).map(|i| i as u8).collect();
        let digest = Digest::new(Classic::ID, bytes.clone());
        let encoded = encode(&digest).unwrap();
        assert_eq!(encoded, encode(&(Classic::ID, bytes.clone())).unwrap());
        assert_eq!(decode_strict::<Digest>(&encoded).unwrap(), digest);
        assert_eq!(digest.bytes.as_slice(), bytes.as_slice());
    }
    let long = encode(&(Classic::ID, vec![7u8; 65])).unwrap();
    assert!(decode_strict::<Digest>(&long).is_err());
    let (short, longer) = (
        Digest::new(Classic::ID, vec![1, 2]),
        Digest::new(Classic::ID, vec![1, 2, 0]),
    );
    assert!(short < longer, "ordered as byte vectors");
    // 32-byte digests compare by words: the order must be the bytes' order.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..2_000 {
        let mut a: Vec<u8> = (0..32).map(|_| next() as u8).collect();
        let mut b = a.clone();
        let at = (next() % 32) as usize;
        b[at] = next() as u8;
        if next() % 2 == 0 {
            std::mem::swap(&mut a, &mut b);
        }
        let (da, db) = (
            Digest::new(Classic::ID, a.clone()),
            Digest::new(Classic::ID, b.clone()),
        );
        assert_eq!(da.cmp(&db), a.cmp(&b));
        assert_eq!(da == db, a == b);
    }
}

#[test]
fn a_shared_public_key_encodes_as_its_byte_vector() {
    use airc_crypto::{PublicKey, SuiteId};
    let key = PublicKey::new(SuiteId(0x0102), vec![1, 2, 3]);
    let encoded = encode(&key).unwrap();
    // Suite 0x0102 as a varint, then the length and the bytes.
    assert_eq!(encoded, [0x82, 0x02, 0x03, 0x01, 0x02, 0x03]);
    assert_eq!(decode_strict::<PublicKey>(&encoded).unwrap(), key);
    for len in [0, 1, 32, 1952] {
        let bytes: Vec<u8> = (0..len).map(|i| i as u8).collect();
        let key = PublicKey::new(Classic::ID, bytes.clone());
        let encoded = encode(&key).unwrap();
        assert_eq!(encoded, encode(&(Classic::ID, bytes)).unwrap());
        assert_eq!(decode_strict::<PublicKey>(&encoded).unwrap(), key);
    }
}

#[test]
fn introduction_frames_bind_the_recipient_and_authenticate_the_whole_control() {
    use airc_crypto::suites::{Hybrid, PostQuantum};
    use airc_proto::{
        TransportBinding, TransportKind,
        introduction::delivery::{Capability, Control, Frame, Message},
    };
    for suite in [Classic::ID, PostQuantum::ID, Hybrid::ID] {
        let registry = registry();
        let alg = registry.get(suite).unwrap();
        let mut random = SeededEntropy::new(b"introduction frame");
        let (alice, a) = key(suite, "Alice");
        let (bob, b) = key(suite, "Bob");
        let (secret, kem) = alg.kem_keygen(&mut random).unwrap();
        let (wrong, _) = alg.kem_keygen(&mut random).unwrap();
        let cap = Capability {
            route: TransportBinding {
                identity: b.clone(),
                transport: TransportKind::InMemory,
                node_id: vec![1, 2, 3],
                not_after_ms: 123,
            },
            kem,
            route_hints: false,
        };
        let bytes = Frame::advertise(&cap, &bob, &registry).unwrap();
        assert!(matches!(
            Frame::open(&bytes, &a, &wrong, &registry),
            Ok(Frame::Advertise(_))
        ));
        let request = epoch(&group(&a)).0;
        let control = Control {
            sender: a.clone(),
            to: b.clone(),
            request: request.0,
            until_ms: 123,
            message: Message::Ready,
        };
        let mut sealed = Frame::seal(&control, &alice, &cap, &registry, &mut random).unwrap();
        assert!(Frame::recognizes(&sealed));
        assert!(matches!(
            Frame::open(&sealed, &b, &secret, &registry),
            Ok(Frame::Sealed(Control {
                message: Message::Ready,
                ..
            }))
        ));
        assert!(Frame::open(&sealed, &a, &secret, &registry).is_err());
        assert!(Frame::open(&sealed, &b, &wrong, &registry).is_err());
        let mut newer = sealed.clone();
        newer[6] = 99;
        assert!(Frame::open(&newer, &b, &secret, &registry).is_err());
        *sealed.last_mut().unwrap() ^= 1;
        assert!(Frame::open(&sealed, &b, &secret, &registry).is_err());
        sealed.resize(airc_proto::limits::MAX_INTRODUCTION_FRAME_BYTES + 1, 0);
        assert!(Frame::open(&sealed, &b, &secret, &registry).is_err());
    }
}
