//! Stateless protocol rules, exercised on two suites with different key,
//! signature, and digest lengths.

mod support;
use airc_crypto::suites::Classic;
use airc_crypto::suites::insecure::Insecure;
use airc_crypto::{KemPublicKey, KemSecretKey, PublicKey, SeededEntropy};
use airc_proto::{
    AclOp, AuthorLog, BARE_WIRE_VERSION, BareLog, Body, Chain, ChannelId, Content, Envelope,
    EpochKeys, Error, FORWARD_VERSION, Grant, HistoryAccess, KEYLESS_WIRE_VERSION, KeyBundle,
    KeyUpdate, MAX_ENVELOPE_VERSION, MIN_WIRE_VERSION, Mention, MentionTarget, MsgId, Observer,
    ParticipantKind, Role, Sealed, Signed, Slot, Summary, WIRE_VERSION, Wire, Wrap, decode_strict,
    encode,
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

/// Key update at entry `seq` of `author`, wrapped to `recipients`.
fn update(
    channel: &ChannelId,
    author: &PublicKey,
    seq: u64,
    fresh: bool,
    recipients: &[(&PublicKey, &KemPublicKey)],
) -> KeyUpdate {
    update_as(channel, author, seq, fresh, recipients, false)
}

/// As [`update`], with the recipients named when `named`.
fn update_as(
    channel: &ChannelId,
    author: &PublicKey,
    seq: u64,
    fresh: bool,
    recipients: &[(&PublicKey, &KemPublicKey)],
    named: bool,
) -> KeyUpdate {
    let registry = registry();
    let mut entropy = SeededEntropy::new(b"keys");
    let bundle = KeyBundle {
        fresh: fresh
            .then(|| EpochKeys::generate(channel.suite(), &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel,
        author,
        seq,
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
    KeyUpdate { fresh, wraps }
}

/// Genesis operation of `creator` with its first epoch.
fn create(creator: &PublicKey, nonce: u8) -> Body {
    let genesis = genesis(creator, nonce);
    let channel = genesis.channel_id(&registry()).unwrap();
    let keys = update(
        &channel,
        creator,
        0,
        true,
        &[(creator, &genesis.creator_kem)],
    );
    Body::Acl(AclOp::Create(genesis, keys))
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

fn invalid<T: std::fmt::Debug>(result: Result<T, Error>) -> &'static str {
    match result {
        Err(Error::Invalid(reason)) => reason,
        other => panic!("expected Error::Invalid, got {other:?}"),
    }
}

#[test]
fn log_position_rules() {
    let registry = registry();
    let (secret, author) = key(Classic::ID, "alice");
    let channel = group(&author);
    let first = Envelope::open(
        &chat(&channel, &author, Content::text("0"))
            .seal(&secret, &registry)
            .unwrap(),
        &registry,
    )
    .unwrap();

    let mut second = chat(&channel, &author, Content::text("1"));
    second.seq = 1;
    assert_eq!(
        invalid(second.seal(&secret, &registry)),
        "prev must be absent exactly at seq 0"
    );
    second.prev = Some(first.id.clone());
    second.seal(&secret, &registry).unwrap();

    let mut invalid_first = first.envelope;
    invalid_first.control_prev = Some(first.id.clone());
    assert_eq!(
        invalid(invalid_first.seal(&secret, &registry)),
        "control_prev must be absent at seq 0"
    );

    second.seq = u64::MAX;
    assert_eq!(
        invalid(second.seal(&secret, &registry)),
        "log position is too large"
    );
    second.seq = 1;

    second.parents = vec![first.id];
    assert_eq!(
        invalid(second.seal(&secret, &registry)),
        "prev repeated in parents"
    );

    let mut ids: Vec<MsgId> = ["a", "b"]
        .iter()
        .map(|text| {
            let signed = chat(&channel, &author, Content::text(*text))
                .seal(&secret, &registry)
                .unwrap();
            Envelope::open(&signed, &registry).unwrap().id
        })
        .collect();
    ids.sort();
    second.parents = vec![ids[1].clone(), ids[0].clone()];
    assert_eq!(
        invalid(second.seal(&secret, &registry)),
        "parents are not strictly ascending"
    );
    second.parents = vec![ids[0].clone(), ids[0].clone()];
    assert_eq!(
        invalid(second.seal(&secret, &registry)),
        "parents are not strictly ascending"
    );
    second.parents = ids;
    second.seal(&secret, &registry).unwrap();
}

#[test]
fn group_channel_id_is_idempotent_in_the_genesis() {
    let registry = registry();
    let (_, creator) = key(Classic::ID, "alice");
    let id = genesis(&creator, 0).channel_id(&registry).unwrap();
    assert_eq!(id, genesis(&creator, 0).channel_id(&registry).unwrap());
    assert_ne!(id, genesis(&creator, 1).channel_id(&registry).unwrap());
    assert!(!id.is_direct());
}

#[test]
fn genesis_must_match_channel_and_author() {
    let registry = registry();
    let (secret, creator) = key(Classic::ID, "alice");
    let (other_secret, other) = key(Classic::ID, "bob");
    let channel = group(&creator);
    let create = |author: &PublicKey, nonce| {
        Envelope::new(
            channel.clone(),
            author.clone(),
            0,
            None,
            create(&creator, nonce),
        )
    };

    create(&creator, 0).seal(&secret, &registry).unwrap();
    assert_eq!(
        invalid(create(&creator, 1).seal(&secret, &registry)),
        "genesis does not hash to the channel ID"
    );
    assert_eq!(
        invalid(create(&other, 0).seal(&other_secret, &registry)),
        "genesis is not the creator's entry 0"
    );
}

#[test]
fn direct_channel_is_symmetric_and_has_no_acl() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let (_, carol) = key(Classic::ID, "carol");
    let (_, foreign) = key(Insecure::ID, "dave");

    let channel = ChannelId::direct(&alice, &bob, &registry).unwrap();
    assert_eq!(channel, ChannelId::direct(&bob, &alice, &registry).unwrap());
    assert_ne!(
        channel,
        ChannelId::direct(&alice, &carol, &registry).unwrap()
    );
    assert!(channel.is_direct());
    assert_eq!(
        invalid(ChannelId::direct(&alice, &alice, &registry)),
        "direct channel needs two distinct members"
    );
    assert_eq!(
        invalid(ChannelId::direct(&alice, &foreign, &registry)),
        "direct channel members use different suites"
    );

    let message = chat(&channel, &alice, Content::text("hi"));
    message.seal(&secret, &registry).unwrap();
    assert!(message.addresses(&opened(&message), &bob, &bob));
    assert!(!message.addresses(&opened(&message), &alice, &alice));

    let grant = Envelope::new(
        channel,
        alice,
        0,
        None,
        Body::Acl(AclOp::Grant(Grant {
            subject: carol,
            chain: Vec::new(),
            role: Role::Writer,
            history: HistoryAccess::Full,
            kem_key: kem("carol").1,
            keys: KeyUpdate::default(),
        })),
    );
    assert_eq!(
        invalid(grant.seal(&secret, &registry)),
        "ACL operation in a direct channel"
    );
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
fn auth_is_required_exactly_outside_direct_channels_and_genesis() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let group = group(&alice);
    let direct = ChannelId::direct(&alice, &bob, &registry).unwrap();
    let rule = "auth must be empty in direct channels and on the genesis, and present otherwise";

    let mut in_group = chat(&group, &alice, Content::text("x"));
    in_group.seal(&secret, &registry).unwrap();
    in_group.auth.clear();
    assert_eq!(invalid(in_group.seal(&secret, &registry)), rule);

    let mut in_direct = chat(&direct, &alice, Content::text("x"));
    in_direct.seal(&secret, &registry).unwrap();
    in_direct.auth = vec![MsgId(direct.digest().clone())];
    assert_eq!(invalid(in_direct.seal(&secret, &registry)), rule);

    let mut create = entry(&group, &alice, create(&alice, 0));
    create.seal(&secret, &registry).unwrap();
    create.auth = vec![MsgId(group.digest().clone())];
    assert_eq!(invalid(create.seal(&secret, &registry)), rule);
}

#[test]
fn wire_messages_round_trip() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let alice_key = alice.clone();
    let channel = group(&alice);
    let signed = chat(&channel, &alice, Content::text("x"))
        .seal(&secret, &registry)
        .unwrap();
    for wire in [
        Wire::Envelopes(vec![signed.clone()]),
        Wire::Fork {
            first: signed.clone(),
            second: signed,
        },
        Wire::Sync {
            bindings: Vec::new(),
            summaries: vec![Summary {
                channel: channel.clone(),
                have: vec![AuthorLog {
                    author: alice.clone(),
                    ranges: vec![(0, 3), (7, 7)],
                    head: MsgId(channel.digest().clone()),
                }],
                forks: [(alice.clone(), 9)].into(),
                subscribed: Default::default(),
                retain_since_ms: Some(1_000),
                retain_from_ms: Some(950),
                window: Default::default(),
                main: true,
                bare: vec![BareLog {
                    author: alice,
                    ranges: vec![(4, 6)],
                    heads: vec![MsgId(channel.digest().clone())],
                }],
            }],
            reply: true,
        },
    ] {
        let mut bytes = wire.to_bytes().unwrap();
        assert_eq!(bytes[0], WIRE_VERSION);
        // Sync 11 names a summary's authors; they resolve to the same keys.
        let decoded = match Wire::from_bytes(&bytes).unwrap() {
            Wire::NamedSync {
                bindings,
                summaries,
                reply,
            } => Wire::Sync {
                bindings,
                summaries: summaries
                    .into_iter()
                    .map(|named| {
                        named.resolve(|name| {
                            (*name == airc_proto::author_name(&alice_key))
                                .then(|| alice_key.clone())
                        })
                    })
                    .collect(),
                reply,
            },
            other => other,
        };
        assert_eq!(decoded, wire);

        // Sync 9 is sync 10 without the summaries' bare positions.
        let ten = wire.to_bytes_as(BARE_WIRE_VERSION).unwrap();
        assert_eq!(Wire::from_bytes(&ten).unwrap(), wire);
        let old = wire.to_bytes_as(MIN_WIRE_VERSION).unwrap();
        assert_eq!(old[0], MIN_WIRE_VERSION);
        let mut expected = wire.clone();
        if let Wire::Sync { summaries, .. } = &mut expected {
            summaries
                .iter_mut()
                .for_each(|summary| summary.bare.clear());
        } else {
            assert_eq!(old[1..], ten[1..]);
        }
        assert_eq!(Wire::from_bytes(&old).unwrap(), expected);
        assert!(wire.to_bytes_as(MIN_WIRE_VERSION - 1).is_err());

        for version in [MIN_WIRE_VERSION - 1, WIRE_VERSION + 1] {
            bytes[0] = version;
            assert_eq!(
                invalid(Wire::from_bytes(&bytes)),
                "unsupported wire version"
            );
        }
    }
    assert_eq!(invalid(Wire::from_bytes(&[])), "empty datagram");
}

#[test]
fn a_payload_cut_of_its_author_joins_back_byte_for_byte() {
    let registry = airc_crypto::Registry::default();
    for suite in [Classic::ID, airc_crypto::suites::Hybrid::ID] {
        let (secret, alice) = registry
            .get(suite)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(b"rows"))
            .unwrap();
        let signed = chat(&group(&alice), &alice, Content::text("kept once"))
            .seal(&secret, &registry)
            .unwrap();
        let (cut, author) = airc_proto::cut_author(signed.payload()).unwrap();
        assert_eq!(author, alice);
        let key = encode(&alice).unwrap().len();
        assert_eq!(cut.len() + key, signed.payload().len());
        assert_eq!(
            airc_proto::join_author(&cut, &author).unwrap(),
            signed.payload()
        );
        assert!(airc_proto::join_author(&cut[..1], &author).is_err());
    }
}

#[test]
fn keyless_batches_carry_each_author_key_once() {
    let registry = airc_crypto::Registry::default();
    for suite in [Classic::ID, airc_crypto::suites::Hybrid::ID] {
        let (secret, alice) = registry
            .get(suite)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(b"keyless"))
            .unwrap();
        let channel = group(&alice);
        let batch: Vec<_> = ["one", "two", "three"]
            .into_iter()
            .map(|text| {
                chat(&channel, &alice, Content::text(text))
                    .seal(&secret, &registry)
                    .unwrap()
            })
            .collect();
        // A payload that is no envelope travels whole.
        let whole = Signed::<Envelope>::from_parts(vec![7; 9], batch[0].signature().clone());
        let wire = Wire::Envelopes(batch.iter().cloned().chain([whole]).collect());
        let keyless = wire.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap();
        let full = wire.to_bytes_as(BARE_WIRE_VERSION).unwrap();
        assert_eq!(Wire::from_bytes(&keyless).unwrap(), wire);
        // One key for the batch instead of three; an item's key index, its
        // tags, its empty list of other keys and its seal's tag take a few
        // bytes.
        let key = encode(&alice).unwrap().len();
        assert!(
            full.len() - keyless.len() >= 2 * (key - 9),
            "{suite}: {} bytes keyless, {} with every key",
            keyless.len(),
            full.len()
        );
    }
}

