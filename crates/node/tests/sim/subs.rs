use super::*;
use airc_node::ChannelTerms;
use airc_node::{MemberRoleChange, MemberRoleUpdate};
use airc_proto::limits::DEFAULT_SUB_LIFETIME_MS as HOUR;

/// Admits the identity derived from `name` as a sub-identity of `issuer`
/// and holds its keys on the issuer's node.
fn admit(
    world: &mut World,
    peer: &PeerId,
    issuer: &PublicKey,
    channel: &ChannelId,
    name: &str,
    now: u64,
) -> PublicKey {
    let (kem_secret, kem_public) = kem(name);
    let idem = world.fresh();
    let granted = world
        .node(peer)
        .admit_sub(
            issuer,
            channel,
            SubIdentityAdmission {
                secret: key(name).0,
                kem_secret,
                kind: ParticipantKind::Agent,
                role: Role::Writer,
                lifetime_ms: HOUR,
            },
            idem,
            now,
        )
        .unwrap();
    assert_eq!(
        (&granted.subject, granted.expires_ms),
        (&key(name).1, now + HOUR)
    );
    world.kems.insert(granted.subject.clone(), kem_public);
    granted.subject
}

/// A sub-delegation of the owner key derived from `issuer`.
fn sub_chain(
    issuer: &str,
    subject: &PublicKey,
    channel: &ChannelId,
    window_ms: u64,
) -> Vec<Signed<Delegation>> {
    let link = Delegation {
        issuer: key(issuer).1,
        subject: subject.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Only(vec![channel.clone()]),
        not_before_ms: NOW,
        not_after_ms: Some(NOW + window_ms),
        sub: true,
    };
    vec![Signed::seal(&link, &key(issuer).0, &Registry::default()).unwrap()]
}

fn member(world: &mut World, peer: &PeerId, channel: &ChannelId, identity: &PublicKey) -> bool {
    world
        .node(peer)
        .members(channel)
        .unwrap()
        .contains_key(identity)
}

#[test]
fn a_writer_admits_a_sub_identity_that_reads_from_its_admission_on() {
    let mut world = World::new(1001);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&a, &alice, &channel, "before");
    world.settle();

    let helper = admit(&mut world, &b, &bob, &channel, "helper", NOW);
    world.settle();
    for peer in [&a, &b] {
        let members = world.node(peer).members(&channel).unwrap();
        let record = &members[&helper];
        assert_eq!(
            (
                record.role,
                record.history,
                &record.issuer,
                record.expires_ms
            ),
            (
                Role::Writer,
                HistoryAccess::FromGrant,
                &Some(bob.clone()),
                Some(NOW + HOUR)
            )
        );
        // Bob is his own owner, and so the owner of his sub-identity.
        assert_eq!(
            (&record.owner, record.kind),
            (&bob, Some(ParticipantKind::Agent))
        );
    }

    world.say(&b, &helper, &channel, "from the helper");
    world.settle();
    world.say(&a, &alice, &channel, "after");
    world.settle();
    assert_eq!(
        world.chats(&a, &alice, &channel),
        ["before", "from the helper", "after"]
    );
    assert_eq!(
        world.chats(&b, &helper, &channel),
        ["from the helper", "after"]
    );
}

#[test]
fn an_operator_cannot_grant_its_helper_full_history_or_an_elevated_role() {
    let mut world = World::new(1009);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!();
    };
    world.grant(a, alice, &channel, bob, Role::Operator, HistoryAccess::Full);
    world.say(a, alice, &channel, "existing history");
    world.settle();
    let helper = admit(&mut world, b, bob, &channel, "helper", NOW);
    let chain = sub_chain("bob", &helper, &channel, HOUR);
    let helper_kem = world.kems[&helper].clone();
    world.node(b).take_stored();

    for (role, history) in [
        (Role::Operator, HistoryAccess::FromGrant),
        (Role::Writer, HistoryAccess::Full),
    ] {
        let retry = world.fresh();
        assert_eq!(
            world.node(b).grant(
                bob,
                &channel,
                MemberAdmission {
                    subject: &helper,
                    kem_key: &helper_kem,
                    chain: &chain,
                    role,
                    history
                },
                retry,
                NOW
            ),
            Err(Error::Rejected(Reject::Role))
        );
        assert!(world.node(b).take_stored().is_empty());
    }
    assert!(world.chats(b, &helper, &channel).is_empty());
}

