//! Stateless protocol rules, exercised on two suites with different key,
//! signature, and digest lengths.

use std::sync::Arc;

use airc_crypto::suites::Classic;
use airc_crypto::suites::insecure::Insecure;
use airc_crypto::{
    KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey, SeededEntropy, Signature, SuiteId,
};
use airc_proto::{
    AclOp, AuthorLog, AvatarFormat, BareLog, Body, Chain, ChannelId, ChannelScope, Content,
    Delegation, Envelope, EpochKeys, Error, FORWARD_VERSION, Genesis, Grant, HistoryAccess,
    IdemKey, KeyBundle, KeyUpdate, MAX_ENVELOPE_VERSION, MIN_WIRE_VERSION, Mention, MentionTarget,
    MsgId, Observer, ParticipantKind, Role, Sealed, Signable, Signed, Slot, Span, Summary,
    TransportBinding, TransportKind, WIRE_VERSION, Wire, Wrap, decode_strict, encode,
    signing_input, verify_chain,
};

fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register(Arc::new(Insecure)).unwrap();
    registry
}

fn key(suite: SuiteId, seed: &str) -> (SecretKey, PublicKey) {
    registry()
        .get(suite)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
        .unwrap()
}

fn genesis(creator: &PublicKey, nonce: u8) -> Genesis {
    Genesis {
        suite: creator.suite,
        creator: creator.clone(),
        name: "ops".into(),
        creator_kem: kem("creator").1,
        creator_chain: Vec::new(),
        nonce: [nonce; 16],
        observers: Vec::new(),
        max_hops: airc_proto::limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: airc_proto::limits::DEFAULT_MAX_SUBS,
    }
}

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
            Wrap::seal(slot, recipient, kem, &bundle, &registry, &mut entropy).unwrap()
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

fn group(creator: &PublicKey) -> ChannelId {
    genesis(creator, 0).channel_id(&registry()).unwrap()
}

/// Keys of the one epoch the tests seal under.
fn epoch(channel: &ChannelId) -> (MsgId, EpochKeys) {
    let keys = EpochKeys::generate(
        channel.suite(),
        &registry(),
        &mut SeededEntropy::new(b"test epoch"),
    )
    .unwrap();
    (MsgId(channel.digest().clone()), keys)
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
    let declaration = Body::Quorum(QuorumOp::Declare {
        declaration: QuorumDeclaration {
            name: "quorum".into(),
            electorate: Electorate::Owners(owners),
            threshold: Threshold::TwoThirds,
            consistency: Consistency::Strict,
            kind: QuorumKind::Vote { deadline_ms: 10 },
        },
        roster: epoch.clone(),
    });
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
    let relay = Body::Quorum(QuorumOp::DeclarationProof(signed));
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

fn slot<'a>(channel: &'a ChannelId, author: &'a PublicKey) -> Slot<'a> {
    Slot {
        channel,
        author,
        seq: 0,
    }
}

/// Entry 0 of `author` with a sealed chat message.
fn try_chat(channel: &ChannelId, author: &PublicKey, content: Content) -> Result<Envelope, Error> {
    let (id, keys) = epoch(channel);
    let body = Body::Chat {
        content,
        reply_to: None,
    };
    let sealed = Sealed::seal(
        slot(channel, author),
        Chain::Content,
        &id,
        &keys,
        &body,
        &registry(),
    )?;
    Ok(entry(channel, author, Body::Sealed(sealed)))
}

fn chat(channel: &ChannelId, author: &PublicKey, content: Content) -> Envelope {
    try_chat(channel, author, content).unwrap()
}

/// The decrypted body of an entry made by [`chat`].
fn opened(envelope: &Envelope) -> Body {
    let Body::Sealed(sealed) = &envelope.body else {
        return envelope.body.clone();
    };
    let (_, keys) = epoch(&envelope.channel);
    sealed
        .open(
            slot(&envelope.channel, &envelope.author),
            &keys,
            &registry(),
        )
        .unwrap()
}

/// Entry 0 of `author`, citing a placeholder ACL reference where one is required.
fn entry(channel: &ChannelId, author: &PublicKey, body: Body) -> Envelope {
    let mut envelope = Envelope::new(channel.clone(), author.clone(), 0, None, body);
    if !channel.is_direct() && !matches!(envelope.body, Body::Acl(AclOp::Create(..))) {
        envelope.auth = vec![MsgId(channel.digest().clone())];
    }
    envelope
}

fn delegation(issuer: &PublicKey, subject: &PublicKey) -> Delegation {
    Delegation {
        issuer: issuer.clone(),
        subject: subject.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Any,
        not_before_ms: 1_000,
        not_after_ms: Some(2_000),
        sub: false,
    }
}

fn invalid<T: std::fmt::Debug>(result: Result<T, Error>) -> &'static str {
    match result {
        Err(Error::Invalid(reason)) => reason,
        other => panic!("expected Error::Invalid, got {other:?}"),
    }
}

