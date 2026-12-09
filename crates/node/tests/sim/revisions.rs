use super::*;
use airc_node::{
    EditMessage, MemberRoleChange, MemberRoleUpdate, Policy, RetractMessage, RetractionKind,
};
use airc_proto::{Reason, ReasonCode, Visibility};

fn mention(target: &PublicKey) -> Mention {
    Mention {
        target: MentionTarget::Identity(target.clone()),
        span: None,
    }
}

pub(super) fn edit(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    target: &MsgId,
    text: &str,
    mentions: Vec<Mention>,
) -> Result<MsgId, Error> {
    let key = world.fresh();
    world.node(peer).edit(
        me,
        channel,
        EditMessage {
            target: target.clone(),
            text: text.into(),
            mentions,
        },
        key,
        NOW,
    )
}

fn retract(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    target: &MsgId,
    visibility: Visibility,
) -> Result<airc_node::Retracted, Error> {
    let key = world.fresh();
    world.node(peer).retract(
        me,
        channel,
        RetractMessage {
            target: target.clone(),
            visibility,
            reason: Some(Reason {
                code: ReasonCode::Spam,
                text: Some("advertising".into()),
            }),
            public: true,
        },
        key,
        NOW,
    )
}

fn set_policy(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    policy: Policy,
) -> Result<MsgId, Error> {
    let key = world.fresh();
    world
        .node(peer)
        .set_channel_policy(me, channel, policy, key, NOW)
}

/// The read item of `id` for `me`, if a read returns it.
fn item(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    id: &MsgId,
) -> Option<airc_node::Item> {
    world
        .node(peer)
        .read(me, channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|item| item.id == *id)
}

/// Whether `peer` holds the body of `id`.
fn holds_body(world: &mut World, peer: &PeerId, channel: &ChannelId, id: &MsgId) -> bool {
    let signed = world.node(peer).export(channel, id);
    signed.is_some_and(|signed| {
        Envelope::open(&signed, &world.registry)
            .unwrap()
            .envelope
            .has_body()
    })
}

#[test]
fn the_edit_with_the_highest_log_position_is_the_effective_revision() {
    let mut world = World::new(3501);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, alice), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let content = Content {
        text: "helo bob".into(),
        mentions: vec![mention(bob)],
        attachments: Vec::new(),
    };
    let key = world.fresh();
    let message = world
        .node(a)
        .send(alice, &channel, content, None, key, NOW)
        .unwrap();
    world.settle();
    assert!(
        item(&mut world, b, bob, &channel, &message)
            .unwrap()
            .addressed
    );

    let first = edit(
        &mut world,
        a,
        alice,
        &channel,
        &message,
        "hello bob",
        vec![mention(bob)],
    )
    .unwrap();
    let second = edit(
        &mut world,
        a,
        alice,
        &channel,
        &message,
        "hello carol",
        vec![mention(carol)],
    )
    .unwrap();
    world.settle();
    for (peer, reader) in [(a, alice), (b, bob), (c, carol)] {
        let read = item(&mut world, peer, reader, &channel, &message).unwrap();
        let Body::Chat { content, .. } = &read.body else {
            panic!("an edited message reads as a chat message");
        };
        assert_eq!(content.text, "hello carol");
        let edited = read.revision.edited.unwrap();
        assert_eq!((edited.edit, edited.revisions), (second.clone(), 2));
        // Edits are not entries of the feed.
        assert!(
            world
                .node(peer)
                .read(reader, &channel, 0, usize::MAX)
                .unwrap()
                .iter()
                .all(|item| item.id != first && item.id != second)
        );
        let revisions = world
            .node(peer)
            .revisions(reader, &channel, &message)
            .unwrap()
            .unwrap();
        let texts: Vec<_> = revisions.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["helo bob", "hello bob", "hello carol"]);
    }
    // Addressing follows the effective revision.
    assert!(
        !item(&mut world, b, bob, &channel, &message)
            .unwrap()
            .addressed
    );
    assert!(
        item(&mut world, c, carol, &channel, &message)
            .unwrap()
            .addressed
    );

    // A restart rebuilds the effective revision from the journal.
    let mut restored = world.node(c).checkpoint().unwrap();
    restored.removed.clear();
    let mut node = Node::new(
        world.registry.clone(),
        PeerId(b"carol again".to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"carol again")),
    );
    node.add_identity(super::key("carol").0, kem("carol").0, &[], NOW)
        .unwrap();
    node.restore_checkpoint(&restored).unwrap();
    let read = node
        .read(carol, &channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|item| item.id == message)
        .unwrap();
    assert!(matches!(&read.body, Body::Chat { content, .. } if content.text == "hello carol"));
}

#[test]
fn edits_are_refused_outside_their_rules() {
    let mut world = World::new(3502);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(a, alice, &channel, "mine");
    world.settle();
    assert_eq!(
        edit(&mut world, b, bob, &channel, &message, "theirs", Vec::new()),
        Err(Error::NotEditable("only the author can edit a message"))
    );
    let key = world.fresh();
    let late = world.node(a).edit(
        alice,
        &channel,
        EditMessage {
            target: message.clone(),
            text: "late".into(),
            mentions: Vec::new(),
        },
        key,
        NOW + airc_proto::limits::EDIT_WINDOW_MS + 1,
    );
    assert_eq!(late, Err(Error::NotEditable("the edit window has passed")));

    // A reaction is no chat message.
    let key = world.fresh();
    let reaction = world
        .node(b)
        .react(
            bob,
            &channel,
            ReactionUpdate {
                target: message.clone(),
                emoji: "👍".into(),
                active: true,
            },
            key,
            NOW,
        )
        .unwrap();
    assert_eq!(
        edit(&mut world, b, bob, &channel, &reaction, "x", Vec::new()),
        Err(Error::NotEditable("only a chat message can be edited"))
    );

    // Bob cannot set the policy; Alice disables edits.
    assert!(
        set_policy(
            &mut world,
            b,
            bob,
            &channel,
            Policy {
                edits: false,
                operator_retraction: false
            }
        )
        .is_err()
    );
    set_policy(
        &mut world,
        a,
        alice,
        &channel,
        Policy {
            edits: false,
            operator_retraction: false,
        },
    )
    .unwrap();
    world.settle();
    assert_eq!(
        world.node(b).channel_policy(&channel).unwrap(),
        Some(Policy {
            edits: false,
            operator_retraction: false
        })
    );
    assert_eq!(
        edit(
            &mut world,
            a,
            alice,
            &channel,
            &message,
            "again",
            Vec::new()
        ),
        Err(Error::NotEditable(
            "the channel policy does not allow edits"
        ))
    );
}

#[test]
fn a_policy_concurrent_with_an_edit_resolves_alike_on_every_peer() {
    let mut world = World::new(3503);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, alice), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "draft");
    world.settle();
    // Written concurrently: the edit cites the membership before the policy.
    edit(&mut world, b, bob, &channel, &message, "final", Vec::new()).unwrap();
    set_policy(
        &mut world,
        a,
        alice,
        &channel,
        Policy {
            edits: false,
            operator_retraction: false,
        },
    )
    .unwrap();
    world.settle();
    let texts: Vec<String> = [(a, alice), (b, bob), (c, carol)]
        .into_iter()
        .map(|(peer, reader)| {
            match item(&mut world, peer, reader, &channel, &message)
                .unwrap()
                .body
            {
                Body::Chat { content, .. } => content.text,
                _ => panic!("chat expected"),
            }
        })
        .collect();
    // The edit is judged under the policy its cited membership holds.
    assert_eq!(texts, ["final", "final", "final"]);
}

