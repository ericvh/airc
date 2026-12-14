//! Key epochs and recovery in the simulated network.

use airc_node::{ChannelGuide, GuideRevision};

use super::*;

#[test]
fn concurrent_membership_changes_end_in_an_epoch_for_the_merged_membership() {
    let mut world = World::new(14);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (c, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let (d, dave) = world.add("dave");
    world.node(&d).join(&channel);
    world.grant(&a, &alice, &channel, &bob, Role::Admin, HistoryAccess::Full);
    world.settle();

    // Alice removes Carol while Bob admits Dave. Neither epoch fits the
    // merged membership: one lacks Dave, the other includes Carol.
    world
        .net
        .partition(&[a.clone(), c.clone()], &[b.clone(), d.clone()]);
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &carol, key, NOW)
        .unwrap();
    world.grant(
        &b,
        &bob,
        &channel,
        &dave,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.settle();
    world.net.heal();
    world.settle();

    world.say(&b, &bob, &channel, "merged");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["merged"]);
    assert_eq!(world.chats(&d, &dave, &channel), ["merged"]);
    assert!(world.chats(&c, &carol, &channel).is_empty());
    let members = world.node(&a).members(&channel).unwrap();
    assert_eq!(
        members.keys().collect::<BTreeSet<_>>(),
        BTreeSet::from([&alice, &bob, &dave])
    );
}

#[test]
fn a_key_update_that_omits_a_member_is_refused() {
    let mut world = World::new(15);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    let items = world.node(&b).read(&bob, &channel, 0, usize::MAX).unwrap();
    let head = items.last().unwrap();
    assert!(matches!(head.body, Body::Acl(AclOp::Grant(_))));

    // Alice signs an epoch wrapped to herself only.
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"forged epoch");
    let rekey = |recipients: &[(&PublicKey, KemPublicKey)], entropy: &mut SeededEntropy| {
        let slot = Slot {
            channel: &channel,
            author: &alice,
            seq: head.envelope.seq + 1,
        };
        let bundle = KeyBundle {
            fresh: Some(EpochKeys::generate(Classic::ID, &registry, entropy).unwrap()),
            earlier: Vec::new(),
        };
        let mut wraps: Vec<Wrap> = recipients
            .iter()
            .map(|(who, kem)| {
                Wrap::seal(
                    slot,
                    Recipient::Key((*who).clone()),
                    kem,
                    &bundle,
                    &registry,
                    entropy,
                )
                .unwrap()
            })
            .collect();
        wraps.sort_by(|x, y| x.recipient.cmp(&y.recipient));
        Envelope {
            auth: vec![head.id.clone()],
            ..Envelope::new(
                channel.clone(),
                alice.clone(),
                slot.seq,
                Some(head.id.clone()),
                Body::Acl(AclOp::Rekey(KeyUpdate { fresh: true, wraps })),
            )
        }
        .seal(&key("alice").0, &registry)
        .unwrap()
    };
    let held = world.node(&b).held(&channel);
    let partial = rekey(&[(&alice, kem("alice").1)], &mut entropy);
    world.inject(&a, &b, &Wire::Envelopes(vec![partial]));
    assert_eq!(world.node(&b).held(&channel), held);

    // The same operation wrapped to both members is accepted.
    let complete = rekey(
        &[(&alice, kem("alice").1), (&bob, kem("bob").1)],
        &mut entropy,
    );
    world.inject(&a, &b, &Wire::Envelopes(vec![complete]));
    assert_eq!(world.node(&b).held(&channel), held + 1);
}