#[test]
fn a_writer_keeps_its_helper_when_control_keys_need_another_delivery() {
    let mut world = World::new(1010);
    let (a, alice) = world.add("alice");
    let (_, bob) = world.add("bob");
    world
        .node(&a)
        .add_identity(key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    let channel = world
        .node(&a)
        .create_channel(&alice, "many epochs", &[], idem(1), NOW)
        .unwrap();
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );

    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"helper after many epochs");
    let mut recipients = [(&alice, kem("alice").1), (&bob, kem("bob").1)];
    recipients.sort_by_key(|(identity, _)| *identity);
    // The grant format sends 128 earlier epoch keys in its first bundle.
    for seq in 2..132 {
        let slot = Slot {
            channel: &channel,
            author: &alice,
            seq,
        };
        let bundle = KeyBundle {
            fresh: Some(EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap()),
            earlier: Vec::new(),
        };
        let wraps = recipients
            .iter()
            .map(|(identity, kem)| {
                Wrap::seal(slot, identity, kem, &bundle, &registry, &mut entropy).unwrap()
            })
            .collect();
        let key = world.fresh();
        world
            .node(&a)
            .author(
                &alice,
                &channel,
                Body::Acl(AclOp::Rekey(KeyUpdate { fresh: true, wraps })),
                Some(key),
                NOW,
            )
            .unwrap();
    }
    world.node(&a).take_stored();
    let helper = admit(&mut world, &a, &bob, &channel, "helper", NOW);
    let updates = world.node(&a).take_stored();
    assert!(updates.iter().filter_map(Stored::envelope).any(|signed| {
        let entry = Envelope::open(signed, &registry).unwrap().envelope;
        entry.author == helper && matches!(entry.body, Body::KeyRequest { .. })
    }));
    world.say(&a, &helper, &channel, "admitted and able to write");
    assert_eq!(
        world.chats(&a, &helper, &channel),
        ["admitted and able to write"]
    );
}

#[test]
fn admissions_beyond_the_limits_are_refused_by_every_peer() {
    let mut world = World::new(1002);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel_with(
            &alice,
            "ops",
            &[],
            ChannelTerms {
                max_subs: 1,
                ..Default::default()
            },
            idem(1),
            NOW,
        )
        .unwrap();
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&channel);
    world.settle();
    let helper = admit(&mut world, &b, &bob, &channel, "helper", NOW);
    world.settle();

    // The node refuses what resolution would not count.
    let (_, second) = key("second");
    let second_kem = kem("second").1;
    let refused = |world: &mut World, me: &PublicKey, role: Role, lifetime: u64| {
        let idem = world.fresh();
        world.node(&b).admit_sub(
            me,
            &channel,
            SubIdentityAdmission {
                secret: key("second").0,
                kem_secret: kem("second").0,
                kind: ParticipantKind::Agent,
                role,
                lifetime_ms: lifetime,
            },
            idem,
            NOW,
        )
    };
    for (me, role, lifetime) in [
        (&bob, Role::Writer, HOUR),     // over the count
        (&bob, Role::Admin, HOUR),      // admin
        (&bob, Role::Reader, HOUR + 1), // over the lifetime
        (&helper, Role::Reader, HOUR),  // a sub-identity admits nobody
    ] {
        assert!(
            matches!(
                refused(&mut world, me, role, lifetime),
                Err(Error::SubLimit(_))
            ),
            "{role:?} {lifetime}"
        );
    }

    // A window over the channel's limit does not verify anywhere.
    let long = sub_chain("bob", &second, &channel, HOUR + 1);
    let key = world.fresh();
    assert_eq!(
        world.node(&b).grant(
            &bob,
            &channel,
            MemberAdmission {
                subject: &second,
                kem_key: &second_kem,
                chain: &long,
                role: Role::Reader,
                history: HistoryAccess::FromGrant
            },
            key,
            NOW
        ),
        Err(Error::Rejected(Reject::Chain))
    );

    // The generic grant path applies the same bounds before admitting the entry.
    let chain = sub_chain("bob", &second, &channel, HOUR);
    for (peer, me, history) in [
        (&b, &bob, HistoryAccess::FromGrant),
        (&b, &bob, HistoryAccess::Full),
    ] {
        let key = world.fresh();
        assert_eq!(
            world.node(peer).grant(
                me,
                &channel,
                MemberAdmission {
                    subject: &second,
                    kem_key: &second_kem,
                    chain: &chain,
                    role: Role::Reader,
                    history
                },
                key,
                NOW
            ),
            Err(Error::Rejected(Reject::Role))
        );
    }
    // An admin does not admit another member's sub-identity.
    let key = world.fresh();
    let _ = world.node(&a).grant(
        &alice,
        &channel,
        MemberAdmission {
            subject: &second,
            kem_key: &second_kem,
            chain: &chain,
            role: Role::Reader,
            history: HistoryAccess::FromGrant,
        },
        key,
        NOW,
    );
    world.settle();
    for peer in [&a, &b] {
        assert!(!member(&mut world, peer, &channel, &second));
        assert!(member(&mut world, peer, &channel, &helper));
    }
    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));
}