#[test]
fn a_concurrent_edit_and_retraction_converge_to_the_retraction() {
    let mut world = World::new(3504);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "carol"]);
    let [(a, admin), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "secret: hunter2");
    world.settle();
    let edited = edit(
        &mut world,
        b,
        bob,
        &channel,
        &message,
        "secret: ***",
        Vec::new(),
    )
    .unwrap();
    let retracted = retract(&mut world, a, admin, &channel, &message, Visibility::Shown).unwrap();
    assert_eq!(retracted.kind, RetractionKind::Moderation);
    world.settle();
    for (peer, reader) in [(a, admin), (b, bob), (c, carol)] {
        let read = item(&mut world, peer, reader, &channel, &message).unwrap();
        assert!(read.body.content().is_none());
        let retraction = read.revision.retraction.unwrap();
        assert_eq!(
            (&retraction.by, retraction.kind, retraction.visibility),
            (admin, RetractionKind::Moderation, Visibility::Shown)
        );
        assert_eq!(retraction.reason.unwrap().code, ReasonCode::Spam);
        assert!(read.revision.edited.is_none());
        assert_eq!(
            world
                .node(peer)
                .revisions(reader, &channel, &message)
                .unwrap(),
            None
        );
        assert!(!holds_body(&mut world, peer, &channel, &message));
        assert!(!holds_body(&mut world, peer, &channel, &edited));
        // The header still verifies and keeps the position.
        assert!(world.node(peer).export(&channel, &message).is_some());
    }
    // The author learns of it in the direct channel, with the reason.
    let notice = retracted.notice.unwrap();
    assert_eq!(&notice.0, bob);
    let direct = ChannelId::direct(admin, bob, &world.registry).unwrap();
    let read = world.node(b).read(bob, &direct, 0, usize::MAX).unwrap();
    assert!(read.iter().any(|item| matches!(
        &item.body,
        Body::ModerationNotice { target, reason, .. }
            if *target == message && reason.code == ReasonCode::Spam
    )));
}

#[test]
fn a_retraction_held_before_its_target_keeps_the_target_from_surfacing() {
    let mut world = World::new(3505);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(a, alice, &channel, "oops");
    let full = world.node(a).export(&channel, &message).unwrap();
    let retraction = retract(&mut world, a, alice, &channel, &message, Visibility::Hidden).unwrap();
    assert_eq!(retraction.kind, RetractionKind::SelfRetraction);
    assert!(retraction.notice.is_none());
    // The retraction arrives first, then the target with its body.
    let retract_signed = world.node(a).export(&channel, &retraction.id).unwrap();
    world.inject(a, b, &Wire::Envelopes(vec![retract_signed]));
    // Alice holds only the header now; a peer that kept the body sends it.
    assert!(!holds_body(&mut world, a, &channel, &message));
    world.inject(a, b, &Wire::Envelopes(vec![full.clone()]));
    assert!(world.node(b).export(&channel, &message).is_some());
    assert!(!holds_body(&mut world, b, &channel, &message));
    world.settle();
    world.inject(a, b, &Wire::Envelopes(vec![full]));
    assert!(!holds_body(&mut world, b, &channel, &message));
    // A self retraction is always shown as a placeholder.
    let read = item(&mut world, b, bob, &channel, &message).unwrap();
    assert!(read.body.content().is_none());
    assert_eq!(
        read.revision.retraction.unwrap().kind,
        RetractionKind::SelfRetraction
    );
    assert!(
        world
            .chats(b, bob, &channel)
            .iter()
            .all(|text| text != "oops")
    );
}

#[test]
fn a_hidden_retraction_shows_a_placeholder_only_for_a_thread_head() {
    let mut world = World::new(3506);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let lone = world.say(b, bob, &channel, "lone");
    let head = world.say(b, bob, &channel, "head");
    let key = world.fresh();
    world
        .node(a)
        .send(
            admin,
            &channel,
            Content::text("reply"),
            Some(head.clone()),
            key,
            NOW,
        )
        .unwrap();
    world.settle();
    retract(&mut world, a, admin, &channel, &lone, Visibility::Hidden).unwrap();
    retract(&mut world, a, admin, &channel, &head, Visibility::Hidden).unwrap();
    world.settle();
    assert!(item(&mut world, b, bob, &channel, &lone).is_none());
    let placeholder = item(&mut world, b, bob, &channel, &head).unwrap();
    assert!(placeholder.body.content().is_none());
    // The thread keeps its head.
    let thread = world
        .node(b)
        .thread(bob, &channel, &head, None, None, 10)
        .unwrap()
        .unwrap();
    assert_eq!(thread.root.id, head);
    assert_eq!(thread.replies.len(), 1);
}

