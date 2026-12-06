//! Stateless protocol rules, exercised on two suites with different key,
//! signature, and digest lengths.

use std::sync::Arc;

use airc_crypto::suites::Classic;
use airc_crypto::suites::insecure::Insecure;
use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy, Signature, SuiteId};
use airc_proto::{
    AclOp, AuthorLog, Body, ChannelId, ChannelScope, Content, Delegation, Envelope, Error, Genesis,
    Grant, HistoryAccess, IdemKey, Mention, MentionTarget, MsgId, ParticipantKind, Role, Signable,
    Signed, Span, Summary, TransportBinding, TransportKind, Wire, decode_strict, encode,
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
        nonce: [nonce; 16],
        observers: Vec::new(),
    }
}

fn group(creator: &PublicKey) -> ChannelId {
    genesis(creator, 0).channel_id(&registry()).unwrap()
}

fn chat(channel: &ChannelId, author: &PublicKey, content: Content) -> Envelope {
    entry(
        channel,
        author,
        Body::Chat {
            content,
            reply_to: None,
        },
    )
}

/// Entry 0 of `author`, citing a placeholder ACL reference where one is required.
fn entry(channel: &ChannelId, author: &PublicKey, body: Body) -> Envelope {
    let mut envelope = Envelope::new(channel.clone(), author.clone(), 0, None, body);
    if !channel.is_direct() && !matches!(envelope.body, Body::Acl(AclOp::Create(_))) {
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

    let mut other = envelope.clone();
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
        identity: identity.clone(),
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

    second.parents = vec![first.id.clone()];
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
            Body::Acl(AclOp::Create(genesis(&creator, nonce))),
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
    assert!(message.addresses(&bob, &bob));
    assert!(!message.addresses(&alice, &alice));

    let grant = Envelope::new(
        channel,
        alice.clone(),
        0,
        None,
        Body::Acl(AclOp::Grant(Grant {
            subject: carol,
            chain: Vec::new(),
            role: Role::Writer,
            history: HistoryAccess::Full,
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
    assert!(!plain.addresses(&bot, &bot_owner));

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
    assert!(direct.addresses(&bot, &bot_owner));
    assert!(!direct.addresses(&sibling, &bot_owner));
    assert!(!direct.addresses(&alice, &alice));

    let by_owner = chat(
        &channel,
        &alice,
        Content {
            text: "any of bob's agents".into(),
            mentions: vec![mention(MentionTarget::Owner(bot_owner.clone()), None)],
            attachments: Vec::new(),
        },
    );
    assert!(by_owner.addresses(&bot, &bot_owner));
    assert!(by_owner.addresses(&sibling, &bot_owner));
    assert!(!by_owner.addresses(&stranger, &stranger));

    let everyone = chat(
        &channel,
        &alice,
        Content {
            text: "all".into(),
            mentions: vec![mention(MentionTarget::Everyone, None)],
            attachments: Vec::new(),
        },
    );
    assert!(everyone.addresses(&stranger, &stranger));
}

#[test]
fn mention_spans_are_validated() {
    let registry = registry();
    let (secret, alice) = key(Classic::ID, "alice");
    let (_, bot) = key(Classic::ID, "bot");
    let channel = group(&alice);
    let with_spans = |text: &str, spans: &[(u32, u32)]| {
        chat(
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
        .seal(&secret, &registry)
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
        chat(&channel, &alice, Content::text(text)).seal(&secret, &registry),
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

    let mut create = entry(&group, &alice, Body::Acl(AclOp::Create(genesis(&alice, 0))));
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
            }],
            reply: true,
        },
    ] {
        let bytes = encode(&wire).unwrap();
        assert_eq!(decode_strict::<Wire>(&bytes).unwrap(), wire);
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
        kem_key: None,
        model: None,
        skills: Vec::new(),
        about: String::new(),
    });
    assert!(Body::Acl(AclOp::Leave).is_control());
    assert!(Body::Acl(AclOp::Create(genesis(&alice, 0))).is_control());
    assert!(card.is_control());
    assert!(!chat.is_control());
}