/// A run's signature travels once in a batch; each entry keeps its path.
#[test]
fn keyless_batches_carry_each_run_signature_once() {
    let registry = airc_crypto::Registry::default();
    let suite = airc_crypto::suites::Hybrid::ID;
    let (secret, alice) = registry
        .get(suite)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(b"runs"))
        .unwrap();
    let channel = group(&alice);
    let run: Vec<_> = (0..8)
        .map(|seq| {
            detachable_chat(
                &channel,
                &alice,
                seq,
                airc_proto::RUN_ENVELOPE_VERSION,
                "hello",
            )
        })
        .collect();
    let sealed: Vec<_> = Envelope::seal_run(run, &secret, &registry)
        .unwrap()
        .into_iter()
        .map(|(signed, _)| signed)
        .collect();
    let wire = Wire::Envelopes(sealed.clone());
    let bytes = wire.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap();
    let Wire::Envelopes(received) = Wire::from_bytes(&bytes).unwrap() else {
        panic!("a batch of envelopes");
    };
    assert_eq!(received, sealed);
    for signed in &received {
        Envelope::open(signed, &registry).unwrap();
    }
    let signature = airc_proto::RunProof::decode(sealed[0].signature())
        .unwrap()
        .signature;
    let full: usize = sealed
        .iter()
        .map(|signed| signed.signature().bytes.len())
        .sum();
    let once = full - 7 * signature.bytes.len();
    let payloads: usize = sealed.iter().map(|signed| signed.payload().len()).sum();
    assert!(
        bytes.len() < payloads + once,
        "{} bytes for {payloads} of payload and {once} of proofs",
        bytes.len()
    );
}