#[test]
fn retraction_authority_follows_the_table() {
    let mut world = World::new(3507);
    let (a, admin) = world.add("admin");
    let (b, owner) = world.add("owner");
    let (c, operator) = world.add("operator");
    let (d, other_admin) = world.add("other admin");
    let (e, agent) = world.add("agent");
    let (f, former) = world.add("former");
    let (g, successor) = world.add("successor");
    let channel = world
        .node(&a)
        .create_channel(&admin, "moderated", &[], idem(1), NOW)
        .unwrap();
    for (peer, identity, role) in [
        (&b, &owner, Role::Writer),
        (&c, &operator, Role::Operator),
        (&d, &other_admin, Role::Admin),
        (&f, &former, Role::Writer),
    ] {
        world.grant(&a, &admin, &channel, identity, role, HistoryAccess::Full);
        world.node(peer).join(&channel);
    }
    // The owner's delegated agent.
    let chain = [Signed::seal(
        &Delegation {
            issuer: owner.clone(),
            subject: agent.clone(),
            kind: ParticipantKind::Agent,
            may_delegate: false,
            channels: ChannelScope::Any,
            not_before_ms: NOW,
            not_after_ms: None,
            sub: false,
        },
        &key("owner").0,
        &Registry::default(),
    )
    .unwrap()];
    let agent_kem = world.kems[&agent].clone();
    world
        .node(&a)
        .grant(
            &admin,
            &channel,
            MemberAdmission {
                subject: &agent,
                kem_key: &agent_kem,
                chain: &chain,
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.node(&e).set_delegation(&agent, &chain, NOW).unwrap();
    world.node(&e).join(&channel);
    world.node(&g).join(&channel);
    world.settle();

    let by_agent = world.say(&e, &agent, &channel, "agent");
    let by_owner = world.say(&b, &owner, &channel, "owner");
    let by_other_admin = world.say(&d, &other_admin, &channel, "admin");
    let by_operator = world.say(&c, &operator, &channel, "operator");
    let by_former = world.say(&f, &former, &channel, "before rotation");
    world.settle();

    // The former identity rotates its seat to the successor.
    let proof = world
        .node(&g)
        .rotation_proof(&successor, &channel, &former, NOW)
        .unwrap();
    world
        .node(&f)
        .rotate_identity(&former, &channel, proof, idem(3), NOW)
        .unwrap();
    world.settle();

    let refused = || {
        Err(Error::NotRetractable(
            "this identity has no authority to retract the message",
        ))
    };
    // An issuer of the delegation retracts its delegate's entries.
    assert_eq!(
        retract(
            &mut world,
            &b,
            &owner,
            &channel,
            &by_agent,
            Visibility::Shown
        )
        .unwrap()
        .kind,
        RetractionKind::SelfRetraction
    );
    // The successor of a seat retracts the former identity's entries.
    assert_eq!(
        retract(
            &mut world,
            &g,
            &successor,
            &channel,
            &by_former,
            Visibility::Shown
        )
        .unwrap()
        .kind,
        RetractionKind::SelfRetraction
    );
    // Admins never retract admins.
    assert_eq!(
        retract(
            &mut world,
            &a,
            &admin,
            &channel,
            &by_other_admin,
            Visibility::Shown
        )
        .map(|r| r.kind),
        refused()
    );
    // An operator retracts nothing until the policy permits it, and then
    // only the entries of readers, writers, and their helpers.
    assert_eq!(
        retract(
            &mut world,
            &c,
            &operator,
            &channel,
            &by_owner,
            Visibility::Shown
        )
        .map(|r| r.kind),
        refused()
    );
    set_policy(
        &mut world,
        &a,
        &admin,
        &channel,
        Policy {
            edits: true,
            operator_retraction: true,
        },
    )
    .unwrap();
    world.settle();
    assert_eq!(
        retract(
            &mut world,
            &c,
            &operator,
            &channel,
            &by_other_admin,
            Visibility::Shown
        )
        .map(|r| r.kind),
        refused()
    );
    assert_eq!(
        retract(
            &mut world,
            &c,
            &operator,
            &channel,
            &by_owner,
            Visibility::Shown
        )
        .unwrap()
        .kind,
        RetractionKind::Moderation
    );
    // An admin retracts an operator's entry.
    assert_eq!(
        retract(
            &mut world,
            &a,
            &admin,
            &channel,
            &by_operator,
            Visibility::Hidden
        )
        .unwrap()
        .kind,
        RetractionKind::Moderation
    );
    world.settle();
    for id in [&by_agent, &by_former, &by_owner, &by_operator] {
        assert!(!holds_body(&mut world, &a, &channel, id));
        assert!(!holds_body(&mut world, &d, &channel, id));
    }
    assert!(holds_body(&mut world, &a, &channel, &by_other_admin));
}

#[test]
fn a_helpers_issuer_retracts_its_entries_and_is_told_of_moderation() {
    let mut world = World::new(3508);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let (kem_secret, kem_public) = kem("helper");
    let key = world.fresh();
    let helper = world
        .node(b)
        .admit_sub(
            bob,
            &channel,
            SubIdentityAdmission {
                secret: super::key("helper").0,
                kem_secret,
                kind: ParticipantKind::Agent,
                role: Role::Writer,
                lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
            },
            key,
            NOW,
        )
        .unwrap()
        .subject;
    world.kems.insert(helper.clone(), kem_public);
    world.settle();
    let first = world.say(b, &helper, &channel, "misbehaving");
    let second = world.say(b, &helper, &channel, "again");
    world.settle();
    assert_eq!(
        retract(&mut world, b, bob, &channel, &first, Visibility::Shown)
            .unwrap()
            .kind,
        RetractionKind::SelfRetraction
    );
    let moderation = retract(&mut world, a, admin, &channel, &second, Visibility::Shown).unwrap();
    assert_eq!(moderation.kind, RetractionKind::Moderation);
    // The notice goes to the helper's issuer.
    assert_eq!(moderation.notice.unwrap().0, *bob);
    world.settle();
    assert!(!holds_body(&mut world, a, &channel, &first));
    assert!(!holds_body(&mut world, a, &channel, &second));
}

#[test]
fn a_removed_member_cannot_retract_and_a_mailbox_discards_the_body() {
    let mut world = World::new(3509);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let m = PeerId(b"mailbox".to_vec());
    world.nodes.insert(
        m.clone(),
        Node::new_mailbox(
            world.registry.clone(),
            m.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"mailbox")),
        ),
    );
    world.node(&m).join(&channel);
    let key = world.fresh();
    world
        .node(a)
        .set_mailbox(admin, &channel, &m, true, key, NOW)
        .unwrap();
    let message = world.say(b, bob, &channel, "spam");
    world.settle();
    assert!(holds_body(&mut world, &m, &channel, &message));
    retract(&mut world, a, admin, &channel, &message, Visibility::Hidden).unwrap();
    world.settle();
    // The mailbox holds no key and checks the retractor's authority from
    // the membership alone.
    assert!(!holds_body(&mut world, &m, &channel, &message));
    assert!(world.node(&m).export(&channel, &message).is_some());

    let own = world.say(b, bob, &channel, "keep");
    world.settle();
    let key = world.fresh();
    world
        .node(a)
        .revoke(admin, &channel, bob, key, NOW)
        .unwrap();
    world.settle();
    assert!(retract(&mut world, b, bob, &channel, &own, Visibility::Shown).is_err());
    world.settle();
    assert!(holds_body(&mut world, a, &channel, &own));
}

#[test]
fn a_notice_waits_until_its_direct_channel_can_be_written() {
    let mut world = World::new(3510);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "first");
    world.settle();
    // Bob is removed: no shared channel confirms his KEM key any more.
    let key = world.fresh();
    world
        .node(a)
        .revoke(admin, &channel, bob, key, NOW)
        .unwrap();
    world.settle();
    let retracted = retract(&mut world, a, admin, &channel, &message, Visibility::Shown).unwrap();
    assert_eq!(retracted.notice, Some((bob.clone(), None)));
    assert_eq!(world.node(a).pending_notices().len(), 1);
    assert!(
        world
            .node(a)
            .take_stored()
            .iter()
            .any(|record| matches!(record, Stored::ModerationNotice(_)))
    );

    // The notice survives a checkpoint, and an earlier checkpoint version
    // reads as one without notices.
    let checkpoint = world.node(a).checkpoint().unwrap();
    let mut restored = Node::new(
        world.registry.clone(),
        PeerId(b"admin again".to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"admin again")),
    );
    restored
        .add_identity(super::key("admin").0, kem("admin").0, &[], NOW)
        .unwrap();
    restored.restore_checkpoint(&checkpoint).unwrap();
    assert_eq!(restored.pending_notices(), world.node(a).pending_notices());
    assert!(world.node(a).checkpoint_at_version(9).is_err());

    // Bob is admitted again and writes: the notice goes out on the next tick.
    world.grant(a, admin, &channel, bob, Role::Writer, HistoryAccess::Full);
    world.settle();
    world.say(b, bob, &channel, "back");
    world.settle();
    world.node(a).tick(NOW);
    world.settle();
    let direct = ChannelId::direct(admin, bob, &world.registry).unwrap();
    let read = world.node(b).read(bob, &direct, 0, usize::MAX).unwrap();
    assert!(read.iter().any(
        |item| matches!(&item.body, Body::ModerationNotice { target, .. } if *target == message)
    ));
    assert!(world.node(a).pending_notices().is_empty());
}

#[test]
fn a_fork_proof_between_two_headers_without_bodies_is_accepted() {
    let mut world = World::new(3511);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(_, _), (b, bob), (c, _)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "one");
    world.settle();
    let signed = world.node(b).export(&channel, &message).unwrap();
    let mut other = Envelope::open(&signed, &world.registry).unwrap().envelope;
    other.timestamp_ms += 1;
    let Body::Detachable(held) = &other.body else {
        panic!("version 21 seals detachable bodies")
    };
    other.body = Body::Detachable(held.header());
    let second = other.seal(&key("bob").0, &world.registry).unwrap();
    let first = Envelope::detach(&signed).unwrap();
    assert!(world.node(c).forked(&channel).is_empty());
    world.inject(b, c, &Wire::Fork { first, second });
    assert!(world.node(c).forked(&channel).contains(bob));
}

/// Two members hold different headers without bodies at one position,
/// each as a bare position, and the author is gone. Summaries alone must
/// bring the two headers together.
#[test]
fn a_fork_of_two_bare_headers_is_proven_through_summaries() {
    let mut world = World::new(3513);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, _), (b, bob), (c, _)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "one");
    world.settle();
    let signed = world.node(b).export(&channel, &message).unwrap();
    world.nodes.remove(b);
    let header = |offset: u64| {
        let mut next = Envelope::open(&signed, &world.registry).unwrap().envelope;
        next.seq += 1;
        next.prev = Some(message.clone());
        next.idem = None;
        next.timestamp_ms += offset;
        let Body::Detachable(held) = &next.body else {
            panic!("version 21 seals detachable bodies")
        };
        next.body = Body::Detachable(held.header());
        next.seal(&key("bob").0, &world.registry).unwrap()
    };
    let (x, y) = (header(1), header(2));
    world.inject(b, a, &Wire::Envelopes(vec![x]));
    world.inject(b, c, &Wire::Envelopes(vec![y]));
    // Neither forwards its header: only summaries can show the fork.
    for peer in [a, c] {
        world.node(peer).take_outbox();
    }
    world.settle();
    for peer in [a, c] {
        assert_eq!(
            world.node(peer).forked(&channel),
            BTreeSet::from([bob.clone()]),
            "{peer:?}"
        );
    }
}