#[test]
fn demotion_preserves_helpers_history_and_rejects_late_writes() {
    let mut world = World::new(1012);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, alice), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(a, alice, &channel, bob, Role::Operator, HistoryAccess::Full);
    world.settle();
    let helper = admit(&mut world, b, bob, &channel, "demotion-helper", NOW);
    world.say(b, bob, &channel, "member history");
    world.say(b, &helper, &channel, "helper history");
    world.settle();
    let before = world.node(a).members(&channel).unwrap();
    let demote = |role, previous| MemberRoleUpdate {
        subject: bob,
        role,
        change: MemberRoleChange::Demote { previous },
    };
    world
        .net
        .partition(std::slice::from_ref(b), &[a.clone(), c.clone()]);
    let retry = world.fresh();
    world
        .node(a)
        .change_member_role(
            alice,
            &channel,
            demote(Role::Writer, Role::Operator),
            retry,
            NOW,
        )
        .unwrap();
    world.say(b, bob, &channel, "offline write within the lower role");
    world.net.heal();
    world.settle();
    assert_eq!(
        world.node(b).members(&channel).unwrap()[&helper],
        before[&helper]
    );

    world
        .net
        .partition(std::slice::from_ref(b), &[a.clone(), c.clone()]);
    let retry = world.fresh();
    world
        .node(a)
        .change_member_role(
            alice,
            &channel,
            demote(Role::Reader, Role::Writer),
            retry,
            NOW,
        )
        .unwrap();
    let late_member = world.say(b, bob, &channel, "late member write");
    let late_helper = world.say(b, &helper, &channel, "late helper write");
    world.say(a, alice, &channel, "after demotion");
    world.settle();
    world.net.heal();
    world.settle();

    let valid = world.valid(a, &channel);
    assert!(!valid.contains(&late_member) && !valid.contains(&late_helper));
    for peer in [a, b, c] {
        let members = world.node(peer).members(&channel).unwrap();
        assert_eq!(members[&helper].role, Role::Reader);
        assert_eq!(members[bob].role, Role::Reader);
        assert_eq!(members[bob].history, before[bob].history);
        for identity in [bob, &helper] {
            assert_eq!(members[identity].kem_key, before[identity].kem_key);
            assert_eq!(members[identity].expires_ms, before[identity].expires_ms);
            assert_eq!(members[identity].issuer, before[identity].issuer);
        }
        assert_eq!(world.valid(peer, &channel), valid);
    }
    for (peer, reader) in [(a, alice), (b, bob), (b, &helper), (c, carol)] {
        let mut history = world.chats(peer, reader, &channel);
        history.sort_unstable();
        assert_eq!(
            history,
            [
                "after demotion",
                "helper history",
                "member history",
                "offline write within the lower role"
            ]
        );
    }
    for author in [bob, &helper] {
        let retry = world.fresh();
        assert_eq!(
            world.node(b).send(
                author,
                &channel,
                Content::text("readers cannot post"),
                None,
                retry,
                NOW
            ),
            Err(Error::Rejected(Reject::Role))
        );
    }

    let checkpoint = world.node(a).checkpoint().unwrap();
    let mut restarted = Node::new(
        Registry::default(),
        a.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"demoted checkpoint")),
    );
    restarted
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    restarted.restore_checkpoint(&checkpoint).unwrap();
    restarted.restored();
    world.nodes.insert(a.clone(), restarted);
    assert_eq!(
        world.node(a).members(&channel).unwrap()[&helper].role,
        Role::Reader
    );
    assert_eq!(world.valid(a, &channel), valid);
}