fn chain_error<T: std::fmt::Debug>(result: Result<T, Error>) -> &'static str {
    match result {
        Err(Error::Chain(reason)) => reason,
        other => panic!("expected Error::Chain, got {other:?}"),
    }
}

#[test]
fn envelope_round_trips_on_every_suite() {
    let registry = registry();
    for suite in [Classic::ID, Insecure::ID] {
        let (secret, author) = key(suite, "alice");
        let channel = group(&author);
        let envelope = chat(&channel, &author, Content::text("hello"));
        let signed = envelope.seal(&secret, &registry).unwrap();

        let wire = encode(&signed).unwrap();
        let received: Signed<Envelope> = decode_strict(&wire).unwrap();
        let verified = Envelope::open(&received, &registry).unwrap();

        assert_eq!(verified.envelope, envelope);
        assert_eq!(verified.id.0.suite, suite);
    }
}

#[test]
fn id_is_a_function_of_content_only() {
    let registry = registry();
    let (secret, author) = key(Classic::ID, "alice");
    let channel = group(&author);
    let envelope = chat(&channel, &author, Content::text("hello"));

    let first = Envelope::open(&envelope.seal(&secret, &registry).unwrap(), &registry).unwrap();
    let again = Envelope::open(&envelope.seal(&secret, &registry).unwrap(), &registry).unwrap();
    assert_eq!(first.id, again.id);

    let mut other = envelope;
    other.idem = Some(IdemKey([1; 16]));
    let other = Envelope::open(&other.seal(&secret, &registry).unwrap(), &registry).unwrap();
    assert_ne!(first.id, other.id);
}

#[test]
fn tampering_is_rejected() {
    let registry = registry();
    let (secret, author) = key(Classic::ID, "alice");
    let channel = group(&author);
    let signed = chat(&channel, &author, Content::text("hello"))
        .seal(&secret, &registry)
        .unwrap();

    let mut payload = signed.payload().to_vec();
    let last = payload.len() - 1;
    payload[last] ^= 1;
    let forged = Signed::<Envelope>::from_parts(payload, signed.signature().clone());
    assert!(Envelope::open(&forged, &registry).is_err());

    let mut signature = signed.signature().clone();
    signature.bytes[0] ^= 1;
    let forged = Signed::<Envelope>::from_parts(signed.payload().to_vec(), signature);
    assert_eq!(
        Envelope::open(&forged, &registry).err(),
        Some(Error::Crypto(airc_crypto::Error::InvalidSignature))
    );
}

#[test]
fn signature_does_not_transfer_between_domains() {
    let registry = registry();
    let (secret, identity) = key(Classic::ID, "alice");
    let binding = TransportBinding {
        identity,
        transport: TransportKind::Iroh,
        node_id: vec![9; 32],
        not_after_ms: 10,
    };
    let signed = Signed::seal(&binding, &secret, &registry).unwrap();
    assert_eq!(signed.open(&registry).unwrap().value, binding);

    let suite = registry.get(Classic::ID).unwrap();
    let wrong_domain = suite
        .sign(&secret, &signing_input(Envelope::DOMAIN, signed.payload()))
        .unwrap();
    let forged = Signed::<TransportBinding>::from_parts(signed.payload().to_vec(), wrong_domain);
    assert_eq!(
        forged.open(&registry).err(),
        Some(Error::Crypto(airc_crypto::Error::InvalidSignature))
    );
}