/// Writes a retraction of `target` by `me` without the local checks of
/// [`Node::retract`]: what a modified node can send.
fn crafted_retraction(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    target: &MsgId,
) -> MsgId {
    let key = world.fresh();
    world
        .node(peer)
        .author(
            me,
            channel,
            Body::Retract {
                target: target.clone(),
                visibility: Visibility::Shown,
                reason: None,
            },
            Some(key),
            NOW,
        )
        .unwrap()
}

/// Adds a keyless mailbox to `world`, authorized for `channel` by `admin`.
fn add_mailbox(world: &mut World, a: &PeerId, admin: &PublicKey, channel: &ChannelId) -> PeerId {
    let m = PeerId(b"mailbox".to_vec());
    world.nodes.insert(
        m.clone(),
        Node::new_mailbox(
            world.registry.clone(),
            m.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"mailbox")),
        ),
    );
    world.node(&m).join(channel);
    let key = world.fresh();
    world
        .node(a)
        .set_mailbox(admin, channel, &m, true, key, NOW)
        .unwrap();
    m
}

#[test]
fn a_crafted_retraction_of_a_task_entry_or_a_reaction_leaves_it_with_members() {
    let mut world = World::new(3512);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "carol"]);
    let [(a, admin), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let m = add_mailbox(&mut world, a, admin, &channel);
    let key = world.fresh();
    let request = world
        .node(b)
        .author(
            bob,
            &channel,
            Body::Request {
                content: Content::text("build it"),
                deadline_ms: None,
            },
            Some(key),
            NOW,
        )
        .unwrap();
    let key = world.fresh();
    let result = world
        .node(b)
        .author(
            bob,
            &channel,
            Body::Result {
                task: request.clone(),
                outcome: airc_proto::Outcome::Success,
                content: Content::text("built"),
            },
            Some(key),
            NOW,
        )
        .unwrap();
    let message = world.say(a, admin, &channel, "topic");
    world.settle();
    let key = world.fresh();
    let reaction = world
        .node(c)
        .react(
            carol,
            &channel,
            ReactionUpdate {
                target: message.clone(),
                emoji: "👍".into(),
                active: true,
            },
            key,
            NOW,
        )
        .unwrap();
    world.settle();
    // Their authors' own retractions pass every header check.
    crafted_retraction(&mut world, b, bob, &channel, &request);
    crafted_retraction(&mut world, b, bob, &channel, &result);
    crafted_retraction(&mut world, c, carol, &channel, &reaction);
    world.settle();
    for (peer, reader) in [(a, admin), (b, bob), (c, carol)] {
        for id in [&request, &result, &reaction] {
            assert!(holds_body(&mut world, peer, &channel, id));
        }
        let read = world
            .node(peer)
            .read(reader, &channel, 0, usize::MAX)
            .unwrap();
        assert!(read.iter().any(|item| item.id == result
            && matches!(&item.body, Body::Result { task, .. } if *task == request)));
        assert!(read.iter().all(|item| item.revision.retraction.is_none()));
        let activity = world
            .node(peer)
            .activity(reader, &channel, None, std::slice::from_ref(&message))
            .unwrap();
        assert_eq!(activity[0].reactions.len(), 1);
    }
    // Envelope 17 task entries keep their bodies at the mailbox too. The
    // mailbox cannot tell a reaction from a chat message: it withholds the
    // body of a version 21 entry a retraction names, as documented.
    assert!(holds_body(&mut world, &m, &channel, &request));
    assert!(holds_body(&mut world, &m, &channel, &result));
    assert!(!holds_body(&mut world, &m, &channel, &reaction));
}

#[test]
fn crafted_retractions_without_authority_change_nothing_on_receipt() {
    let mut world = World::new(3513);
    let (a, admin) = world.add("admin");
    let (b, writer) = world.add("writer");
    let (c, operator) = world.add("operator");
    let (d, other_admin) = world.add("other admin");
    let (h, observer) = world.add("observer");
    let observer_kem = world.kems[&observer].clone();
    let channel = world
        .node(&a)
        .create_channel(
            &admin,
            "moderated",
            &[Observer {
                identity: observer.clone(),
                kem_key: observer_kem,
            }],
            idem(1),
            NOW,
        )
        .unwrap();
    for (peer, identity, role) in [
        (&b, &writer, Role::Writer),
        (&c, &operator, Role::Operator),
        (&d, &other_admin, Role::Admin),
        (&h, &observer, Role::Writer),
    ] {
        world.grant(&a, &admin, &channel, identity, role, HistoryAccess::Full);
        world.node(peer).join(&channel);
    }
    world.settle();
    let by_admin = world.say(&a, &admin, &channel, "admin");
    let by_writer = world.say(&b, &writer, &channel, "writer");
    let by_observer = world.say(&h, &observer, &channel, "observer");
    world.settle();
    // A writer over an admin, an operator without the policy, an admin
    // over an admin, and an admin over a permanent seat.
    crafted_retraction(&mut world, &b, &writer, &channel, &by_admin);
    crafted_retraction(&mut world, &c, &operator, &channel, &by_writer);
    crafted_retraction(&mut world, &d, &other_admin, &channel, &by_admin);
    crafted_retraction(&mut world, &d, &other_admin, &channel, &by_observer);
    world.settle();
    for peer in [&a, &b, &c, &d, &h] {
        for id in [&by_admin, &by_writer, &by_observer] {
            assert!(holds_body(&mut world, peer, &channel, id));
        }
    }
    assert_eq!(
        retract(
            &mut world,
            &d,
            &other_admin,
            &channel,
            &by_observer,
            Visibility::Shown
        )
        .map(|r| r.kind),
        Err(Error::NotRetractable(
            "this identity has no authority to retract the message"
        ))
    );
}

