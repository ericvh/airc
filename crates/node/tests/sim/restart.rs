//! Restart and journal replay in the simulated network.

use super::*;

#[test]
fn a_node_restored_from_its_stored_envelopes_reads_the_same() {
    let mut world = World::new(17);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&a, &alice, &channel, "one");
    world
        .node(&b)
        .dm(
            &bob,
            &alice,
            Some(&kem("alice").1),
            Content::text("psst"),
            idem(9),
            NOW,
        )
        .unwrap();
    world.settle();
    world.say(&b, &bob, &channel, "two");
    world.settle();
    let direct = ChannelId::direct(&alice, &bob, &Registry::default()).unwrap();

    let journal = world.node(&b).take_stored();
    assert!(world.node(&b).take_stored().is_empty());
    let mut restored = Node::new(
        Registry::default(),
        b.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored")),
    );
    restored
        .add_identity(key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    for signed in journal {
        restored.restore(signed).unwrap();
    }
    assert!(restored.take_outbox().is_empty() && restored.take_stored().is_empty());
    for id in [&channel, &direct] {
        assert_eq!(
            restored.read(&bob, id, 0, usize::MAX).unwrap(),
            world.node(&b).read(&bob, id, 0, usize::MAX).unwrap()
        );
    }
    // The restored node continues its own log where it stopped.
    let next = restored
        .send(&bob, &channel, Content::text("three"), None, idem(10), NOW)
        .unwrap();
    assert_eq!(restored.take_stored().len(), 1);
    world.nodes.insert(b.clone(), restored);
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["one", "two", "three"]);
    assert!(world.valid(&a, &channel).contains(&next));
}

#[test]
fn a_restored_node_still_knows_a_fork() {
    let mut world = World::new(20);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "mallory"]);
    let ((a, alice), (b, _), (m1, mallory)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let (m2, _) = world.add_device("mallory-2", "mallory");
    world.node(&m2).join(&channel);
    world.settle();
    let journal_before = world.node(&a).take_stored();
    world
        .net
        .partition(&[a.clone(), m1.clone()], &[b, m2.clone()]);
    world.say(&m1, &mallory, &channel, "to alice");
    world.say(&m2, &mallory, &channel, "to bob");
    world.settle();
    world.net.heal();
    world.settle();
    assert_eq!(
        world.node(&a).forked(&channel),
        BTreeSet::from([mallory.clone()])
    );

    let mut journal = journal_before;
    journal.extend(world.node(&a).take_stored());
    assert!(journal.iter().any(|s| matches!(s, Stored::Fork(..))));
    let mut restored = Node::new(
        Registry::default(),
        a.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored")),
    );
    restored
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    for stored in journal {
        restored.restore(stored).unwrap();
    }
    // Without contact with any peer.
    assert_eq!(restored.forked(&channel), BTreeSet::from([mallory]));
    assert_eq!(
        restored.valid_ids(&channel).unwrap(),
        world.node(&a).valid_ids(&channel).unwrap()
    );
    assert!(restored.take_stored().is_empty() && restored.take_outbox().is_empty());
    let chats: Vec<Body> = restored
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .map(|item| item.body)
        .filter(|body| matches!(body, Body::Chat { .. }))
        .collect();
    assert!(chats.is_empty());
}

#[test]
fn a_restart_writes_no_new_key_requests() {
    let mut world = World::new(22);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "one");
    let items = world
        .node(&a)
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap();
    let (genesis, head) = (items.first().unwrap(), items.last().unwrap());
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
                subject: bob,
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
    world.inject(&b, &a, &Wire::Envelopes(vec![grant]));
    world.node(&b).join(&channel);
    world.settle();
    let mut journal = world.node(&b).take_stored();
    let count = |journal: &[Stored]| {
        journal
            .iter()
            .filter_map(Stored::envelope)
            .filter(|envelope| {
                Envelope::open(envelope, &Registry::default())
                    .is_ok_and(|entry| matches!(entry.envelope.body, Body::KeyRequest { .. }))
            })
            .count()
    };
    let before = count(&journal);
    for restart in 0..3 {
        let mut restored = Node::new(
            Registry::default(),
            b.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(format!("r{restart}").as_bytes())),
        );
        restored
            .add_identity(key("bob").0, kem("bob").0, &[], NOW)
            .unwrap();
        for s in journal.clone() {
            restored.restore(s).unwrap();
        }
        restored.restored();
        restored.tick(NOW + 1000 * (restart + 1));
        journal.extend(restored.take_stored());
    }
    assert_eq!(count(&journal), before, "restart wrote new key requests");
}