#[test]
fn non_canonical_payload_is_rejected_even_when_signed() {
    let registry = registry();
    let (secret, author) = key(Classic::ID, "alice");
    let channel = group(&author);
    let mut payload = encode(&chat(&channel, &author, Content::text("hello"))).unwrap();
    payload.push(0);
    let signature: Signature = registry
        .get(Classic::ID)
        .unwrap()
        .sign(&secret, &signing_input(Envelope::DOMAIN, &payload))
        .unwrap();
    let signed = Signed::<Envelope>::from_parts(payload, signature);
    assert_eq!(
        Envelope::open(&signed, &registry).err(),
        Some(Error::NonCanonical)
    );
}

#[test]
fn a_locally_sealed_envelope_is_what_opening_it_gives() {
    let registry = registry();
    for suite in [Classic::ID, Insecure::ID] {
        let (secret, author) = key(suite, "alice");
        let channel = group(&author);
        let envelope = chat(&channel, &author, Content::text("hello"));
        let (signed, verified) = envelope.clone().seal_verified(&secret, &registry).unwrap();
        assert_eq!(signed, envelope.seal(&secret, &registry).unwrap());
        let opened = Envelope::open(&signed, &registry).unwrap();
        assert_eq!(
            (&verified.id, &verified.envelope),
            (&opened.id, &opened.envelope)
        );
        let peeked = signed.peek(&registry).unwrap();
        assert_eq!(
            (MsgId(peeked.id().clone()), peeked.value()),
            (opened.id.clone(), &opened.envelope)
        );
        let reopened = peeked.open(&registry).unwrap();
        assert_eq!(
            (MsgId(reopened.id), reopened.value),
            (opened.id, opened.envelope)
        );
    }
    let (mallory, _) = key(Classic::ID, "mallory");
    let (_, author) = key(Classic::ID, "alice");
    let envelope = chat(&group(&author), &author, Content::text("hello"));
    assert_eq!(
        envelope.seal_verified(&mallory, &registry).err(),
        Some(Error::SignerMismatch)
    );
}

#[test]
fn seal_requires_the_authors_key() {
    let registry = registry();
    let (_, author) = key(Classic::ID, "alice");
    let (mallory, _) = key(Classic::ID, "mallory");
    let channel = group(&author);
    let envelope = chat(&channel, &author, Content::text("hello"));
    assert_eq!(
        envelope.seal(&mallory, &registry).err(),
        Some(Error::SignerMismatch)
    );
}

#[test]
fn unknown_suite_is_rejected() {
    let (secret, author) = key(Insecure::ID, "alice");
    let channel = group(&author);
    let signed = chat(&channel, &author, Content::text("hello"))
        .seal(&secret, &registry())
        .unwrap();
    assert_eq!(
        Envelope::open(&signed, &Registry::default()).err(),
        Some(Error::Crypto(airc_crypto::Error::UnknownSuite(
            Insecure::ID
        )))
    );
}

#[test]
fn author_must_use_the_channel_suite() {
    let registry = registry();
    let (_, creator) = key(Classic::ID, "alice");
    let (secret, outsider) = key(Insecure::ID, "bob");
    let envelope = chat(&group(&creator), &outsider, Content::text("hello"));
    assert_eq!(
        invalid(envelope.seal(&secret, &registry)),
        "author key is not of the channel suite"
    );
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
fn mentions_address_by_signed_target_not_by_text() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bot) = key(Classic::ID, "bot");
    let (_, bot_owner) = key(Classic::ID, "bob");
    let (_, sibling) = key(Classic::ID, "sibling");
    let (_, stranger) = key(Classic::ID, "carol");
    let channel = group(&alice);

    let plain = chat(&channel, &alice, Content::text("@bot do the thing"));
    assert!(!plain.addresses(&opened(&plain), &bot, &bot_owner));

    let mention = |target, span| Mention { target, span };
    let direct = chat(
        &channel,
        &alice,
        Content {
            text: "@bot do the thing".into(),
            mentions: vec![mention(
                MentionTarget::Identity(bot.clone()),
                Some(Span { start: 0, end: 4 }),
            )],
            attachments: Vec::new(),
        },
    );
    direct.seal(&secret, &registry).unwrap();
    assert!(direct.addresses(&opened(&direct), &bot, &bot_owner));
    assert!(!direct.addresses(&opened(&direct), &sibling, &bot_owner));
    assert!(!direct.addresses(&opened(&direct), &alice, &alice));

    let by_owner = chat(
        &channel,
        &alice,
        Content {
            text: "any of bob's agents".into(),
            mentions: vec![mention(MentionTarget::Owner(bot_owner.clone()), None)],
            attachments: Vec::new(),
        },
    );
    assert!(by_owner.addresses(&opened(&by_owner), &bot, &bot_owner));
    assert!(by_owner.addresses(&opened(&by_owner), &sibling, &bot_owner));
    assert!(!by_owner.addresses(&opened(&by_owner), &stranger, &stranger));

    let everyone = chat(
        &channel,
        &alice,
        Content {
            text: "all".into(),
            mentions: vec![mention(MentionTarget::Everyone, None)],
            attachments: Vec::new(),
        },
    );
    assert!(everyone.addresses(&opened(&everyone), &stranger, &stranger));
}

