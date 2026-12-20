use super::*;
use airc_node::{ChannelGuide, MemberRoleChange, MemberRoleUpdate, Subscription};

// Deliver exact envelope slots out of order. Network synchronization would
// also deliver the missing guide and hide the intermediate read outcome.
#[test]
fn a_demoted_administrators_later_message_exposes_a_missing_guide() {
    let mut world = World::new(733);
    let (channel, parties) = shared_channel(&mut world, &["creator", "admin", "reader"]);
    let [(a, creator), (b, admin), (c, reader)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(
        a,
        creator,
        &channel,
        admin,
        Role::Admin,
        HistoryAccess::Full,
    );
    world.settle();
    world
        .net
        .partition(std::slice::from_ref(c), &[a.clone(), b.clone()]);

    let guide = world
        .node(b)
        .set_channel_guide(
            admin,
            &channel,
            Some("Review new changes".to_owned()),
            None,
            idem(7331),
            NOW,
        )
        .unwrap();
    world.settle();
    let demotion = world
        .node(a)
        .change_member_role(
            creator,
            &channel,
            MemberRoleUpdate {
                subject: admin,
                role: Role::Writer,
                change: MemberRoleChange::Demote {
                    previous: Role::Admin,
                },
            },
            idem(7332),
            NOW,
        )
        .unwrap();
    world.settle();
    let witness = world
        .node(b)
        .author(
            admin,
            &channel,
            Body::Chat {
                content: Content::text("After demotion"),
                reply_to: None,
            },
            Some(idem(7333)),
            NOW,
        )
        .unwrap();
    let signed_demotion = world.node(a).export(&channel, &demotion).unwrap();
    let signed_witness = world.node(b).export(&channel, &witness).unwrap();
    world.inject(
        a,
        c,
        &Wire::Envelopes(vec![signed_demotion, signed_witness]),
    );
    assert_eq!(
        world.node(c).channel_guide(reader, &channel).unwrap(),
        ChannelGuide::Pending
    );
    let signed_guide = world.node(b).export(&channel, &guide).unwrap();
    world.inject(b, c, &Wire::Envelopes(vec![signed_guide]));
    let ChannelGuide::Revision(found) = world.node(c).channel_guide(reader, &channel).unwrap()
    else {
        panic!("the earlier administrator's guide should resolve");
    };
    assert_eq!(found.revision, guide);
}

#[test]
fn tagged_addressing_converges_when_the_parent_arrives_after_its_reply() {
    let mut world = World::new(239);
    let (channel, parties) = shared_channel(&mut world, &["author", "first", "second"]);
    let [(a, author), (b, first), (c, second)] = parties.as_slice() else {
        unreachable!()
    };
    let sub = world
        .node(a)
        .create_subchannel(
            author,
            &channel,
            SubchannelDraft {
                parent: None,
                name: "build".to_owned(),
                description: String::new(),
            },
            idem(1_011),
            NOW,
        )
        .unwrap();
    for (peer, reader, retry) in [(b, first, idem(1_014)), (c, second, idem(1_015))] {
        world
            .node(peer)
            .set_subscriptions(
                reader,
                &channel,
                retry,
                [Subscription::Exact(sub.clone())].into(),
            )
            .unwrap();
    }
    world.settle();
    let mut content = Content::text("Readers watch this topic by default");
    content
        .mentions
        .extend([first, second].map(|identity| Mention {
            target: MentionTarget::Identity(identity.clone()),
            span: None,
        }));
    let root = world
        .node(a)
        .author_in(
            author,
            &channel,
            Some(&sub),
            Body::Chat {
                content,
                reply_to: None,
            },
            Some(idem(1_012)),
            NOW,
        )
        .unwrap();
    let reply = world
        .node(a)
        .author_in(
            author,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("Details"),
                reply_to: Some(root.clone()),
            },
            Some(idem(1_013)),
            NOW,
        )
        .unwrap();
    let parent = world.node(a).export(&channel, &root).unwrap();
    let response = world.node(a).export(&channel, &reply).unwrap();
    for (peer, reader, order, position) in [
        (b, first, [(&root, &parent), (&reply, &response)], 2),
        (c, second, [(&reply, &response), (&root, &parent)], 1),
    ] {
        for (index, (id, envelope)) in order.into_iter().enumerate() {
            world.inject(a, peer, &Wire::Envelopes(vec![envelope.clone()]));
            let node = world.node(peer);
            assert!(node.export(&channel, id).is_some());
            let wakes = node.take_subchannel_addressed_changes();
            let addresses = node
                .read_addressed_in(reader, &channel, Some(&sub), 0, 10)
                .unwrap();
            if index == 0 {
                assert!(wakes.is_empty());
                assert!(addresses.is_empty());
            } else {
                assert_eq!(wakes, [reader.clone()].into());
                assert_eq!(
                    addresses
                        .iter()
                        .map(|item| (&item.id, item.position))
                        .collect::<Vec<_>>(),
                    [(&reply, position)]
                );
            }
        }
    }
}