#[test]
fn successors_and_deeper_issuers_retract_and_an_admin_retraction_may_come_first() {
    let mut world = World::new(3514);
    let (a, admin) = world.add("admin");
    let (b, owner) = world.add("owner");
    let (c, first) = world.add("first agent");
    let (d, second) = world.add("second agent");
    let (e, former) = world.add("former");
    let (f, middle) = world.add("middle");
    let (g, last) = world.add("last");
    let (k, carol) = world.add("carol");
    let channel = world
        .node(&a)
        .create_channel(&admin, "deep", &[], idem(1), NOW)
        .unwrap();
    for (peer, identity) in [(&b, &owner), (&e, &former)] {
        world.grant(
            &a,
            &admin,
            &channel,
            identity,
            Role::Writer,
            HistoryAccess::Full,
        );
        world.node(peer).join(&channel);
    }
    // owner → first agent → second agent.
    let link = |issuer: &str, issuer_key: &PublicKey, subject: &PublicKey, further: bool| {
        Signed::seal(
            &Delegation {
                issuer: issuer_key.clone(),
                subject: subject.clone(),
                kind: ParticipantKind::Agent,
                may_delegate: further,
                channels: ChannelScope::Any,
                not_before_ms: NOW,
                not_after_ms: None,
                sub: false,
            },
            &key(issuer).0,
            &Registry::default(),
        )
        .unwrap()
    };
    let chain = [
        link("owner", &owner, &first, true),
        link("first agent", &first, &second, false),
    ];
    let second_kem = world.kems[&second].clone();
    world
        .node(&a)
        .grant(
            &admin,
            &channel,
            MemberAdmission {
                subject: &second,
                kem_key: &second_kem,
                chain: &chain,
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.node(&d).set_delegation(&second, &chain, NOW).unwrap();
    for peer in [&c, &d, &f, &g, &k] {
        world.node(peer).join(&channel);
    }
    world.grant(
        &a,
        &admin,
        &channel,
        &carol,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.settle();
    let by_second = world.say(&d, &second, &channel, "deep");
    let by_former = world.say(&e, &former, &channel, "before two rotations");
    world.settle();
    // former → middle → last.
    for (from_peer, from, to_peer, to, n) in
        [(&e, &former, &f, &middle, 3), (&f, &middle, &g, &last, 4)]
    {
        let proof = world
            .node(to_peer)
            .rotation_proof(to, &channel, from, NOW)
            .unwrap();
        world
            .node(from_peer)
            .rotate_identity(from, &channel, proof, idem(n), NOW)
            .unwrap();
        world.settle();
    }
    assert_eq!(
        retract(
            &mut world,
            &b,
            &owner,
            &channel,
            &by_second,
            Visibility::Shown
        )
        .unwrap()
        .kind,
        RetractionKind::SelfRetraction
    );
    assert_eq!(
        retract(
            &mut world,
            &g,
            &last,
            &channel,
            &by_former,
            Visibility::Shown
        )
        .unwrap()
        .kind,
        RetractionKind::SelfRetraction
    );
    world.settle();
    for peer in [&a, &k] {
        assert!(!holds_body(&mut world, peer, &channel, &by_second));
        assert!(!holds_body(&mut world, peer, &channel, &by_former));
    }

    // An admin's retraction that reaches a peer before its target.
    let (x, xavier) = world.add("xavier");
    world.grant(
        &a,
        &admin,
        &channel,
        &xavier,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&x).join(&channel);
    world.settle();
    let spam = world.say(&g, &last, &channel, "spam");
    let full = world.node(&g).export(&channel, &spam).unwrap();
    let (y, yara) = world.add("fresh");
    world.grant(
        &a,
        &admin,
        &channel,
        &yara,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.node(&y).join(&channel);
    let _ = (x, xavier);
    // Only the admin's node has the target; Yara gets the retraction first.
    world.inject(&g, &a, &Wire::Envelopes(vec![full.clone()]));
    let retraction = retract(&mut world, &a, &admin, &channel, &spam, Visibility::Shown).unwrap();
    assert_eq!(retraction.kind, RetractionKind::Moderation);
    let held = world.node(&a).export(&channel, &retraction.id).unwrap();
    world.round();
    world.inject(&a, &y, &Wire::Envelopes(vec![held]));
    world.inject(&g, &y, &Wire::Envelopes(vec![full]));
    assert!(world.node(&y).export(&channel, &spam).is_some());
    assert!(!holds_body(&mut world, &y, &channel, &spam));
}

#[test]
fn bodies_that_refer_to_a_retracted_message_are_discarded_whenever_they_arrive() {
    let mut world = World::new(3515);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "dave"]);
    let [(a, admin), (b, bob), (d, dave)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "draft");
    world.settle();
    // An edit and a reaction written before the retraction, held back from
    // the admin until after it.
    let edit_id = edit(&mut world, b, bob, &channel, &message, "final", Vec::new()).unwrap();
    let key = world.fresh();
    let reaction = world
        .node(d)
        .react(
            dave,
            &channel,
            ReactionUpdate {
                target: message.clone(),
                emoji: "👀".into(),
                active: true,
            },
            key,
            NOW,
        )
        .unwrap();
    let late = [
        world.node(b).export(&channel, &edit_id).unwrap(),
        world.node(d).export(&channel, &reaction).unwrap(),
    ];
    retract(&mut world, a, admin, &channel, &message, Visibility::Shown).unwrap();
    world.inject(b, a, &Wire::Envelopes(late.to_vec()));
    for id in [&message, &edit_id, &reaction] {
        assert!(!holds_body(&mut world, a, &channel, id));
        // Sync serves the header alone.
        let served = world.node(a).export(&channel, id).unwrap();
        assert!(
            !Envelope::open(&served, &world.registry)
                .unwrap()
                .envelope
                .has_body()
        );
    }

    // A member admitted without earlier history cannot open the reaction
    // when the retraction arrives, and discards it once the keys do.
    let second = world.say(b, bob, &channel, "second");
    world.settle();
    let key = world.fresh();
    let second_reaction = world
        .node(d)
        .react(
            dave,
            &channel,
            ReactionUpdate {
                target: second.clone(),
                emoji: "👍".into(),
                active: true,
            },
            key,
            NOW,
        )
        .unwrap();
    world.settle();
    let (c, carol) = world.add("carol");
    world.grant(
        a,
        admin,
        &channel,
        &carol,
        Role::Reader,
        HistoryAccess::FromGrant,
    );
    world.node(&c).join(&channel);
    world.settle();
    let held = world.node(d).export(&channel, &second_reaction).unwrap();
    retract(&mut world, a, admin, &channel, &second, Visibility::Shown).unwrap();
    world.settle();
    // Members discard the reaction and serve its header. A peer that kept
    // the body can still send it to Carol, who cannot open it yet.
    world.inject(d, &c, &Wire::Envelopes(vec![held]));
    assert!(holds_body(&mut world, &c, &channel, &second_reaction));
    world.grant(
        a,
        admin,
        &channel,
        &carol,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.settle();
    assert!(!holds_body(&mut world, &c, &channel, &second_reaction));
    assert!(!holds_body(&mut world, &c, &channel, &second));
}

#[test]
fn a_forged_moderation_notice_is_not_borne_out() {
    let mut world = World::new(3516);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "fine");
    let other = world.say(b, bob, &channel, "spam");
    world.settle();
    let retracted = retract(&mut world, a, admin, &channel, &other, Visibility::Shown).unwrap();
    world.settle();
    let direct = ChannelId::direct(admin, bob, &world.registry).unwrap();
    // A notice that names a retraction which does not hold for the message.
    let key = world.fresh();
    world
        .node(a)
        .author(
            admin,
            &direct,
            Body::ModerationNotice {
                channel: channel.clone(),
                target: message.clone(),
                retraction: retracted.id.clone(),
                reason: Reason {
                    code: ReasonCode::Illegal,
                    text: None,
                },
            },
            Some(key),
            NOW,
        )
        .unwrap();
    world.settle();
    let notices: Vec<_> = world
        .node(b)
        .read(bob, &direct, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .filter_map(|item| match item.body {
            Body::ModerationNotice {
                channel,
                target,
                retraction,
                ..
            } => Some((item.envelope.author, channel, target, retraction)),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 2);
    let held: Vec<bool> = notices
        .iter()
        .map(|(author, channel, target, retraction)| {
            world
                .node(b)
                .notice_holds(bob, author, channel, target, retraction)
        })
        .collect();
    let genuine = notices
        .iter()
        .position(|(_, _, target, _)| *target == other);
    let forged = notices
        .iter()
        .position(|(_, _, target, _)| *target == message);
    assert!(held[genuine.unwrap()]);
    assert!(!held[forged.unwrap()]);
    // Nor one that names the right retraction but is written by another.
    assert!(
        !world
            .node(b)
            .notice_holds(bob, bob, &channel, &other, &retracted.id)
    );
}

#[test]
fn a_hidden_placeholder_kept_by_a_forward_survives_a_restart() {
    let mut world = World::new(3517);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "quoted");
    world.settle();
    let key = world.fresh();
    world
        .node(a)
        .forward(
            admin,
            &channel,
            None,
            ForwardMessage {
                source: &channel,
                message: message.clone(),
                comment: Content::text("see this"),
            },
            key,
            NOW,
        )
        .unwrap();
    world.settle();
    retract(&mut world, a, admin, &channel, &message, Visibility::Hidden).unwrap();
    world.settle();
    assert!(item(&mut world, b, bob, &channel, &message).is_some());
    let checkpoint = world.node(b).checkpoint().unwrap();
    let mut restored = Node::new(
        world.registry.clone(),
        PeerId(b"bob again".to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"bob again")),
    );
    restored
        .add_identity(super::key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    restored.restore_checkpoint(&checkpoint).unwrap();
    restored.restored();
    let read = restored.read(bob, &channel, 0, usize::MAX).unwrap();
    let placeholder = read.iter().find(|item| item.id == message).unwrap();
    assert!(placeholder.body.content().is_none());
    assert!(placeholder.revision.retraction.is_some());
}

#[test]
fn a_retraction_voided_by_a_concurrent_removal_gives_the_body_back() {
    let mut world = World::new(3518);
    let (channel, parties) =
        shared_channel(&mut world, &["owner", "alice", "carol", "walt", "pat"]);
    let [(o, owner), (a, alice), (c, carol), (w, walt), (p, pat)] = parties.as_slice() else {
        unreachable!()
    };
    for admin in [alice, carol] {
        world.grant(o, owner, &channel, admin, Role::Admin, HistoryAccess::Full);
    }
    world.settle();
    let message = world.say(w, walt, &channel, "keep me");
    world.settle();

    // Alice retracts on one side; Carol removes Alice on the other, so the
    // retraction is written after the removal's cutoff.
    world
        .net
        .partition(&[a.clone(), w.clone()], &[o.clone(), c.clone(), p.clone()]);
    retract(&mut world, a, alice, &channel, &message, Visibility::Shown).unwrap();
    let key = world.fresh();
    world
        .node(c)
        .revoke(carol, &channel, alice, key, NOW)
        .unwrap();
    world.settle();
    assert!(!holds_body(&mut world, w, &channel, &message));
    assert!(holds_body(&mut world, p, &channel, &message));

    world.net.heal();
    world.settle();
    for (peer, reader) in [(c, carol), (w, walt), (p, pat)] {
        assert!(holds_body(&mut world, peer, &channel, &message));
        let read = item(&mut world, peer, reader, &channel, &message).unwrap();
        assert_eq!(read.body.content().unwrap().text, "keep me");
        assert!(read.revision.retraction.is_none());
    }
}

#[test]
fn a_keyless_mailbox_gives_the_body_back_when_a_removal_voids_a_retraction() {
    let mut world = World::new(3525);
    let (channel, parties) = shared_channel(&mut world, &["owner", "alice", "walt", "pat"]);
    let [(o, owner), (a, alice), (w, walt), (p, pat)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(o, owner, &channel, alice, Role::Admin, HistoryAccess::Full);
    let m = add_mailbox(&mut world, o, owner, &channel);
    world.settle();
    let message = world.say(w, walt, &channel, "keep me");
    world.settle();

    // The removal delivers keys to members, not to the mailbox: only the
    // removal of the retraction's author voids it there. The mailbox
    // learns the removal from Pat, who never held the retraction and still
    // holds the body, and wants the body again.
    world
        .net
        .partition(&[a.clone(), w.clone(), m.clone()], &[o.clone(), p.clone()]);
    retract(&mut world, a, alice, &channel, &message, Visibility::Shown).unwrap();
    world.settle();
    assert!(!holds_body(&mut world, &m, &channel, &message));
    let key = world.fresh();
    world
        .node(o)
        .revoke(owner, &channel, alice, key, NOW)
        .unwrap();
    world.settle();

    world.net.heal();
    world
        .net
        .partition(&[m.clone(), p.clone()], &[o.clone(), a.clone(), w.clone()]);
    world.settle();
    assert!(holds_body(&mut world, &m, &channel, &message));
    let read = item(&mut world, p, pat, &channel, &message).unwrap();
    assert!(read.revision.retraction.is_none());
}

#[test]
fn a_retraction_whose_authors_promotion_loses_effect_gives_the_body_back() {
    let mut world = World::new(3524);
    let (channel, parties) = shared_channel(&mut world, &["owner", "bob", "alice", "walt", "pat"]);
    let [(o, owner), (b, bob), (a, alice), (w, walt), (p, pat)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(o, owner, &channel, bob, Role::Admin, HistoryAccess::Full);
    world.settle();
    let message = world.say(w, walt, &channel, "keep me");
    world.settle();

    // Bob promotes Alice, who retracts; on the other side the owner
    // demotes Bob before the promotion, which then takes no effect. The
    // demotion names Bob, not Alice, and delivers no keys: only the lost
    // promotion voids her retraction.
    world
        .net
        .partition(&[b.clone(), a.clone(), w.clone()], &[o.clone(), p.clone()]);
    world.grant(b, bob, &channel, alice, Role::Admin, HistoryAccess::Full);
    world.settle();
    retract(&mut world, a, alice, &channel, &message, Visibility::Shown).unwrap();
    world.settle();
    assert!(!holds_body(&mut world, w, &channel, &message));
    let key = world.fresh();
    let demotion = MemberRoleUpdate {
        subject: bob,
        role: Role::Writer,
        change: MemberRoleChange::Demote {
            previous: Role::Admin,
        },
    };
    world
        .node(o)
        .change_member_role(owner, &channel, demotion, key, NOW)
        .unwrap();
    world.settle();

    world.net.heal();
    world.settle();
    for (peer, reader) in [(o, owner), (w, walt), (p, pat)] {
        assert!(holds_body(&mut world, peer, &channel, &message));
        let read = item(&mut world, peer, reader, &channel, &message).unwrap();
        assert_eq!(read.body.content().unwrap().text, "keep me");
        assert!(read.revision.retraction.is_none());
    }
}

#[test]
fn a_hidden_retraction_is_reported_to_a_reader_that_read_the_message() {
    let mut world = World::new(3519);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "carol"]);
    let [(a, admin), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "token=secret");
    world.settle();
    assert!(item(&mut world, c, carol, &channel, &message).is_some());
    let after = world.node(c).stream_len(carol, &channel, None).unwrap();
    retract(&mut world, a, admin, &channel, &message, Visibility::Hidden).unwrap();
    world.settle();
    // No placeholder in the timeline.
    assert!(item(&mut world, c, carol, &channel, &message).is_none());
    let through = world.node(c).stream_len(carol, &channel, None).unwrap();
    let revised = world
        .node(c)
        .revised_in(carol, &channel, None, after, through)
        .unwrap();
    let change = revised.iter().find(|item| item.id == message).unwrap();
    assert!(change.body.content().is_none());
    let retraction = change.revision.retraction.as_ref().unwrap();
    assert_eq!(retraction.visibility, Visibility::Hidden);
}

#[test]
fn a_retraction_in_a_subchannel_is_reported_to_its_readers() {
    let mut world = World::new(3520);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), _] = parties.as_slice() else {
        unreachable!()
    };
    let key = world.fresh();
    let sub = world
        .node(a)
        .create_subchannel(
            admin,
            &channel,
            SubchannelDraft {
                parent: None,
                name: "side".into(),
                description: String::new(),
            },
            key,
            NOW,
        )
        .unwrap();
    let key = world.fresh();
    let message = world
        .node(a)
        .author_in(
            admin,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("in the side room"),
                reply_to: None,
            },
            Some(key),
            NOW,
        )
        .unwrap();
    let after = world
        .node(a)
        .stream_len(admin, &channel, Some(&sub))
        .unwrap();
    assert!(after > 0);
    retract(&mut world, a, admin, &channel, &message, Visibility::Shown).unwrap();
    let through = world
        .node(a)
        .stream_len(admin, &channel, Some(&sub))
        .unwrap();
    let revised = world
        .node(a)
        .revised_in(admin, &channel, Some(&sub), after, through)
        .unwrap();
    let change = revised.iter().find(|item| item.id == message).unwrap();
    assert!(change.revision.retraction.is_some());
}