#[test]
fn mention_spans_are_validated() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bot) = key(Classic::ID, "bot");
    let channel = group(&alice);
    let with_spans = |text: &str, spans: &[(u32, u32)]| {
        try_chat(
            &channel,
            &alice,
            Content {
                text: text.into(),
                mentions: spans
                    .iter()
                    .map(|&(start, end)| Mention {
                        target: MentionTarget::Identity(bot.clone()),
                        span: Some(Span { start, end }),
                    })
                    .collect(),
                attachments: Vec::new(),
            },
        )
        .and_then(|e| e.seal(&secret, &registry))
    };

    with_spans("@a @b", &[(0, 2), (3, 5)]).unwrap();
    assert_eq!(
        invalid(with_spans("@a", &[(0, 3)])),
        "mention span out of range"
    );
    assert_eq!(
        invalid(with_spans("@a", &[(1, 1)])),
        "mention span out of range"
    );
    assert_eq!(
        invalid(with_spans("é", &[(0, 1)])),
        "mention span splits a character"
    );
    assert_eq!(
        invalid(with_spans("@a @b", &[(3, 5), (0, 2)])),
        "mention spans overlap or are unordered"
    );
}

#[test]
fn oversized_text_is_rejected() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let text = "x".repeat(airc_proto::limits::MAX_TEXT_BYTES + 1);
    assert!(matches!(
        try_chat(&channel, &alice, Content::text(text)).and_then(|e| e.seal(&secret, &registry)),
        Err(Error::TooLarge { what: "text", .. })
    ));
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
fn delegation_chain_rules() {
    let registry = registry();
    let (owner_secret, owner) = key(Classic::ID, "owner");
    let (agent_secret, agent) = key(Classic::ID, "agent");
    let (_, sub) = key(Classic::ID, "sub");
    let (_, stranger) = key(Classic::ID, "stranger");
    let channel = group(&owner);
    let elsewhere = genesis(&owner, 7).channel_id(&registry).unwrap();
    let seal = |d: &Delegation, secret: &SecretKey| Signed::seal(d, secret, &registry).unwrap();

    let root = verify_chain(&[], &owner, None, 0, &registry).unwrap();
    assert_eq!((root.owner, root.kind), (owner.clone(), None));

    let leaf = seal(&delegation(&owner, &agent), &owner_secret);
    let one = [leaf.clone()];
    verify_chain(&one, &agent, None, 1_000, &registry).unwrap();
    assert_eq!(
        chain_error(verify_chain(&one, &agent, None, 999, &registry)),
        "link not yet valid"
    );
    assert_eq!(
        chain_error(verify_chain(&one, &agent, None, 2_000, &registry)),
        "link expired"
    );
    assert_eq!(
        chain_error(verify_chain(&one, &stranger, None, 1_500, &registry)),
        "chain does not end at the subject"
    );

    let onward = seal(&delegation(&agent, &sub), &agent_secret);
    assert_eq!(
        chain_error(verify_chain(
            &[leaf, onward.clone()],
            &sub,
            None,
            1_500,
            &registry
        )),
        "issuer may not delegate"
    );

    let mut delegable = delegation(&owner, &agent);
    delegable.may_delegate = true;
    delegable.channels = ChannelScope::Only(vec![channel.clone()]);
    let delegable = seal(&delegable, &owner_secret);
    let two = [delegable.clone(), onward.clone()];
    let principal = verify_chain(&two, &sub, Some(&channel), 1_500, &registry).unwrap();
    assert_eq!(principal.owner, owner);
    assert_eq!(
        chain_error(verify_chain(&two, &sub, Some(&elsewhere), 1_500, &registry)),
        "channel outside delegation scope"
    );

    let unrelated = seal(&delegation(&owner, &sub), &owner_secret);
    assert_eq!(
        chain_error(verify_chain(
            &[delegable, unrelated],
            &sub,
            None,
            1_500,
            &registry
        )),
        "link issuer is not the previous subject"
    );

    let forged = Signed::<Delegation>::from_parts(
        encode(&delegation(&owner, &stranger)).unwrap(),
        onward.signature().clone(),
    );
    assert_eq!(
        verify_chain(&[forged], &stranger, None, 1_500, &registry).err(),
        Some(Error::Crypto(airc_crypto::Error::InvalidSignature))
    );
}