#[test]
fn removing_an_issuer_removes_its_sub_identities_in_the_same_epoch() {
    let mut world = World::new(1003);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (c, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let first = admit(&mut world, &b, &bob, &channel, "first", NOW);
    let second = admit(&mut world, &b, &bob, &channel, "second", NOW);
    world.say(&b, &first, &channel, "kept");
    world.settle();

    // The sub-identities do not hear of the removal and keep writing.
    world
        .net
        .partition(std::slice::from_ref(&b), &[a.clone(), c.clone()]);
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &bob, key, NOW)
        .unwrap();
    // The removal's own epoch fits the membership without the three.
    world.say(&a, &alice, &channel, "after");
    world.say(&b, &second, &channel, "void");
    world.settle();
    world.net.heal();
    world.settle();

    for (peer, reader) in [(&a, &alice), (&c, &carol)] {
        for gone in [&bob, &first, &second] {
            assert!(!member(&mut world, peer, &channel, gone));
        }
        assert_eq!(world.chats(peer, reader, &channel), ["kept", "after"]);
    }
    assert_eq!(world.valid(&a, &channel), world.valid(&c, &channel));
    // A removed identity is sent ACL operations only.
    for reader in [&bob, &first, &second] {
        assert!(
            !world
                .chats(&b, reader, &channel)
                .contains(&"after".to_owned())
        );
    }
}

#[test]
fn a_member_removes_its_own_sub_identity_and_leaving_removes_them_all() {
    let mut world = World::new(1004);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (c, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let first = admit(&mut world, &b, &bob, &channel, "first", NOW);
    let second = admit(&mut world, &b, &bob, &channel, "second", NOW);
    world.say(&b, &second, &channel, "kept");
    world.settle();

    // Carol is a writer and did not issue it.
    let key = world.fresh();
    assert_eq!(
        world.node(&c).revoke(&carol, &channel, &first, key, NOW),
        Err(Error::Rejected(Reject::Role))
    );
    let key = world.fresh();
    world
        .node(&b)
        .revoke(&bob, &channel, &first, key, NOW)
        .unwrap();
    world.settle();
    assert!(!member(&mut world, &a, &channel, &first));
    assert!(member(&mut world, &a, &channel, &second));

    let key = world.fresh();
    world.node(&b).leave(&bob, &channel, key, NOW).unwrap();
    world.settle();
    for gone in [&bob, &second] {
        assert!(!member(&mut world, &a, &channel, gone));
    }
    assert_eq!(world.chats(&a, &alice, &channel), ["kept"]);
    assert_eq!(world.valid(&a, &channel), world.valid(&c, &channel));
}

#[test]
fn a_sub_identity_is_removed_when_its_sub_delegation_ends_unless_renewed() {
    let mut world = World::new(1005);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    let renewed = admit(&mut world, &b, &bob, &channel, "renewed", NOW);
    let lapsed = admit(&mut world, &b, &bob, &channel, "lapsed", NOW);
    world.settle();

    // Before the end nothing is removed.
    world.node(&b).tick(NOW + HOUR - 1);
    world.settle();
    assert!(member(&mut world, &a, &channel, &lapsed));

    let half = NOW + HOUR / 2;
    let key = world.fresh();
    let grant = world
        .node(&b)
        .renew_sub(&bob, &channel, &renewed, HOUR, key, half)
        .unwrap();
    assert_eq!(grant.expires_ms, half + HOUR);
    // A retry writes nothing and returns the same grant.
    assert_eq!(
        world
            .node(&b)
            .renew_sub(&bob, &channel, &renewed, HOUR, key, half + 5),
        Ok(grant)
    );
    // Only the issuer renews.
    let key = world.fresh();
    assert!(matches!(
        world
            .node(&a)
            .renew_sub(&alice, &channel, &lapsed, HOUR, key, half),
        Err(Error::SubLimit(_))
    ));

    world.node(&b).tick(NOW + HOUR);
    world.settle();
    for peer in [&a, &b] {
        assert!(!member(&mut world, peer, &channel, &lapsed));
        assert_eq!(
            world.node(peer).members(&channel).unwrap()[&renewed].expires_ms,
            Some(half + HOUR)
        );
    }
    world.say(&b, &renewed, &channel, "still here");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["still here"]);

    // The issuer's node is silent at the end: an admin acts after the
    // grace period and not before.
    world.node(&a).tick(half + HOUR + 1_000);
    world.settle();
    assert!(member(&mut world, &b, &channel, &renewed));
    world.node(&a).tick(half + HOUR + 30_000);
    world.settle();
    for peer in [&a, &b] {
        assert!(!member(&mut world, peer, &channel, &renewed));
    }
    assert_eq!(world.chats(&a, &alice, &channel), ["still here"]);
}