#[test]
fn discarded_dependents_are_not_transferred_again() {
    let mut world = World::new(3521);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob"]);
    let [(a, admin), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let m = add_mailbox(&mut world, a, admin, &channel);
    let message = world.say(b, bob, &channel, "draft");
    world.settle();
    let edit_id = edit(&mut world, b, bob, &channel, &message, "final", Vec::new()).unwrap();
    world.settle();
    retract(&mut world, a, admin, &channel, &message, Visibility::Shown).unwrap();
    world.settle();
    // The mailbox cannot tell that the edit belongs to the retracted
    // message and keeps its body; members discard it.
    assert!(holds_body(&mut world, &m, &channel, &edit_id));
    assert!(!holds_body(&mut world, a, &channel, &edit_id));
    world.node(a).take_stored();
    world.round();
    world.round();
    let registry = world.registry.clone();
    let stored = world.node(a).take_stored();
    // Neither the body nor its header is stored again.
    assert!(!stored.iter().any(|record| matches!(record,
        Stored::Envelope(signed) | Stored::TimedEnvelope { signed, .. }
            if Envelope::open(signed, &registry).is_ok_and(|opened| opened.id == edit_id))));
    assert!(!holds_body(&mut world, a, &channel, &edit_id));
}

#[test]
fn members_receive_bodies_a_mailbox_withholds() {
    let mut world = World::new(3522);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "carol"]);
    let [(a, admin), (b, _), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let m = add_mailbox(&mut world, a, admin, &channel);
    let message = world.say(a, admin, &channel, "topic");
    world.settle();
    let key = world.fresh();
    let reaction = world
        .node(c)
        .react(
            carol,
            &channel,
            ReactionUpdate {
                target: message,
                emoji: "👍".into(),
                active: true,
            },
            key,
            NOW,
        )
        .unwrap();
    world.settle();
    crafted_retraction(&mut world, c, carol, &channel, &reaction);
    world.settle();
    assert!(!holds_body(&mut world, &m, &channel, &reaction));
    // A member that first syncs with the mailbox alone receives the
    // reaction's header there, and its body from members later.
    let (d, dave) = world.add("dave");
    world.grant(a, admin, &channel, &dave, Role::Reader, HistoryAccess::Full);
    world.settle();
    world
        .net
        .partition(std::slice::from_ref(&d), &[a.clone(), b.clone(), c.clone()]);
    world.node(&d).join(&channel);
    world.settle();
    assert!(world.node(&d).export(&channel, &reaction).is_some());
    assert!(!holds_body(&mut world, &d, &channel, &reaction));
    world.net.heal();
    world.settle();
    for peer in [a, b, c, &d] {
        assert!(
            holds_body(&mut world, peer, &channel, &reaction),
            "{peer:?}"
        );
    }
}

