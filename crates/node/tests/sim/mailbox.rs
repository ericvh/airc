use super::*;
use airc_node::Subscription;

fn mailbox(name: &str) -> (PeerId, Node) {
    mailbox_with_registry(name, Registry::default())
}

pub(super) fn mailbox_with_registry(name: &str, registry: Registry) -> (PeerId, Node) {
    let peer = PeerId(name.as_bytes().to_vec());
    let node = Node::new_mailbox(
        registry,
        peer.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(name.as_bytes())),
    );
    (peer, node)
}

#[test]
fn channel_authorization_identifies_a_mailbox_before_a_compatible_sync() {
    let mut world = World::new(626);
    let (a, alice) = world.add("alice");
    let (m, _) = mailbox("mailbox");
    let channel = world
        .node(&a)
        .create_channel(&alice, "offline", &[], idem(1), NOW)
        .unwrap();
    let frame = airc_net::Datagram {
        from: m.clone(),
        to: a.clone(),
        bytes: vec![airc_proto::WIRE_VERSION + 1, 0].into(),
    };
    world.node(&a).handle(&frame, NOW);
    assert_eq!(world.node(&a).version_observations().count(), 0);
    world
        .node(&a)
        .set_mailbox(&alice, &channel, &m, true, idem(2), NOW)
        .unwrap();
    world.node(&a).handle(&frame, NOW);
    let (peer, _, observation) = world.node(&a).version_observations().next().unwrap();
    assert_eq!(peer, &m);
    assert_eq!(observation.version, airc_proto::WIRE_VERSION + 1);
}

#[test]
fn a_mailbox_forwards_ciphertext_between_non_overlapping_members() {
    mailbox_exchange(World::new(626));
}

#[test]
fn a_mailbox_delivers_hybrid_group_epochs_between_offline_members() {
    mailbox_exchange(World::hybrid(626));
}

fn mailbox_exchange(mut world: World) {
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let mut offline_bob = world.nodes.remove(&b).unwrap();
    let (m, node) = mailbox_with_registry("mailbox", world.registry.clone());
    world.nodes.insert(m.clone(), node);
    let (stranger, node) = mailbox_with_registry("stranger", world.registry.clone());
    world.nodes.insert(stranger.clone(), node);

    let channel = world
        .node(&a)
        .create_channel(&alice, "offline", &[], idem(1), NOW)
        .unwrap();
    assert_eq!(channel.suite(), world.suite);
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
            SubchannelDraft {
                parent: None,
                name: "ops".into(),
                description: String::new(),
            },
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
    assert!(
        Envelope::open(&signed, &world.registry)
            .unwrap()
            .envelope
            .body
            .sealed()
            .is_some()
    );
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

    world.inject(
        &stranger,
        &m,
        &Wire::Sync {
            bindings: Vec::new(),
            summaries: Vec::new(),
            reply: false,
        },
    );
    assert!(world.node(&m).take_outbox().iter().all(|packet| {
        Wire::from_bytes(&packet.bytes)
            .unwrap()
            .sync_parts()
            .is_some_and(|sync| sync.channels.is_empty())
    }));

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

    let offline_mailbox = world.nodes.remove(&m).unwrap();
    let removal = world
        .node(&a)
        .set_mailbox(&alice, &channel, &m, false, idem(6), NOW)
        .unwrap();
    let revoked = world.say(&a, &alice, &channel, "after mailbox removal");
    world.run();
    world.nodes.insert(m.clone(), offline_mailbox);
    world.settle();
    assert!(world.node(&m).export(&channel, &removal).is_some());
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
            MemberAdmission {
                subject: &bob,
                kem_key: &bob_kem,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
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

    // The established floor protects the response budget even without the original cutoff request.
    world.node(&b).sync(&a, NOW).unwrap();
    let requests = world.node(&b).take_outbox();
    let mut batches = Vec::new();
    for packet in requests {
        if let Wire::NamedSync {
            bindings,
            mut summaries,
            ..
        } = Wire::from_bytes(&packet.bytes).unwrap()
            && let Some(summary) = summaries.first_mut()
        {
            assert_eq!(summary.retain_from_ms, Some(recent));
            summary.retain_since_ms = None;
            summary.have.clear();
            world.inject(
                &b,
                &a,
                &Wire::NamedSync {
                    bindings,
                    summaries,
                    reply: true,
                },
            );
            batches.extend(world.node(&a).take_outbox());
        }
    }
    let sent: Vec<_> = batches
        .into_iter()
        .flat_map(|packet| match Wire::from_bytes(&packet.bytes).unwrap() {
            Wire::Envelopes(items) => items,
            _ => Vec::new(),
        })
        .map(|signed| Envelope::open(&signed, &Registry::default()).unwrap().id)
        .collect();
    assert!(sent.contains(&new));
    assert!(!sent.contains(&old));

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

#[test]
fn sync_proves_a_fork_after_more_than_one_transfer_batch_of_shared_history() {
    let mut world = World::new(628);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    for _ in 0..270 {
        world.say(a, alice, &channel, "shared");
    }
    world.settle();
    assert_eq!(world.chats(b, bob, &channel).len(), 270);
    let snapshot = world.node(a).checkpoint().unwrap();
    let mut alternate = Node::new(
        Registry::default(),
        PeerId(b"alternate".to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"alternate")),
    );
    alternate
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    alternate.restore_checkpoint(&snapshot).unwrap();
    let first = world.say(a, alice, &channel, "original branch");
    world.node(a).take_outbox();
    let second = alternate
        .send(
            alice,
            &channel,
            Content::text("alternate branch"),
            None,
            idem(15),
            NOW,
        )
        .unwrap();
    let signed = alternate.export(&channel, &second).unwrap();
    world.inject(a, b, &Wire::Envelopes(vec![signed]));
    assert!(world.valid(b, &channel).contains(&second));
    assert!(world.valid(a, &channel).contains(&first));
    world.settle();
    assert!(world.node(a).forked(&channel).contains(alice));
    assert!(world.node(b).forked(&channel).contains(alice));
    assert_eq!(world.valid(a, &channel), world.valid(b, &channel));
}