#[test]
fn an_old_epoch_is_not_reused_when_membership_returns_to_its_recipients() {
    let mut world = World::new(16);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    // Carol joins with full history, which hands her the key of the epoch
    // that was wrapped to Alice and Bob only. Then she is removed.
    let (c, carol) = world.add("carol");
    world.node(&c).join(&channel);
    world.grant(
        &a,
        &alice,
        &channel,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.settle();
    let key = world.fresh();
    let revoke = world
        .node(&a)
        .revoke(&alice, &channel, &carol, key, NOW)
        .unwrap();
    world.settle();

    // The members are Alice and Bob again. A message now must not be sealed
    // under the old epoch with the same recipients.
    let after = world.say(&b, &bob, &channel, "carol is gone");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["carol is gone"]);
    let sealed = world.node(&b).export(&channel, &after).unwrap();
    let opened = Envelope::open(&sealed, &Registry::default()).unwrap();
    assert!(
        opened
            .envelope
            .body
            .sealed()
            .is_some_and(|s| s.epoch == revoke)
    );
    world.inject(&b, &c, &Wire::Envelopes(vec![sealed]));
    assert!(world.chats(&c, &carol, &channel).is_empty());
}

#[test]
fn full_history_is_delivered_however_many_epochs_there_were() {
    let mut world = World::new(21);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (_, carol) = world.add("carol");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "first epoch");
    // Each admission and each removal creates an epoch.
    for _ in 0..70 {
        world.grant(
            &a,
            &alice,
            &channel,
            &carol,
            Role::Writer,
            HistoryAccess::FromGrant,
        );
        let key = world.fresh();
        world
            .node(&a)
            .revoke(&alice, &channel, &carol, key, NOW)
            .unwrap();
    }
    world.say(&a, &alice, &channel, "last epoch");

    // 141 epochs do not fit one entry: the grant is followed by a delivery.
    let held = world.node(&a).held(&channel);
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );
    assert_eq!(world.node(&a).held(&channel), held + 2);
    world.node(&b).join(&channel);
    for _ in 0..40 {
        world.round();
    }
    // Read positions follow the order in which entries became readable,
    // which depends on envelope IDs; the set of entries does not.
    let mut chats = world.chats(&b, &bob, &channel);
    chats.sort();
    assert_eq!(chats, ["first epoch", "last epoch"]);
    assert_eq!(world.node(&b).held(&channel), world.node(&a).held(&channel));
}

#[test]
fn a_member_whose_wrap_does_not_open_is_given_its_keys_again() {
    let mut world = World::new(22);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let markdown = "Review changes in build";
    let guide = world
        .node(&a)
        .set_channel_guide(
            &alice,
            &channel,
            Some(markdown.to_owned()),
            None,
            idem(2),
            NOW,
        )
        .unwrap();
    world.say(&a, &alice, &channel, "one");
    let items = world
        .node(&a)
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap();
    let (genesis, head) = (items.first().unwrap(), items.last().unwrap());

    // Alice signs a grant whose wrap for Bob is made for another key.
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"bad wrap");
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: head.envelope.seq + 1,
    };
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let mut wraps = vec![
        Wrap::seal(
            slot,
            Recipient::Key(alice.clone()),
            &kem("alice").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
        Wrap::seal(
            slot,
            Recipient::Key(bob.clone()),
            &kem("someone else").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
    ];
    wraps.sort_by(|x, y| x.recipient.cmp(&y.recipient));
    let grant = Envelope {
        auth: vec![genesis.id.clone()],
        ..Envelope::new(
            channel.clone(),
            alice.clone(),
            slot.seq,
            Some(head.id.clone()),
            Body::Acl(AclOp::Grant(Grant {
                subject: bob.clone(),
                chain: Vec::new(),
                role: Role::Writer,
                history: HistoryAccess::Full,
                kem_key: kem("bob").1,
                keys: KeyUpdate { fresh: true, wraps },
            })),
        )
    }
    .seal(&key("alice").0, &registry)
    .unwrap();
    world.inject(&b, &a, &Wire::Envelopes(vec![grant.clone()]));
    world.node(&b).join(&channel);
    let mut admission: Vec<_> = [&genesis.id, &guide, &head.id]
        .into_iter()
        .map(|id| world.node(&a).export(&channel, id).unwrap())
        .collect();
    admission.push(grant);
    world.inject(&a, &b, &Wire::Envelopes(admission));
    assert!(world.node(&b).members(&channel).unwrap().contains_key(&bob));
    assert!(world.node(&b).export(&channel, &guide).is_some());
    assert_eq!(
        world.node(&b).channel_guide(&bob, &channel).unwrap(),
        ChannelGuide::Pending
    );
    world.settle();
    assert_eq!(
        world.node(&b).channel_guide(&bob, &channel).unwrap(),
        ChannelGuide::Revision(GuideRevision {
            revision: guide,
            author: alice.clone(),
            owner: alice.clone(),
            markdown: Some(markdown.into()),
        })
    );

    // Bob's node says so; Alice's node answers with the keys Bob may hold.
    let requests = |world: &mut World| {
        world
            .node(&a)
            .read(&alice, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter(|item| matches!(item.body, Body::KeyRequest { .. }))
            .map(|item| item.envelope.author.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(requests(&mut world), std::slice::from_ref(&bob));
    assert_eq!(world.chats(&b, &bob, &channel), ["one"]);
    world.say(&b, &bob, &channel, "two");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["one", "two"]);

    // Nothing more is asked or answered: the request, one delivery, "two".
    let held = world.node(&a).held(&channel);
    assert_eq!(held, 7);
    for peer in [&a, &b] {
        world.node(peer).tick(NOW);
    }
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held);

    // A member that keeps asking is answered once per interval.
    world
        .node(&b)
        .request_keys(&bob, &channel, None, NOW)
        .unwrap();
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held + 1);
    world
        .node(&b)
        .request_keys(&bob, &channel, None, NOW)
        .unwrap();
    world.run();
    world.node(&a).tick(NOW + 120_000);
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held + 2);

    // An outsider cannot ask.
    let (c, carol) = world.add("carol");
    world.node(&c).join(&channel);
    world.settle();
    assert!(
        world
            .node(&c)
            .request_keys(&carol, &channel, None, NOW)
            .is_err()
    );
}