#[test]
fn a_notice_of_any_holding_retraction_by_its_author_is_borne_out() {
    let mut world = World::new(3523);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "other"]);
    let [(a, admin), (b, bob), (o, other)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(a, admin, &channel, other, Role::Admin, HistoryAccess::Full);
    let message = world.say(b, bob, &channel, "spam");
    world.settle();
    let first = crafted_retraction(&mut world, a, admin, &channel, &message);
    let second = crafted_retraction(&mut world, o, other, &channel, &message);
    world.settle();
    assert!(
        world
            .node(b)
            .notice_holds(bob, admin, &channel, &message, &first)
    );
    assert!(
        world
            .node(b)
            .notice_holds(bob, other, &channel, &message, &second)
    );
    assert!(
        !world
            .node(b)
            .notice_holds(bob, admin, &channel, &message, &second)
    );
}

#[test]
fn a_reader_that_cannot_open_a_moderation_retraction_sees_no_placeholder() {
    let mut world = World::new(3524);
    let (channel, parties) = shared_channel(&mut world, &["admin", "bob", "carol"]);
    let [(a, admin), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(c, carol, &channel, "spam");
    world.settle();
    assert!(item(&mut world, b, bob, &channel, &message).is_some());
    // Bob is removed: he keeps the key of the message, and receives no key
    // of the epoch that seals the retraction.
    let key = world.fresh();
    world
        .node(a)
        .revoke(admin, &channel, bob, key, NOW)
        .unwrap();
    world.settle();
    let retraction = retract(&mut world, a, admin, &channel, &message, Visibility::Hidden)
        .unwrap()
        .id;
    let signed = world.node(a).export(&channel, &retraction).unwrap();
    world.inject(a, b, &Wire::Envelopes(vec![signed]));
    assert!(world.node(b).export(&channel, &retraction).is_some());
    assert!(!holds_body(&mut world, b, &channel, &message));
    assert!(item(&mut world, b, bob, &channel, &message).is_none());
}

/// Runs rounds until `peer` holds every valid entry `source` holds, and
/// fails after 20 rounds without progress.
fn catch_up(world: &mut World, source: &PeerId, peer: &PeerId, channel: &ChannelId) {
    let target = world.valid(source, channel);
    let (mut held, mut idle) = (world.valid(peer, channel).len(), 0);
    while !target.is_subset(&world.valid(peer, channel)) {
        world.round();
        let now = world.valid(peer, channel).len();
        idle = if now == held { idle + 1 } else { 0 };
        held = now;
        assert!(
            idle < 20,
            "catch-up stalls at {held} of {} valid entries",
            target.len()
        );
    }
}

/// The envelope datagrams one more round puts on the network.
fn envelopes_in_a_round(world: &mut World) -> usize {
    let before = world.sent.len();
    world.round();
    world.sent[before..]
        .iter()
        .filter(|bytes| matches!(Wire::from_bytes(bytes), Ok(Wire::Envelopes(_))))
        .count()
}

/// Sends `count` messages from `a` and retracts those in `block` together
/// after message `after`.
fn retract_a_block(
    world: &mut World,
    (a, alice): (&PeerId, &PublicKey),
    channel: &ChannelId,
    count: usize,
    block: std::ops::Range<usize>,
    after: usize,
) {
    let mut messages = Vec::with_capacity(count);
    for index in 0..count {
        messages.push(world.say(a, alice, channel, &format!("message {index}")));
        if index == after {
            for target in &messages[block.clone()] {
                retract(world, a, alice, channel, target, Visibility::Shown).unwrap();
            }
        }
        world.run();
    }
}

/// Grants `name` full history from `a` and joins it, with no ingest quota.
fn late_reader(
    world: &mut World,
    (a, alice): (&PeerId, &PublicKey),
    channel: &ChannelId,
    name: &str,
) -> (PeerId, PublicKey) {
    let (peer, identity) = world.add(name);
    world.grant(
        a,
        alice,
        channel,
        &identity,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.node(&peer).join(channel);
    world.node(&peer).set_quota(None);
    (peer, identity)
}

#[test]
fn a_long_run_of_retracted_headers_does_not_stall_catch_up() {
    let mut world = World::new(3541);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (a, alice) = &parties[0];
    // More than a batch (256) of contiguous positions that a new member
    // receives as headers alone and whose bodies no peer holds.
    retract_a_block(&mut world, (a, alice), &channel, 1_500, 100..500, 700);
    world.settle();
    let (d, _) = late_reader(&mut world, (a, alice), &channel, "dave");
    catch_up(&mut world, a, &d, &channel);
    assert_eq!(world.valid(&d, &channel), world.valid(a, &channel));
    // No peer sends again a header that a summary reports as bare.
    assert_eq!(envelopes_in_a_round(&mut world), 0);
}

#[test]
fn a_restarted_member_keeps_syncing_past_retracted_headers() {
    let mut world = World::new(3542);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    retract_a_block(&mut world, (a, alice), &channel, 400, 50..350, 360);
    world.settle();
    // A restart forgets which bodies a retraction withheld: the retracted
    // headers become bare positions.
    let checkpoint = world.node(b).checkpoint().unwrap();
    let mut restarted = common::node(world.registry.clone(), b"bob", b"bob restarted");
    let keys = Identity::named(&world.registry, world.suite, "bob");
    restarted
        .add_identity(keys.secret, keys.kem, &[], NOW)
        .unwrap();
    restarted.restore_checkpoint(&checkpoint).unwrap();
    restarted.restored();
    world.nodes.remove(b);
    // Written while the member is away, so that only sync delivers them.
    let later: Vec<MsgId> = (0..20)
        .map(|index| world.say(a, alice, &channel, &format!("later {index}")))
        .collect();
    world.run();
    world.nodes.insert(b.clone(), restarted);
    world.node(b).set_quota(None);
    catch_up(&mut world, a, b, &channel);
    assert_eq!(world.valid(b, &channel), world.valid(a, &channel));
    for id in &later {
        assert!(item(&mut world, b, bob, &channel, id).is_some());
    }
    assert_eq!(envelopes_in_a_round(&mut world), 0);
}

#[test]
fn attachment_pieces_of_retracted_messages_do_not_stall_catch_up() {
    use airc_node::AttachmentUpload;

    let mut world = World::new(3543);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (a, alice) = &parties[0];
    // Three attachments of 96 pieces each: 291 contiguous positions whose
    // bodies a retraction removes.
    let bytes = vec![7; 96 * airc_proto::limits::BLOB_CHUNK_BYTES];
    let mut attached = Vec::new();
    for index in 0..3 {
        let key = world.fresh();
        let upload = AttachmentUpload {
            sub: None,
            reply_to: None,
            content: Content::text(format!("attachment {index}")),
            bytes: &bytes,
            media_type: "application/octet-stream".into(),
            name: None,
            idem: key,
        };
        attached.push(world.node(a).attach(alice, &channel, upload, NOW).unwrap());
        world.run();
    }
    for message in &attached {
        retract(&mut world, a, alice, &channel, message, Visibility::Shown).unwrap();
    }
    for index in 0..20 {
        world.say(a, alice, &channel, &format!("later {index}"));
    }
    world.settle();
    let (d, _) = late_reader(&mut world, (a, alice), &channel, "dave");
    catch_up(&mut world, a, &d, &channel);
    assert_eq!(world.valid(&d, &channel), world.valid(a, &channel));
    assert_eq!(envelopes_in_a_round(&mut world), 0);
}

/// Nodes marked in `World::sync9` send sync 9 and drop sync 10, as a build
/// of sync 9 does; they run this build's replica code otherwise, so a
/// sender among them walks its log with bodies first.
#[test]
fn sync_9_and_sync_10_peers_converge_past_retracted_headers() {
    use airc_proto::{MIN_WIRE_VERSION, WIRE_VERSION};

    let mut world = World::new(3544);
    let (b, dave) = (PeerId(b"bob".to_vec()), PeerId(b"dave".to_vec()));
    world.sync9.extend([b.clone(), dave.clone()]);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (a, alice) = &parties[0];
    retract_a_block(&mut world, (a, alice), &channel, 600, 100..400, 450);
    world.settle();
    catch_up(&mut world, a, &b, &channel);
    assert_eq!(world.valid(&b, &channel), world.valid(a, &channel));

    // A new member on each version. The sync 9 one reports no bare
    // positions; senders walk their logs with entries held with a body
    // first, so its batches are not filled with headers it holds.
    let (_, dave_identity) = late_reader(&mut world, (a, alice), &channel, "dave");
    let (erin, erin_identity) = late_reader(&mut world, (a, alice), &channel, "erin");
    for peer in [&dave, &erin] {
        catch_up(&mut world, a, peer, &channel);
        assert_eq!(world.valid(peer, &channel), world.valid(a, &channel));
    }
    let mut expected = world.chats(a, alice, &channel);
    expected.sort();
    for (peer, me) in [(&dave, &dave_identity), (&erin, &erin_identity)] {
        let mut read = world.chats(peer, me, &channel);
        read.sort();
        assert_eq!(read, expected);
    }

    let node = world.node(a);
    assert_eq!(node.peer_sync_version(&b), Some(MIN_WIRE_VERSION));
    assert_eq!(node.peer_sync_version(&dave), Some(MIN_WIRE_VERSION));
    assert_eq!(node.peer_sync_version(&erin), Some(WIRE_VERSION));
    assert_eq!(node.version_observations().count(), 0);
    assert!(world.sent.iter().any(|bytes| bytes[0] == MIN_WIRE_VERSION));
}

/// A peer that sent sync 9 and then upgraded is written sync 10 again once
/// its release advertisement reports sync 10, and writes sync 10 back.
#[test]
fn an_upgraded_peer_pair_returns_to_sync_10() {
    use airc_proto::{MIN_WIRE_VERSION, WIRE_VERSION};

    let mut world = World::new(3545);
    let b = PeerId(b"bob".to_vec());
    world.sync9.insert(b.clone());
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (_, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&b, &bob, &channel, "on sync 9");
    world.settle();
    assert_eq!(world.node(&a).peer_sync_version(&b), Some(MIN_WIRE_VERSION));
    assert_eq!(world.chats(&a, &alice, &channel), ["on sync 9"]);

    world.sync9.remove(&b);
    world.settle();
    assert_eq!(
        (
            world.node(&a).peer_sync_version(&b),
            world.node(&b).peer_sync_version(&a)
        ),
        (Some(WIRE_VERSION), Some(WIRE_VERSION))
    );
    world.say(&a, &alice, &channel, "on sync 10");
    world.settle();
    assert_eq!(world.chats(&b, &bob, &channel), ["on sync 9", "on sync 10"]);
}

/// A sync 9 peer reports no bare positions, so a header this replica holds
/// without the body it still wants is not offered to it, also when the
/// sender walks its log.
#[test]
fn a_sync_9_peer_is_not_sent_bare_headers_in_a_log_walk() {
    let mut world = World::new(3546);
    let d = PeerId(b"dave".to_vec());
    world.sync9.insert(d.clone());
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let message = world.say(b, bob, &channel, "one");
    world.settle();
    let signed = world.node(b).export(&channel, &message).unwrap();
    world.nodes.remove(b);
    let mut next = Envelope::open(&signed, &world.registry).unwrap().envelope;
    next.seq += 1;
    next.prev = Some(message);
    next.idem = None;
    let Body::Detachable(held) = &next.body else {
        panic!("version 21 seals detachable bodies")
    };
    next.body = Body::Detachable(held.header());
    let header = next.seal(&key("bob").0, &world.registry).unwrap();
    let bare = Envelope::open(&header, &world.registry).unwrap().id;
    world.inject(b, a, &Wire::Envelopes(vec![header]));
    world.node(a).take_outbox();
    // More lacking positions than one lookup covers, while fewer bodies
    // than a response holds remain: the sender walks its log for headers
    // held alone. The retracted headers fit in one response, which a sync
    // 9 peer that holds them without reporting them needs.
    retract_a_block(&mut world, (a, alice), &channel, 550, 100..350, 400);
    world.settle();

    late_reader(&mut world, (a, alice), &channel, "dave");
    let mut target = world.valid(a, &channel);
    assert!(target.remove(&bare));
    let (mut held, mut idle) = (0, 0);
    while !target.is_subset(&world.valid(&d, &channel)) {
        world.round();
        let now = world.valid(&d, &channel).len();
        idle = if now == held { idle + 1 } else { 0 };
        held = now;
        assert!(idle < 20, "catch-up stalls at {held} of {}", target.len());
    }
    assert!(world.node(&d).export(&channel, &bare).is_none());
}