/// A sync 11 batch bounds the signatures it holds to verify, a run's
/// counted once, and holds a whole run; earlier versions bound envelopes.
#[test]
fn sync_11_batches_bound_signatures_to_verify() {
    let registry = airc_crypto::Registry::default();
    let (secret, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let run = |first: u64, count: u64| -> Vec<Signed<Envelope>> {
        let entries = (first..first + count)
            .map(|seq| {
                detachable_chat(
                    &channel,
                    &alice,
                    seq,
                    airc_proto::RUN_ENVELOPE_VERSION,
                    "hi",
                )
            })
            .collect();
        Envelope::seal_run(entries, &secret, &registry)
            .unwrap()
            .into_iter()
            .map(|(signed, _)| signed)
            .collect()
    };
    let decodes = |envelopes: Vec<Signed<Envelope>>, version| {
        Wire::from_bytes(&Wire::Envelopes(envelopes).to_bytes_as(version).unwrap()).is_ok()
    };
    let whole = |count: usize| -> Vec<Signed<Envelope>> {
        (0..count)
            .map(|n| {
                chat(&channel, &alice, Content::text(format!("whole {n}")))
                    .seal(&secret, &registry)
                    .unwrap()
            })
            .collect()
    };
    let most = airc_proto::limits::MAX_BATCH_ENTRIES as u64;
    assert!(decodes(run(0, most), KEYLESS_WIRE_VERSION));
    let mut past = run(0, most);
    past.extend(run(most, 1));
    assert!(!decodes(past, KEYLESS_WIRE_VERSION));
    let signatures = airc_proto::limits::MAX_BATCH;
    assert!(decodes(whole(signatures), KEYLESS_WIRE_VERSION));
    assert!(!decodes(whole(signatures + 1), KEYLESS_WIRE_VERSION));
    assert!(!decodes(run(0, signatures as u64 + 1), BARE_WIRE_VERSION));
}

#[test]
fn sync_11_batches_cut_only_keys_the_batch_repeats() {
    let registry = registry();
    let suite = registry.get(airc_crypto::suites::Hybrid::ID).unwrap();
    let (secret, admin) = suite.sig_keygen(&mut SeededEntropy::new(b"admin")).unwrap();
    let channel = group(&admin);
    let members: Vec<(PublicKey, KemPublicKey)> = (0..8u8)
        .map(|seed| {
            let key = suite
                .sig_keygen(&mut SeededEntropy::new(&[seed, 1]))
                .unwrap()
                .1;
            let kem = suite
                .kem_keygen(&mut SeededEntropy::new(&[seed, 2]))
                .unwrap()
                .1;
            (key, kem)
        })
        .collect();
    // The admin, author of both updates, is also a recipient of each.
    let admin_kem = suite
        .kem_keygen(&mut SeededEntropy::new(b"admin kem"))
        .unwrap()
        .1;
    let recipients: Vec<_> = members
        .iter()
        .map(|(key, kem)| (key, kem))
        .chain([(&admin, &admin_kem)])
        .collect();
    let batch: Vec<_> = (0..2u64)
        .map(|seq| {
            let mut envelope = entry(
                &channel,
                &admin,
                Body::Acl(AclOp::Rekey(update(
                    &channel,
                    &admin,
                    seq,
                    true,
                    &recipients,
                ))),
            );
            envelope.seq = seq;
            envelope.prev = seq.checked_sub(1).map(|_| MsgId(channel.digest().clone()));
            envelope.seal(&secret, &registry).unwrap()
        })
        .collect();
    let wire = Wire::Envelopes(batch);
    let keyless = wire.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap();
    let full = wire.to_bytes_as(BARE_WIRE_VERSION).unwrap();
    assert_eq!(Wire::from_bytes(&keyless).unwrap(), wire);
    // Nine distinct keys occur twenty times, as the two authors and the
    // nine recipients of each update; the batch sends each once.
    let key = encode(&admin).unwrap().len();
    assert!(
        full.len() >= keyless.len() + 11 * (key - 16),
        "{} bytes keyless, {} with every key",
        keyless.len(),
        full.len()
    );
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
            Body::Acl(AclOp::Rekey(update_as(
                &channel,
                &admin,
                0,
                true,
                &recipients,
                named,
            ))),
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
        Body::Acl(AclOp::Rekey(update_as(
            &direct, &admin, 0, true, &parties, true,
        ))),
    );
    assert!(named_direct.seal(&secret, &registry).is_err());
    named_direct.body = Body::Acl(AclOp::Rekey(update_as(
        &direct, &admin, 0, true, &parties, false,
    )));
    named_direct.version = named_direct.body.version();
    assert!(named_direct.seal(&secret, &registry).is_ok());
    let _ = other_secret;
}