#[test]
fn backup_admin_rekeys_at_the_end_of_the_grace_period() {
    const GRACE_MS: u64 = 5_000;

    let mut world = World::new(19);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, alice), (_, bob), (c, carol)] = parties.as_slice() else {
        unreachable!("three participants");
    };
    world.grant(a, alice, &channel, bob, Role::Admin, HistoryAccess::Full);
    world.settle();

    let (backup_peer, backup) = if alice < bob {
        &parties[1]
    } else {
        &parties[0]
    };
    world.node(backup_peer).take_stored();

    // Deliver the leave only to the backup so the primary cannot rekey.
    let key = world.fresh();
    let left = world.node(c).leave(carol, &channel, key, NOW).unwrap();
    let leave = world.node(c).export(&channel, &left).unwrap();
    world.inject(c, backup_peer, &Wire::Envelopes(vec![leave.clone()]));
    let stored = world.node(backup_peer).take_stored();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].envelope(), Some(&leave));

    let key = world.fresh();
    let node = world.node(backup_peer);
    let deadline = NOW + GRACE_MS;
    node.tick(deadline - 1);
    assert!(node.take_stored().is_empty());
    assert_eq!(
        node.send(
            backup,
            &channel,
            Content::text("before"),
            None,
            key,
            deadline - 1
        ),
        Err(Error::NoKey)
    );

    node.tick(deadline);
    let stored = node.take_stored();
    let [
        Stored::TimedEnvelope {
            signed: rekey,
            arrived_ms,
        },
    ] = &stored[..]
    else {
        panic!("expected one rekey, got {stored:?}");
    };
    assert_eq!(*arrived_ms, deadline);
    let rekey = Envelope::open(rekey, &Registry::default())
        .unwrap()
        .envelope;
    assert_eq!(&rekey.author, backup);
    assert_eq!(rekey.timestamp_ms, deadline);
    assert!(matches!(rekey.body, Body::Acl(AclOp::Rekey(keys)) if keys.fresh));
    node.send(
        backup,
        &channel,
        Content::text("after"),
        None,
        key,
        deadline,
    )
    .unwrap();
    assert_eq!(world.chats(backup_peer, backup, &channel), ["after"]);
}
