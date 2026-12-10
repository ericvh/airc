use super::*;

#[test]
fn reactions_and_reply_counts_agree_after_replaying_entries_in_reverse() {
    let mut world = World::new(721);
    let (channel, parties) = shared_channel(&mut world, &["author", "reviewer"]);
    let [(a, author), (b, reviewer)] = parties.as_slice() else {
        unreachable!();
    };
    let root = world
        .node(a)
        .send(
            author,
            &channel,
            Content::text("Root"),
            None,
            idem(750),
            NOW,
        )
        .unwrap();
    world.settle();
    let prefix = world.node(a).take_stored();
    let first = world
        .node(b)
        .send(
            reviewer,
            &channel,
            Content::text("First reply"),
            Some(root.clone()),
            idem(751),
            NOW,
        )
        .unwrap();
    world.settle();
    world
        .node(a)
        .send(
            author,
            &channel,
            Content::text("Second reply"),
            Some(first),
            idem(752),
            NOW + 1,
        )
        .unwrap();
    for (number, active) in [(753, true), (754, false), (755, true)] {
        world
            .node(a)
            .react(
                author,
                &channel,
                ReactionUpdate {
                    target: root.clone(),
                    emoji: "👍".into(),
                    active,
                },
                idem(number),
                NOW,
            )
            .unwrap();
    }
    world
        .node(b)
        .react(
            reviewer,
            &channel,
            ReactionUpdate {
                target: root.clone(),
                emoji: "👍".into(),
                active: true,
            },
            idem(756),
            NOW,
        )
        .unwrap();
    world.settle();
    let tail = world.node(a).take_stored();
    let summarize = |node: &mut Node| {
        let activity = node
            .activity(author, &channel, None, std::slice::from_ref(&root))
            .unwrap();
        let root = &activity[0];
        let emoji = &root.reactions[0];
        (
            root.replies,
            root.last_reply_ms,
            root.participants.iter().cloned().collect::<BTreeSet<_>>(),
            emoji.count,
            emoji.mine,
            emoji.reactors.iter().cloned().collect::<BTreeSet<_>>(),
        )
    };
    let original = summarize(world.node(a));
    assert_eq!(
        original,
        (
            2,
            Some(NOW + 1),
            [author.clone(), reviewer.clone()].into(),
            2,
            true,
            [author.clone(), reviewer.clone()].into(),
        )
    );

    let (copy, _) = world.add_device("restored-author", "author");
    let restored = world.node(&copy);
    for stored in prefix.into_iter().chain(tail.into_iter().rev()) {
        restored.restore(stored).unwrap();
    }
    restored.restored();
    assert_eq!(summarize(restored), original);
}

#[test]
fn the_latest_status_by_log_position_holds_whatever_the_arrival_order() {
    let mut world = World::new(722);
    let (channel, parties) = shared_channel(&mut world, &["author", "reviewer"]);
    let [(a, author), (b, reviewer)] = parties.as_slice() else {
        unreachable!();
    };
    let status = |emoji: Option<&str>, text: &str| {
        Body::Status(airc_proto::Status {
            emoji: emoji.map(str::to_owned),
            text: text.into(),
            until_ms: None,
        })
    };
    world.settle();
    let prefix = world.node(a).take_stored();
    for (number, body) in [
        (760, status(Some("🌴"), "On holiday")),
        (761, status(None, "")),
        (762, status(Some("🎧"), "Focusing")),
    ] {
        world
            .node(a)
            .author(author, &channel, body, Some(idem(number)), NOW)
            .unwrap();
    }
    world
        .node(b)
        .author(
            reviewer,
            &channel,
            status(None, "Reviewing"),
            Some(idem(763)),
            NOW,
        )
        .unwrap();
    world.settle();
    let tail = world.node(a).take_stored();
    let summarize = |node: &mut Node, me: &PublicKey| {
        node.statuses(me, &channel)
            .unwrap()
            .into_iter()
            .map(|item| (item.envelope.author.clone(), item.body))
            .collect::<BTreeMap<_, _>>()
    };
    let original = summarize(world.node(a), author);
    assert_eq!(
        original,
        [
            (author.clone(), status(Some("🎧"), "Focusing")),
            (reviewer.clone(), status(None, "Reviewing")),
        ]
        .into()
    );
    assert_eq!(summarize(world.node(b), reviewer), original);
    assert!(
        world
            .node(a)
            .read(author, &channel, 0, usize::MAX)
            .unwrap()
            .iter()
            .all(|item| !matches!(item.body, Body::Status(_))),
        "status entries stay out of ordinary reads"
    );

    let (copy, _) = world.add_device("restored-author", "author");
    let restored = world.node(&copy);
    for stored in prefix.into_iter().chain(tail.into_iter().rev()) {
        restored.restore(stored).unwrap();
    }
    restored.restored();
    assert_eq!(summarize(restored, author), original);
}