#[test]
fn sync_11_summaries_name_authors_by_fingerprint() {
    let registry = airc_crypto::Registry::default();
    let suite = registry.get(airc_crypto::suites::Hybrid::ID).unwrap();
    let keys: Vec<_> = (0..16u8)
        .map(|seed| {
            suite
                .sig_keygen(&mut SeededEntropy::new(&[seed]))
                .unwrap()
                .1
        })
        .collect();
    let channel = group(&keys[0]);
    let summary = |authors: usize| Wire::Sync {
        bindings: Vec::new(),
        summaries: vec![Summary {
            have: keys[..authors]
                .iter()
                .enumerate()
                .map(|(seq, author)| AuthorLog {
                    author: author.clone(),
                    ranges: vec![(0, 1_000 + seq as u64)],
                    head: MsgId(channel.digest().clone()),
                })
                .collect(),
            ..Summary::empty(channel.clone())
        }],
        reply: false,
    };
    for version in [BARE_WIRE_VERSION, KEYLESS_WIRE_VERSION] {
        let per_author = (summary(16).to_bytes_as(version).unwrap().len()
            - summary(0).to_bytes_as(version).unwrap().len())
            / 16;
        if version >= KEYLESS_WIRE_VERSION {
            assert!(per_author <= 120, "{per_author} bytes per author");
        } else {
            assert!(per_author > 2_000, "{per_author} bytes per author");
        }
    }
}