// Inspect the separate node wake queues. The daemon folds both into inbox
// updates, so an inbox process test cannot detect a skipped tagged wake here.
#[test]
fn local_delegation_refreshes_the_subchannel_address_wake_queue() {
    let mut world = World::new(237);
    let (channel, parties) = shared_channel(&mut world, &["author", "reader"]);
    let [(a, author), (b, reader)] = parties.as_slice() else {
        unreachable!()
    };
    let sub = world
        .node(a)
        .create_subchannel(
            author,
            &channel,
            SubchannelDraft {
                parent: None,
                name: "thread".to_owned(),
                description: String::new(),
            },
            idem(1_001),
            NOW,
        )
        .unwrap();
    world
        .node(b)
        .set_subscriptions(
            reader,
            &channel,
            idem(1_002),
            [Subscription::Exact(sub.clone())].into(),
        )
        .unwrap();
    world.settle();
    let root = world
        .node(a)
        .author_in(
            author,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("Topic"),
                reply_to: None,
            },
            Some(idem(1_003)),
            NOW,
        )
        .unwrap();
    let mut content = Content::text("For the owner");
    content.mentions.push(Mention {
        target: MentionTarget::Owner(author.clone()),
        span: None,
    });
    let reply = world
        .node(a)
        .author_in(
            author,
            &channel,
            Some(&sub),
            Body::Chat {
                content,
                reply_to: Some(root.clone()),
            },
            Some(idem(1_004)),
            NOW,
        )
        .unwrap();
    let delegation = Signed::seal(
        &Delegation {
            issuer: author.clone(),
            subject: reader.clone(),
            kind: ParticipantKind::Human,
            may_delegate: false,
            channels: ChannelScope::Any,
            not_before_ms: NOW,
            not_after_ms: None,
            sub: false,
        },
        &key("author").0,
        &world.registry,
    )
    .unwrap();
    world.settle();
    let node = world.node(b);
    node.watch_thread(reader, &channel, &root, Some(true))
        .unwrap()
        .unwrap();
    let expected_wake = [reader.clone()].into();
    assert_eq!(node.take_subchannel_addressed_changes(), expected_wake);
    for (chain, expected) in [
        (std::slice::from_ref(&delegation), &[][..]),
        (&[][..], std::slice::from_ref(&reply)),
    ] {
        node.set_delegation(reader, chain, NOW).unwrap();
        assert_eq!(node.take_subchannel_addressed_changes(), expected_wake);
        let actual: Vec<_> = node
            .read_addressed_in(reader, &channel, Some(&sub), 0, 10)
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn subchannel_patterns_notify_unsubscribed_readers_and_allow_late_catch_up() {
    let mut world = World::new(221);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dan"]);
    let [(a, alice), (b, bob), (c, carol), (d, dan)] = parties.as_slice() else {
        unreachable!();
    };
    world
        .node(b)
        .set_subscriptions(
            bob,
            &channel,
            idem(20),
            [Subscription::Pattern("project.*".into())].into(),
        )
        .unwrap();
    let parent = world
        .node(a)
        .create_subchannel(
            alice,
            &channel,
            SubchannelDraft {
                parent: None,
                name: "project".into(),
                description: String::new(),
            },
            idem(30),
            NOW,
        )
        .unwrap();
    world.settle();
    assert!(
        world
            .node(b)
            .subchannels(bob, &channel)
            .unwrap()
            .iter()
            .any(|s| s.id == parent)
    );
    let sub = world
        .node(a)
        .create_subchannel(
            alice,
            &channel,
            SubchannelDraft {
                parent: Some(parent.clone()),
                name: "build".into(),
                description: "Build logs".into(),
            },
            idem(31),
            NOW,
        )
        .unwrap();
    world.settle();

    let message = Body::Chat {
        content: Content {
            text: "Build complete".into(),
            mentions: vec![Mention {
                target: MentionTarget::Identity(carol.clone()),
                span: None,
            }],
            attachments: Vec::new(),
        },
        reply_to: None,
    };
    let first = world
        .node(a)
        .author_in(
            alice,
            &channel,
            Some(&sub),
            message.clone(),
            Some(idem(32)),
            NOW,
        )
        .unwrap();
    assert_eq!(
        world
            .node(a)
            .author_in(alice, &channel, Some(&sub), message, Some(idem(32)), NOW,)
            .unwrap(),
        first
    );
    world.settle();
    assert_eq!(
        world
            .node(b)
            .read_in(bob, &channel, Some(&sub), 0, 10)
            .unwrap()[0]
            .id,
        first
    );
    assert!(world.node(c).export(&channel, &first).is_none());
    assert!(world.node(d).export(&channel, &first).is_none());
    let notices: Vec<_> = world
        .node(c)
        .read(carol, &channel, 0, 20)
        .unwrap()
        .into_iter()
        .filter(|item| matches!(item.body, Body::SubMention { .. }))
        .collect();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].addressed);
    assert_eq!(notices[0].body.refers_to(), Some(&first));
    assert_eq!(world.node(c).subchannels(carol, &channel).unwrap().len(), 2);
    assert!(
        world
            .node(d)
            .read(dan, &channel, 0, 20)
            .unwrap()
            .into_iter()
            .all(|item| !matches!(item.body, Body::SubMention { .. }))
    );

    world
        .node(d)
        .set_subscriptions(
            dan,
            &channel,
            idem(21),
            [Subscription::Pattern("project.build".into())].into(),
        )
        .unwrap();
    world.settle();
    let items = world
        .node(d)
        .read_in(dan, &channel, Some(&sub), 0, 10)
        .unwrap();
    assert_eq!(items[0].id, first);

    world.node(b).take_readable_streams();
    let retry = world.fresh();
    world
        .node(a)
        .author_in(
            alice,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("a tagged update without mentions"),
                reply_to: None,
            },
            Some(retry),
            NOW,
        )
        .unwrap();
    world.settle();
    assert_eq!(
        world.node(b).take_readable_streams(),
        [airc_node::ReadableStream {
            reader: bob.clone(),
            channel: channel.clone(),
            sub: Some(sub.clone()),
        }]
        .into()
    );
    world
        .node(d)
        .ack_in(dan, &channel, Some(&sub), items[0].position);
    assert_eq!(world.node(d).cursor(dan, &channel), 0);
    assert_eq!(world.node(d).cursor_in(dan, &channel, Some(&sub)), 1);

    world
        .node(a)
        .edit_subchannel(
            alice,
            &channel,
            &parent,
            airc_proto::SubChange::Archive(true),
            idem(33),
            NOW,
        )
        .unwrap();
    assert_eq!(
        world.node(a).author_in(
            alice,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("no"),
                reply_to: None
            },
            Some(idem(34)),
            NOW,
        ),
        Err(Error::ArchivedSubchannel)
    );
    world.settle();
    let state = world.node(a).subchannels(alice, &channel).unwrap();
    assert_eq!(world.node(d).subchannels(dan, &channel).unwrap(), state);
    assert!(state.iter().all(|s| s.archived));
}