#[test]
fn a_forward_names_its_original_and_reveals_it_only_to_readers_of_its_channel() {
    let mut world = World::new(724);
    let (room, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!();
    };
    let secret = world
        .node(a)
        .create_channel(alice, "secret", &[], idem(770), NOW)
        .unwrap();
    let plan = world.say(a, alice, &secret, "the plan");
    let forward = |world: &mut World, message: &MsgId| {
        world.node(a).forward(
            alice,
            &room,
            None,
            ForwardMessage {
                source: &secret,
                message: message.clone(),
                comment: Content::text("fyi"),
            },
            idem(771),
            NOW,
        )
    };
    let sent = forward(&mut world, &plan).unwrap();
    // A retry with the same key writes once.
    assert_eq!(forward(&mut world, &plan).unwrap(), sent);
    world.settle();

    let received = world
        .node(b)
        .read(bob, &room, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|item| item.id == sent)
        .unwrap();
    assert_eq!(
        received.envelope.version,
        airc_proto::OPERATOR_ENVELOPE_VERSION
    );
    assert_eq!(
        received.body,
        Body::Forward {
            channel: secret.clone(),
            message: plan.clone(),
            content: Content::text("fyi"),
        }
    );
    // Bob holds the reference and nothing of the original.
    assert!(world.node(b).message_position(bob, &secret, &plan).is_err());
    assert!(
        world
            .node(a)
            .message_position(alice, &secret, &plan)
            .unwrap()
            .is_some()
    );

    // Only a message the forwarder can read is forwarded.
    let unknown = world.node(b).forward(
        bob,
        &room,
        None,
        ForwardMessage {
            source: &secret,
            message: plan,
            comment: Content::text(""),
        },
        idem(772),
        NOW,
    );
    assert!(unknown.is_err());
    let membership = world.node(a).read(alice, &room, 0, 1).unwrap().remove(0).id;
    assert!(matches!(
        world.node(a).forward(
            alice,
            &secret,
            None,
            ForwardMessage {
                source: &room,
                message: membership,
                comment: Content::text("")
            },
            idem(773),
            NOW
        ),
        Err(airc_node::Error::UnknownMessage)
    ));
}

#[test]
fn activity_keeps_only_task_updates_that_affect_a_readable_request() {
    let mut world = World::new(726);
    let (channel, parties) = shared_channel(&mut world, &["requester", "worker"]);
    let [(a, requester), (b, worker)] = parties.as_slice() else {
        unreachable!();
    };
    let mut content = Content::text("check the build");
    content.mentions.push(Mention {
        target: MentionTarget::Identity(worker.clone()),
        span: None,
    });
    let task = world
        .node(a)
        .author(
            requester,
            &channel,
            Body::Request {
                content,
                deadline_ms: None,
            },
            Some(idem(781)),
            NOW,
        )
        .unwrap();
    let chat = world.say(a, requester, &channel, "ordinary chat");
    world.settle();
    let incoming = world.node(b).activity_entries(worker, NOW).unwrap();
    assert!(
        incoming
            .iter()
            .any(|row| row.kind == airc_node::ActivityKind::Task && row.target == task)
    );

    for (index, body) in [
        Body::Cancel { task: task.clone() },
        Body::Progress {
            task: chat,
            content: Content::text("forged progress"),
        },
        Body::Progress {
            task: task.clone(),
            content: Content::text("valid progress"),
        },
        Body::Result {
            task: task.clone(),
            outcome: airc_proto::Outcome::Success,
            content: Content::text("valid result"),
        },
        Body::Progress {
            task,
            content: Content::text("late progress"),
        },
    ]
    .into_iter()
    .enumerate()
    {
        let offset = index as u64;
        world
            .node(b)
            .author(
                worker,
                &channel,
                body,
                Some(idem(782 + offset)),
                NOW + offset + 1,
            )
            .unwrap();
    }
    world.settle();
    let feed = world.node(a).activity_entries(requester, NOW + 10).unwrap();
    let previews: BTreeSet<_> = feed
        .iter()
        .map(|entry| match &entry.preview {
            ActivityPreview::Text(text) => text.as_str(),
            other => panic!("unexpected preview {other:?}"),
        })
        .collect();
    assert_eq!(previews, BTreeSet::from(["valid progress", "valid result"]));
    assert!(feed.windows(2).all(|pair| pair[0].order > pair[1].order));
}