#[test]
fn an_agents_sub_identity_is_an_agent_under_the_agents_owner() {
    let mut world = World::new(1006);
    let (a, alice) = world.add("alice");
    let registry = Registry::default();
    let (owner_secret, owner) = key("owner of xavier");
    let (secret, xavier) = key("xavier");
    let delegate = |may_delegate| {
        let link = Delegation {
            issuer: owner.clone(),
            subject: xavier.clone(),
            kind: ParticipantKind::Agent,
            may_delegate,
            channels: ChannelScope::Any,
            not_before_ms: 0,
            not_after_ms: None,
            sub: false,
        };
        vec![Signed::seal(&link, &owner_secret, &registry).unwrap()]
    };
    let x = PeerId(b"xavier".to_vec());
    let mut node = Node::new(
        registry.clone(),
        x.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"xavier")),
    );
    node.add_identity(secret, kem("xavier").0, &delegate(false), NOW)
        .unwrap();
    world.nodes.insert(x.clone(), node);
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let key_ = world.fresh();
    world
        .node(&a)
        .grant(
            &alice,
            &channel,
            MemberAdmission {
                subject: &xavier,
                kem_key: &kem("xavier").1,
                chain: &delegate(true),
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            key_,
            NOW,
        )
        .unwrap();
    world.node(&x).join(&channel);
    world.settle();

    // The owner did not permit delegation.
    let (_, helper) = key("helper");
    assert!(
        !world
            .node(&x)
            .members(&channel)
            .unwrap()
            .contains_key(&helper)
    );
    let key_ = world.fresh();
    assert!(matches!(
        world.node(&x).admit_sub(
            &xavier,
            &channel,
            SubIdentityAdmission {
                secret: key("helper").0,
                kem_secret: kem("helper").0,
                kind: ParticipantKind::Human,
                role: Role::Writer,
                lifetime_ms: HOUR
            },
            key_,
            NOW
        ),
        Err(Error::SubLimit(_))
    ));

    world
        .node(&x)
        .set_delegation(&xavier, &delegate(true), NOW)
        .unwrap();
    let key_ = world.fresh();
    world
        .node(&x)
        .admit_sub(
            &xavier,
            &channel,
            SubIdentityAdmission {
                secret: key("helper").0,
                kem_secret: kem("helper").0,
                kind: ParticipantKind::Human,
                role: Role::Writer,
                lifetime_ms: HOUR,
            },
            key_,
            NOW,
        )
        .unwrap();
    world.settle();
    let record = world.node(&a).members(&channel).unwrap()[&helper].clone();
    assert_eq!(
        (record.owner, record.kind, record.issuer),
        (owner, Some(ParticipantKind::Agent), Some(xavier))
    );
}