#[test]
fn membership_and_cards_are_control_entries() {
    let (_, alice) = key(Classic::ID, "alice");
    let chat = Body::Chat {
        content: Content::text("x"),
        reply_to: None,
    };
    let card = Body::Card(airc_proto::Card {
        display_name: "alice".into(),
        kind: ParticipantKind::Human,
        chain: Vec::new(),
        model: None,
        skills: Vec::new(),
        about: String::new(),
        avatar: None,
    });
    let status = Body::Status(airc_proto::Status {
        emoji: None,
        text: "away".into(),
        until_ms: None,
    });
    assert!(Body::Acl(AclOp::Leave).is_control());
    assert!(status.is_control());
    assert!(create(&alice, 0).is_control());
    assert!(card.is_control());
    assert!(!chat.is_control());
}

#[test]
fn key_carrying_operations_are_checked_without_state() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let (_, watcher) = key(Classic::ID, "watcher");
    let (alice_kem, bob_kem, watcher_kem) = (kem("creator").1, kem("bob").1, kem("watcher").1);

    // The first epoch must reach the creator and every observer.
    let mut genesis = genesis(&alice, 0);
    genesis.observers = vec![Observer {
        identity: watcher.clone(),
        kem_key: watcher_kem.clone(),
    }];
    let channel = genesis.channel_id(&registry).unwrap();
    let both = update(
        &channel,
        &alice,
        0,
        true,
        &[(&alice, &alice_kem), (&watcher, &watcher_kem)],
    );
    let without_observer = update(&channel, &alice, 0, true, &[(&alice, &alice_kem)]);
    let create = |keys| {
        entry(
            &channel,
            &alice,
            Body::Acl(AclOp::Create(genesis.clone(), keys)),
        )
    };
    create(both).seal(&secret, &registry).unwrap();
    assert_eq!(
        invalid(create(without_observer).seal(&secret, &registry)),
        "first epoch must be wrapped to the creator and every observer"
    );

    // A revoke always starts an epoch.
    let revoke = entry(
        &channel,
        &alice,
        Body::Acl(AclOp::Revoke {
            subject: bob.clone(),
            through_seq: None,
            dependents: Vec::new(),
            keys: KeyUpdate::default(),
        }),
    );
    assert_eq!(
        invalid(revoke.seal(&secret, &registry)),
        "revoke must create an epoch"
    );

    // A direct channel carries key exchange and no other ACL operation.
    let direct = ChannelId::direct(&alice, &bob, &registry).unwrap();
    let pair = update(
        &direct,
        &alice,
        0,
        true,
        &[(&alice, &alice_kem), (&bob, &bob_kem)],
    );
    let alone = update(&direct, &alice, 0, true, &[(&alice, &alice_kem)]);
    let rekey = |keys| entry(&direct, &alice, Body::Acl(AclOp::Rekey(keys)));
    rekey(pair).seal(&secret, &registry).unwrap();
    assert_eq!(
        invalid(rekey(alone).seal(&secret, &registry)),
        "direct channel epoch must be wrapped to its two members"
    );
    assert_eq!(
        invalid(entry(&direct, &alice, Body::Acl(AclOp::Leave)).seal(&secret, &registry)),
        "ACL operation in a direct channel"
    );
}