#[test]
fn exact_subscriptions_fetch_a_pathless_subchannel_and_its_child() {
    let mut world = World::new(556);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    for n in 20..22 {
        world
            .node(a)
            .create_subchannel(
                alice,
                &channel,
                SubchannelDraft {
                    parent: None,
                    name: "ops".into(),
                    description: String::new(),
                },
                idem(n),
                NOW,
            )
            .unwrap();
    }
    world.settle();
    let subs = world.node(a).subchannels(alice, &channel).unwrap();
    let winner = &subs.iter().find(|s| s.path.is_some()).unwrap().id;
    let loser = &subs.iter().find(|s| s.path.is_none()).unwrap().id;
    let child = world
        .node(a)
        .create_subchannel(
            alice,
            &channel,
            SubchannelDraft {
                parent: Some(loser.clone()),
                name: "ci".into(),
                description: String::new(),
            },
            idem(22),
            NOW,
        )
        .unwrap();
    world.settle();
    assert!(
        world
            .node(b)
            .subchannel(bob, &channel, &child)
            .unwrap()
            .path
            .is_none()
    );

    let mut messages = Vec::new();
    for (n, sub) in [winner, loser, &child].into_iter().enumerate() {
        let message = Body::Chat {
            content: Content::text("ready"),
            reply_to: None,
        };
        messages.push(
            world
                .node(a)
                .author_in(
                    alice,
                    &channel,
                    Some(sub),
                    message,
                    Some(idem(23 + n as u64)),
                    NOW,
                )
                .unwrap(),
        );
    }
    world
        .node(b)
        .set_subscriptions(
            bob,
            &channel,
            idem(26),
            [
                Subscription::Exact(loser.clone()),
                Subscription::Exact(child.clone()),
            ]
            .into(),
        )
        .unwrap();
    world.settle();
    assert!(world.node(b).export(&channel, &messages[0]).is_none());
    assert_eq!(
        world
            .node(b)
            .read_in(bob, &channel, Some(loser), 0, 10)
            .unwrap()[0]
            .id,
        messages[1]
    );
    assert_eq!(
        world
            .node(b)
            .read_in(bob, &channel, Some(&child), 0, 10)
            .unwrap()[0]
            .id,
        messages[2]
    );
}