#[test]
fn malformed_delegations_are_rejected() {
    let registry = registry();
    let (secret, owner) = key(Classic::ID, "owner");
    let (_, agent) = key(Classic::ID, "agent");
    let (_, foreign) = key(Insecure::ID, "agent");
    let seal = |d: &Delegation| Signed::seal(d, &secret, &registry);

    assert_eq!(
        invalid(seal(&delegation(&owner, &owner))),
        "delegation to self"
    );
    assert_eq!(
        invalid(seal(&delegation(&owner, &foreign))),
        "delegation crosses suites"
    );
    let mut empty_window = delegation(&owner, &agent);
    empty_window.not_after_ms = Some(empty_window.not_before_ms);
    assert_eq!(
        invalid(seal(&empty_window)),
        "delegation validity window is empty"
    );
    let mut empty_scope = delegation(&owner, &agent);
    empty_scope.channels = ChannelScope::Only(Vec::new());
    assert_eq!(
        invalid(seal(&empty_scope)),
        "delegation scope lists no channels"
    );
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
        assert_eq!(Wire::from_bytes(&bytes).unwrap(), wire);

        // Sync 9 is the same message without the summaries' bare positions.
        let old = wire.to_bytes_as(MIN_WIRE_VERSION).unwrap();
        assert_eq!(old[0], MIN_WIRE_VERSION);
        let mut expected = wire.clone();
        if let Wire::Sync { summaries, .. } = &mut expected {
            summaries
                .iter_mut()
                .for_each(|summary| summary.bare.clear());
        } else {
            assert_eq!(old[1..], bytes[1..]);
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
fn sealed_body_opens_only_with_its_key_at_its_position() {
    let registry = registry();
    let (_, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let channel = group(&alice);
    let epoch = MsgId(channel.digest().clone());
    let mut entropy = SeededEntropy::new(b"epoch");
    let keys = EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap();
    let other = EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap();
    let body = Body::Chat {
        content: Content::text("the plan"),
        reply_to: None,
    };
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: 4,
    };
    let sealed = Sealed::seal(slot, Chain::Content, &epoch, &keys, &body, &registry).unwrap();
    assert!(!sealed.ciphertext.windows(8).any(|w| w == b"the plan"));
    assert_eq!(sealed.open(slot, &keys, &registry).unwrap(), body);
    let longer = Body::Chat {
        content: Content::text("a longer plan with another sentence"),
        reply_to: None,
    };
    let later = Slot { seq: 5, ..slot };
    let comparable =
        Sealed::seal(later, Chain::Content, &epoch, &keys, &longer, &registry).unwrap();
    assert_eq!(sealed.ciphertext.len(), comparable.ciphertext.len());
    assert_eq!(comparable.open(later, &keys, &registry).unwrap(), longer);

    // Wrong key, a holder of the control key only, another position, another author.
    assert!(sealed.open(slot, &other, &registry).is_err());
    assert_eq!(
        invalid(sealed.open(slot, &keys.control_only(), &registry)),
        "no key for the chain"
    );
    assert!(
        sealed
            .open(Slot { seq: 5, ..slot }, &keys, &registry)
            .is_err()
    );
    assert!(
        sealed
            .open(
                Slot {
                    author: &bob,
                    ..slot
                },
                &keys,
                &registry
            )
            .is_err()
    );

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
    assert!(
        Body::Sealed(Sealed {
            chain: Chain::Control,
            ..sealed.clone()
        })
        .is_control()
    );
    assert!(!Body::Sealed(sealed).is_control());
}

#[test]
fn a_wrap_opens_only_for_its_recipient_at_its_position() {
    let registry = registry();
    let (_, alice) = key(Classic::ID, "alice");
    let (_, bob) = key(Classic::ID, "bob");
    let (bob_secret, bob_kem) = kem("bob");
    let (eve_secret, _) = kem("eve");
    let channel = group(&alice);
    let mut entropy = SeededEntropy::new(b"wrap");
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: 1,
    };
    let wrap = Wrap::seal(slot, &bob, &bob_kem, &bundle, &registry, &mut entropy).unwrap();
    assert_eq!(wrap.open(slot, &bob_secret, &registry).unwrap(), bundle);
    assert!(wrap.open(slot, &eve_secret, &registry).is_err());
    assert!(
        wrap.open(Slot { seq: 2, ..slot }, &bob_secret, &registry)
            .is_err()
    );
    let readdressed = Wrap {
        recipient: alice.clone(),
        ..wrap
    };
    assert!(readdressed.open(slot, &bob_secret, &registry).is_err());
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
fn card_avatars_and_statuses_are_bounded_and_typed() {
    use airc_proto::limits::{MAX_AVATAR_BYTES, MAX_STATUS_BYTES};
    let registry = registry();
    let (_, alice) = key(Classic::ID, "alice");
    let channel = group(&alice);
    let epoch = MsgId(channel.digest().clone());
    let mut entropy = SeededEntropy::new(b"epoch");
    let keys = EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap();
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: 1,
    };
    let png = |len: usize| {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(len, 0);
        bytes
    };
    let card = |format, bytes| {
        Body::Card(airc_proto::Card {
            display_name: "alice".into(),
            kind: ParticipantKind::Human,
            chain: Vec::new(),
            model: None,
            skills: Vec::new(),
            about: String::new(),
            avatar: Some(airc_proto::Avatar { format, bytes }),
        })
    };
    let status = |emoji: Option<&str>, text: &str, until_ms| {
        Body::Status(airc_proto::Status {
            emoji: emoji.map(str::to_owned),
            text: text.to_owned(),
            until_ms,
        })
    };
    let round_trip = |body: &Body| {
        Sealed::seal(slot, Chain::Control, &epoch, &keys, body, &registry)
            .and_then(|sealed| sealed.open(slot, &keys, &registry))
    };

    for good in [
        card(AvatarFormat::Png, png(MAX_AVATAR_BYTES)),
        card(AvatarFormat::Jpeg, vec![0xff, 0xd8, 0xff, 0xe0]),
        card(AvatarFormat::Webp, b"RIFF\0\0\0\0WEBPVP8 ".to_vec()),
        status(Some("🌴"), "On holiday", Some(1_000)),
        status(Some("🎧"), "", None),
        status(None, &"x".repeat(MAX_STATUS_BYTES), None),
        status(None, "", None),
    ] {
        assert_eq!(round_trip(&good).unwrap(), good);
    }
    for (bad, reason) in [
        (
            card(AvatarFormat::Png, png(MAX_AVATAR_BYTES + 1)),
            "too large",
        ),
        (
            card(AvatarFormat::Jpeg, png(64)),
            "avatar bytes do not match its format",
        ),
        (
            status(Some("ok"), "busy", None),
            "status emoji must be one Unicode emoji",
        ),
        (
            status(None, &"x".repeat(MAX_STATUS_BYTES + 1), None),
            "too large",
        ),
        (status(None, "", Some(1)), "a cleared status has no expiry"),
    ] {
        let error = round_trip(&bad).unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
    }
    assert!(
        Sealed::seal(
            slot,
            Chain::Content,
            &epoch,
            &keys,
            &status(None, "away", None),
            &registry
        )
        .is_err()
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