#[test]
fn sub_channel_tag_is_signed_and_limited_to_group_content() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let group = group(&alice);
    let direct = ChannelId::direct(&alice, &bob, &registry).unwrap();
    let tag = Some(MsgId(group.digest().clone()));
    let rule = "sub-channel tag outside group content";

    let untagged = chat(&group, &alice, Content::text("x"));
    let mut tagged = untagged.clone();
    tagged.sub = tag.clone();
    let plain_id = Envelope::open(&untagged.seal(&secret, &registry).unwrap(), &registry)
        .unwrap()
        .id;
    let opened = Envelope::open(&tagged.seal(&secret, &registry).unwrap(), &registry).unwrap();
    assert_eq!(opened.envelope.sub, tag);
    assert_ne!(opened.id, plain_id);

    let mut in_direct = chat(&direct, &alice, Content::text("x"));
    in_direct.sub = Some(MsgId(direct.digest().clone()));
    assert_eq!(invalid(in_direct.seal(&secret, &registry)), rule);

    let mut on_acl = entry(&group, &alice, Body::Acl(AclOp::Leave));
    on_acl.sub = tag.clone();
    assert_eq!(invalid(on_acl.seal(&secret, &registry)), rule);

    let epoch = MsgId(group.digest().clone());
    let keys =
        EpochKeys::generate(Classic::ID, &registry, &mut SeededEntropy::new(b"sub")).unwrap();
    let announcement = Body::Subchannel(airc_proto::SubOp::Create {
        parent: None,
        name: "build".into(),
        description: String::new(),
    });
    let sealed = Sealed::seal(
        slot(&group, &alice),
        Chain::Control,
        &epoch,
        &keys,
        &announcement,
        &registry,
    )
    .unwrap();
    let mut on_control = entry(&group, &alice, Body::Sealed(sealed));
    on_control.seal(&secret, &registry).unwrap();
    on_control.sub = tag;
    assert_eq!(invalid(on_control.seal(&secret, &registry)), rule);

    let (_, foreign) = key(Insecure::ID, "x");
    let mut wrong_suite = chat(&group, &alice, Content::text("x"));
    wrong_suite.sub = Some(MsgId(self::group(&foreign).digest().clone()));
    assert_eq!(
        invalid(wrong_suite.seal(&secret, &registry)),
        "message reference uses another suite"
    );
}