#[test]
fn date_anchor_uses_author_time_then_position_and_excludes_thread_replies() {
    let mut world = World::new(727);
    let (channel, parties) = shared_channel(&mut world, &["reader"]);
    let (peer, reader) = &parties[0];
    let node = world.node(peer);
    let mut sent = Vec::new();
    for (index, at) in [NOW + 3_000, NOW + 1_000, NOW + 1_000]
        .into_iter()
        .enumerate()
    {
        sent.push(
            node.send(
                reader,
                &channel,
                Content::text("top-level"),
                None,
                idem(800 + index as u64),
                at,
            )
            .unwrap(),
        );
    }
    node.send(
        reader,
        &channel,
        Content::text("reply"),
        Some(sent[0].clone()),
        idem(804),
        NOW + 2_000,
    )
    .unwrap();
    let first = node
        .anchor_at(reader, &channel, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(first.position, 1);
    assert_eq!(
        node.anchor_at(reader, &channel, None, Some(NOW + 1_000))
            .unwrap()
            .unwrap()
            .id,
        sent[1]
    );
    assert_eq!(
        node.anchor_at(reader, &channel, None, Some(NOW + 2_000))
            .unwrap()
            .unwrap()
            .id,
        sent[0]
    );
    assert_eq!(
        node.anchor_at(reader, &channel, None, Some(NOW + 4_000))
            .unwrap()
            .unwrap()
            .id,
        sent[2]
    );
    assert_eq!(node.cursor_in(reader, &channel, None), 0);
}

#[test]
fn explicit_thread_watch_choices_update_activity_and_clear_to_default() {
    let mut world = World::new(3);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let [(a, alice), (b, bob), (c, carol)] = parties.as_slice() else {
        unreachable!()
    };
    let mut content = Content::text("topic");
    content.mentions.push(Mention {
        target: MentionTarget::Identity(bob.clone()),
        span: None,
    });
    let root = world
        .node(a)
        .send(alice, &channel, content, None, idem(100), NOW)
        .unwrap();
    world.settle();
    let reply = world
        .node(a)
        .send(
            alice,
            &channel,
            Content::text("reply"),
            Some(root.clone()),
            idem(101),
            NOW,
        )
        .unwrap();
    world.settle();
    let default = world
        .node(b)
        .thread_watch(bob, &channel, &root)
        .unwrap()
        .unwrap();
    assert_eq!((default.watched, default.choice), (true, None));

    world
        .node(c)
        .watch_thread(carol, &channel, &reply, Some(true))
        .unwrap()
        .unwrap();
    world
        .node(b)
        .watch_thread(bob, &channel, &root, Some(false))
        .unwrap()
        .unwrap();
    assert_eq!(
        world.node(b).thread_choices(bob, &channel),
        [(root.clone(), false)].into_iter().collect()
    );
    let messages = [root.clone(), reply];
    for (peer, reader, expected) in [(b, bob, false), (c, carol, true)] {
        let activity = world
            .node(peer)
            .activity(reader, &channel, None, &messages)
            .unwrap();
        assert_eq!(
            activity.iter().map(|item| item.watched).collect::<Vec<_>>(),
            [Some(expected); 2]
        );
    }

    let restored = world
        .node(b)
        .watch_thread(bob, &channel, &root, None)
        .unwrap()
        .unwrap();
    assert_eq!(restored, default);
    assert!(world.node(b).thread_choices(bob, &channel).is_empty());

    let aside = world.say(c, carol, &channel, "outside the thread");
    world.settle();
    let node = world.node(a);
    assert!(
        node.read(alice, &channel, 0, usize::MAX)
            .unwrap()
            .iter()
            .any(|item| item.id == aside && !item.addressed)
    );
    assert!(
        node.read_addressed(alice, &channel, 0, usize::MAX)
            .unwrap()
            .iter()
            .all(|item| item.id != aside)
    );
}