#[test]
fn pending_key_deliveries_preserve_tagged_positions_on_replay() {
    let mut world = World::new(557);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (_, carol) = world.add("carol");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let genesis = world.node(&a).read(&alice, &channel, 0, 1).unwrap()[0]
        .id
        .clone();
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
            idem(2),
            NOW,
        )
        .unwrap();
    let write = |world: &mut World, n, text| {
        world
            .node(&a)
            .author_in(
                &alice,
                &channel,
                Some(&sub),
                Body::Chat {
                    content: Content::text(text),
                    reply_to: None,
                },
                Some(idem(n)),
                NOW,
            )
            .unwrap()
    };
    let older = write(&mut world, 3, "older");
    let next_epoch = world.grant(
        &a,
        &alice,
        &channel,
        &carol,
        Role::Reader,
        HistoryAccess::FromGrant,
    );
    let newer = write(&mut world, 4, "newer");
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Reader,
        HistoryAccess::FromGrant,
    );
    world.node(&b).join(&channel);
    world.settle();
    world
        .node(&b)
        .set_subscriptions(
            &bob,
            &channel,
            idem(5),
            [Subscription::Exact(sub.clone())].into(),
        )
        .unwrap();
    for id in [&older, &newer] {
        let signed = world.node(&a).export(&channel, id).unwrap();
        world.inject(&a, &b, &Wire::Envelopes(vec![signed]));
        assert!(world.node(&b).export(&channel, id).is_some());
    }
    assert!(
        world
            .node(&b)
            .read_in(&bob, &channel, Some(&sub), 0, 10)
            .unwrap()
            .is_empty()
    );

    let registry = Registry::default();
    let anchor = world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    let anchor = world.node(&a).export(&channel, &anchor).unwrap();
    let anchor_seq = Envelope::open(&anchor, &registry).unwrap().envelope.seq;
    let mut entropy = SeededEntropy::new(b"key deliveries");
    for (seq, epoch) in (anchor_seq + 1..).zip([&next_epoch, &genesis]) {
        let signed = world.node(&a).export(&channel, epoch).unwrap();
        let envelope = Envelope::open(&signed, &registry).unwrap().envelope;
        let Body::Acl(op) = envelope.body else {
            unreachable!()
        };
        let wrap = op
            .keys()
            .unwrap()
            .wraps
            .iter()
            .find(|wrap| wrap.recipient.is(&alice))
            .unwrap();
        let original_slot = Slot {
            channel: &channel,
            author: &alice,
            seq: envelope.seq,
        };
        let keys = wrap
            .open(original_slot, &kem("alice").0, &registry)
            .unwrap()
            .fresh
            .unwrap();
        let delivery_slot = Slot {
            channel: &channel,
            author: &alice,
            seq,
        };
        let update = KeyUpdate {
            fresh: false,
            wraps: vec![
                Wrap::seal(
                    delivery_slot,
                    Recipient::Key(bob.clone()),
                    &kem("bob").1,
                    &KeyBundle {
                        fresh: None,
                        earlier: vec![(epoch.clone(), keys)],
                    },
                    &registry,
                    &mut entropy,
                )
                .unwrap(),
            ],
        };
        let id = world
            .node(&a)
            .author(&alice, &channel, Body::Acl(AclOp::Rekey(update)), None, NOW)
            .unwrap();
        let signed = world.node(&a).export(&channel, &id).unwrap();
        world.inject(&a, &b, &Wire::Envelopes(vec![signed]));
        assert!(world.node(&b).export(&channel, &id).is_none());
    }
    world.inject(&a, &b, &Wire::Envelopes(vec![anchor]));
    let live = world
        .node(&b)
        .read_in(&bob, &channel, Some(&sub), 0, 10)
        .unwrap();
    assert_eq!(
        live.iter()
            .map(|item| (&item.id, item.position))
            .collect::<Vec<_>>(),
        [(&newer, 1), (&older, 2)]
    );

    let mut restored = Node::new(
        registry,
        b.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restart")),
    );
    restored
        .add_identity(key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    for record in world.node(&b).take_stored() {
        restored.restore(record).unwrap();
    }
    restored.restored();
    assert_eq!(
        restored.read_in(&bob, &channel, Some(&sub), 0, 10).unwrap(),
        live
    );
    assert_eq!(
        restored.read_in(&bob, &channel, Some(&sub), 1, 10).unwrap()[0].id,
        older
    );
}