#[test]
fn only_acl_operations_travel_unencrypted() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let plain = entry(
        &channel,
        &alice,
        Body::Chat {
            content: Content::text("x"),
            reply_to: None,
        },
    );
    assert_eq!(
        invalid(plain.seal(&secret, &registry)),
        "body is not sealed"
    );
    entry(&channel, &alice, Body::Acl(AclOp::Leave))
        .seal(&secret, &registry)
        .unwrap();
    chat(&channel, &alice, Content::text("x"))
        .seal(&secret, &registry)
        .unwrap();

    // A key request is the one other body in the clear: its author may
    // hold no key. It cannot be sealed, tagged, or sent in a direct channel.
    let request = Body::KeyRequest { delivery: None };
    entry(&channel, &alice, request.clone())
        .seal(&secret, &registry)
        .unwrap();
    let (id, keys) = epoch(&channel);
    assert_eq!(
        invalid(Sealed::seal(
            slot(&channel, &alice),
            Chain::Control,
            &id,
            &keys,
            &request,
            &registry
        )),
        "body kind cannot be sealed"
    );
    let tagged = Envelope {
        sub: Some(MsgId(registry.get(Classic::ID).unwrap().hash(&[b"sub"]))),
        ..entry(&channel, &alice, request.clone())
    };
    assert_eq!(
        invalid(tagged.seal(&secret, &registry)),
        "sub-channel tag outside group content"
    );
    let (_, bob) = key(Classic::ID, "bob");
    let direct = ChannelId::direct(&alice, &bob, &registry).unwrap();
    assert_eq!(
        invalid(entry(&direct, &alice, request).seal(&secret, &registry)),
        "key request in a direct channel"
    );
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
fn demotions_use_version_18_and_keep_earlier_envelopes_compatible() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let channel = group(&alice);
    let mut demotion = entry(
        &channel,
        &alice,
        Body::Acl(AclOp::Demote {
            subject: bob,
            admission: MsgId(channel.digest().clone()),
            role: Role::Reader,
            through_seq: Some(2),
            dependents: Vec::new(),
        }),
    );
    assert_eq!(demotion.version, 18);
    let signed = demotion.seal(&secret, &registry).unwrap();
    assert_eq!(
        Envelope::open(&signed, &registry).unwrap().envelope,
        demotion
    );
    demotion.version = 17;
    assert_eq!(
        invalid(demotion.seal(&secret, &registry)),
        "body is not of the envelope version"
    );
    let mut genesis = entry(&channel, &alice, create(&alice, 0));
    assert_eq!(genesis.version, 17);
    genesis.seal(&secret, &registry).unwrap();
    genesis.version = 18;
    assert_eq!(
        invalid(genesis.seal(&secret, &registry)),
        "body is not of the envelope version"
    );
}

