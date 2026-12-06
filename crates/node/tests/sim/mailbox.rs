use super::*;
use airc_node::Subscription;

fn mailbox(name: &str) -> (PeerId, Node) {
    let peer = PeerId(name.as_bytes().to_vec());
    let node = Node::new_mailbox(
        Registry::default(),
        peer.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(name.as_bytes())),
    );
    (peer, node)
}

#[test]
fn a_mailbox_forwards_ciphertext_between_non_overlapping_members() {
    let mut world = World::new(626);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let mut offline_bob = world.nodes.remove(&b).unwrap();
    let (m, node) = mailbox("mailbox");
    world.nodes.insert(m.clone(), node);
    let (stranger, node) = mailbox("stranger");
    world.nodes.insert(stranger.clone(), node);

    let channel = world
        .node(&a)
        .create_channel(&alice, "offline", &[], idem(1), NOW)
        .unwrap();
    offline_bob.join(&channel);
    world.node(&m).join(&channel);
    world.node(&stranger).join(&channel);
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );
    world
        .node(&a)
        .set_mailbox(&alice, &channel, &m, true, idem(2), NOW)
        .unwrap();
    let sub = world
        .node(&a)
        .create_subchannel(
            &alice,
            &channel,
            None,
            "ops".into(),
            String::new(),
            idem(3),
            NOW,
        )
        .unwrap();
    let first = world
        .node(&a)
        .author_in(
            &alice,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("from offline Alice"),
                reply_to: None,
            },
            Some(idem(4)),
            NOW,
        )
        .unwrap();
    world.settle();
    let signed = world.node(&m).export(&channel, &first).unwrap();
    assert!(matches!(
        Envelope::open(&signed, &Registry::default())
            .unwrap()
            .envelope
            .body,
        Body::Sealed(_)
    ));
    assert!(world.node(&stranger).export(&channel, &first).is_none());
    assert_eq!(
        world.node(&m).read(&alice, &channel, 0, 100),
        Err(Error::UnknownIdentity),
    );
    assert!(
        world
            .node(&m)
            .add_identity(key("alice").0, kem("alice").0, &[], NOW)
            .is_err()
    );

    let offline_alice = world.nodes.remove(&a).unwrap();
    offline_bob
        .set_subscriptions(
            &bob,
            &channel,
            idem(5),
            [Subscription::Exact(sub.clone())].into(),
        )
        .unwrap();
    world.nodes.insert(b.clone(), offline_bob);
    world.settle();
    assert_eq!(
        world
            .node(&b)
            .read_in(&bob, &channel, Some(&sub), 0, 10)
            .unwrap()[0]
            .id,
        first
    );

    let second = world.say(&b, &bob, &channel, "from offline Bob");
    world.settle();
    assert!(world.node(&m).export(&channel, &second).is_some());
    world.nodes.remove(&b).unwrap();
    world.nodes.insert(a.clone(), offline_alice);
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["from offline Bob"]);

    world
        .node(&a)
        .set_mailbox(&alice, &channel, &m, false, idem(6), NOW)
        .unwrap();
    let revoked = world.say(&a, &alice, &channel, "after mailbox removal");
    world.settle();
    assert!(world.node(&m).export(&channel, &revoked).is_none());
}

#[test]
fn history_cutoff_omits_old_epochs_but_can_fetch_a_single_older_entry() {
    let mut world = World::new(627);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let early = 1_000;
    let recent = early + 21 * 24 * 60 * 60 * 1_000;
    let channel = world
        .node(&a)
        .create_channel(&alice, "weeks", &[], idem(1), early)
        .unwrap();
    let old = world
        .node(&a)
        .send(
            &alice,
            &channel,
            Content::text("three weeks ago"),
            None,
            idem(2),
            early + 1,
        )
        .unwrap();

    let before_join = world
        .node(&b)
        .set_retention(&channel, Some(recent + 1), idem(3))
        .unwrap();
    assert_eq!(before_join.epoch_ms, None);
    let bob_kem = kem("bob").1;
    world
        .node(&a)
        .grant(
            &alice,
            &channel,
            &bob,
            &bob_kem,
            &[],
            Role::Writer,
            HistoryAccess::Full,
            idem(4),
            recent,
        )
        .unwrap();
    let new = world
        .node(&a)
        .send(
            &alice,
            &channel,
            Content::text("today"),
            None,
            idem(5),
            recent + 2,
        )
        .unwrap();
    world.settle();
    assert_eq!(
        world.node(&b).retention(&channel).unwrap().epoch_ms,
        Some(recent)
    );
    assert!(world.node(&b).export(&channel, &new).is_some());
    assert!(world.node(&b).export(&channel, &old).is_none());
    let old_signed = world.node(&a).export(&channel, &old).unwrap();
    world.inject(&a, &b, &Wire::Envelopes(vec![old_signed]));
    assert!(world.node(&b).export(&channel, &old).is_none());

    world
        .node(&b)
        .fetch_history(&a, &channel, &old, NOW)
        .unwrap();
    world.run();
    let older = world
        .node(&b)
        .history_entry(&bob, &channel, &old, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(older.id, old);
    assert_eq!(older.position, 0);
    assert_eq!(older.body.content().unwrap().text, "three weeks ago");
    assert_eq!(world.chats(&b, &bob, &channel), ["today"]);
    assert!(world.node(&b).export(&channel, &old).is_none());

    world
        .node(&b)
        .set_retention(&channel, None, idem(6))
        .unwrap();
    world.settle();
    let held = world.node(&b).read(&bob, &channel, 0, 20).unwrap();
    let last = held.last().unwrap().position;
    assert_eq!(held.last().unwrap().id, old);
    world.node(&b).ack(&bob, &channel, last);
    world
        .node(&b)
        .set_retention(&channel, Some(recent), idem(7))
        .unwrap();
    let checkpoint = world.node(&b).checkpoint().unwrap();
    let mut restored = Node::new(
        Registry::default(),
        b.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restart")),
    );
    restored
        .add_identity(key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    restored.restore_checkpoint(&checkpoint).unwrap();
    assert_eq!(restored.cursor(&bob, &channel), last);
    assert_eq!(restored.retention(&channel).unwrap().epoch_ms, Some(recent));
    assert!(restored.export(&channel, &old).is_none());
    assert!(
        restored
            .history_entry(&bob, &channel, &old, NOW)
            .unwrap()
            .is_none()
    );
    assert!(
        restored
            .history_entry(&bob, &channel, &new, NOW)
            .unwrap()
            .is_some()
    );
    world.nodes.insert(b.clone(), restored);
    world
        .node(&b)
        .set_retention(&channel, None, idem(8))
        .unwrap();
    world.settle();
    let recovered = world.node(&b).read(&bob, &channel, 0, 20).unwrap();
    assert_eq!(recovered.last().unwrap().position, last);
    assert_eq!(recovered.last().unwrap().id, old);
}