#[test]
fn forge_settings_take_envelope_version_20_and_plain_addresses() {
    use airc_proto::{
        ChannelChange, FORGE_ENVELOPE_VERSION, ForgeLink, ForgeProvider, OPERATOR_ENVELOPE_VERSION,
        SubChange, SubOp,
    };
    let (_, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let link = |provider, base_url: &str, repository: Option<&str>| ForgeLink {
        provider,
        base_url: base_url.to_owned(),
        repository: repository.map(str::to_owned),
    };
    let github = link(
        ForgeProvider::Github,
        "https://github.com",
        Some("team/project"),
    );
    let setting = Body::Subchannel(SubOp::Channel {
        previous: None,
        change: ChannelChange::Forge(Some(github.clone())),
    });
    let sub_setting = Body::Subchannel(SubOp::Edit {
        sub: MsgId(channel.digest().clone()),
        previous: MsgId(channel.digest().clone()),
        change: SubChange::Forge(None),
    });
    let rename = Body::Subchannel(SubOp::Edit {
        sub: MsgId(channel.digest().clone()),
        previous: MsgId(channel.digest().clone()),
        change: SubChange::Rename("web".into()),
    });
    assert_eq!(setting.version(), FORGE_ENVELOPE_VERSION);
    assert_eq!(sub_setting.version(), FORGE_ENVELOPE_VERSION);
    assert_eq!(rename.version(), OPERATOR_ENVELOPE_VERSION);

    let mut envelope = entry(&channel, &alice, setting.clone());
    envelope.opened(&setting).unwrap();
    envelope.opened(&sub_setting).unwrap();
    assert_eq!(
        invalid(envelope.opened(&rename)),
        "body is not of the envelope version"
    );
    for version in [
        OPERATOR_ENVELOPE_VERSION,
        airc_proto::LEGACY_ENVELOPE_VERSION,
    ] {
        envelope.version = version;
        assert_eq!(
            invalid(envelope.opened(&setting)),
            "body is not of the envelope version"
        );
        envelope.opened(&rename).unwrap();
    }

    github.validate().unwrap();
    link(
        ForgeProvider::Gitlab,
        "http://forge.lan/git/",
        Some("a/b/c"),
    )
    .validate()
    .unwrap();
    for (forge, reason) in [
        (
            link(ForgeProvider::Github, "ftp://github.com", None),
            "forge address is not HTTP or HTTPS",
        ),
        (
            link(ForgeProvider::Github, "https://", None),
            "forge address is not a plain base address",
        ),
        (
            link(ForgeProvider::Github, "https://user@github.com", None),
            "forge address is not a plain base address",
        ),
        (
            link(ForgeProvider::Github, "https://github.com/?q", None),
            "forge address is not a plain base address",
        ),
        (
            link(ForgeProvider::Github, "https://git hub.com", None),
            "forge address is not a plain base address",
        ),
        (
            link(ForgeProvider::Github, "https://github.com", Some("a/b/c")),
            "invalid forge repository",
        ),
        (
            link(ForgeProvider::Gitlab, "https://gitlab.com", Some("a/../b")),
            "invalid forge repository",
        ),
    ] {
        assert_eq!(invalid(forge.validate()), reason, "{forge:?}");
    }
    let long = "a".repeat(airc_proto::limits::MAX_FORGE_URL_BYTES);
    assert!(
        link(ForgeProvider::Github, &format!("https://{long}"), None)
            .validate()
            .is_err()
    );
}

#[test]
fn forwards_keep_their_version_and_chat_moves_to_version_21() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let source = group(&key(Classic::ID, "bob").1);
    let forward = Body::Forward {
        channel: source.clone(),
        message: MsgId(source.digest().clone()),
        content: Content::text("look at this"),
    };
    let chat = Body::Chat {
        content: Content::text("plain"),
        reply_to: None,
    };
    assert_eq!(forward.version(), airc_proto::OPERATOR_ENVELOPE_VERSION);
    assert_eq!(chat.version(), airc_proto::DETACHABLE_ENVELOPE_VERSION);
    assert!(!forward.is_control());
    assert_eq!(forward.content(), Some(&Content::text("look at this")));

    // Sealed as content, in an envelope of the forward version.
    let (epoch, keys) = epoch(&channel);
    let slot = slot(&channel, &alice);
    let sealed = Sealed::seal(slot, Chain::Content, &epoch, &keys, &forward, &registry).unwrap();
    let mut envelope = entry(&channel, &alice, Body::Sealed(sealed.clone()));
    envelope.version = FORWARD_VERSION;
    let opened = Envelope::open(&envelope.seal(&secret, &registry).unwrap(), &registry).unwrap();
    let body = sealed.open(slot, &keys, &registry).unwrap();
    assert_eq!(body, forward);
    opened.envelope.opened(&body).unwrap();
    assert_eq!(
        invalid(opened.envelope.opened(&chat)),
        "body is not of the envelope version"
    );
    // In an envelope of the ordinary version, a forward is refused.
    envelope.version = airc_proto::LEGACY_ENVELOPE_VERSION;
    assert_eq!(
        invalid(envelope.opened(&forward)),
        "body is not of the envelope version"
    );

    envelope.opened(&chat).unwrap();
    envelope.version = airc_proto::OPERATOR_ENVELOPE_VERSION;
    envelope.opened(&forward).unwrap();

    // Future versions are refused before interpreting their payload.
    envelope.version = MAX_ENVELOPE_VERSION + 1;
    assert_eq!(
        invalid(envelope.seal(&secret, &registry)),
        "unsupported envelope version"
    );
    let mut genesis = entry(&channel, &alice, create(&alice, 0));
    genesis.version = FORWARD_VERSION;
    assert_eq!(
        invalid(genesis.seal(&secret, &registry)),
        "body is not of the envelope version"
    );

    // The forwarded message is of its channel's suite.
    let (_, insecure) = key(Insecure::ID, "carol");
    let mismatched = Body::Forward {
        channel: group(&insecure),
        message: MsgId(source.digest().clone()),
        content: Content::text(""),
    };
    assert_eq!(
        invalid(Sealed::seal(
            slot,
            Chain::Content,
            &epoch,
            &keys,
            &mismatched,
            &registry
        )),
        "forwarded message is not of its channel's suite"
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
