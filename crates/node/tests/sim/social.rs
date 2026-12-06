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
            NOW,
        )
        .unwrap();
    for (number, active) in [(753, true), (754, false), (755, true)] {
        world
            .node(a)
            .react(
                author,
                &channel,
                root.clone(),
                "👍".into(),
                active,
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
            root.clone(),
            "👍".into(),
            true,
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
            root.participants.iter().cloned().collect::<BTreeSet<_>>(),
            emoji.count,
            emoji.mine,
        )
    };
    let original = summarize(world.node(a));
    assert_eq!(
        original,
        (2, [author.clone(), reviewer.clone()].into(), 2, true)
    );

    let (copy, _) = world.add_device("restored-author", "author");
    let restored = world.node(&copy);
    for stored in prefix.into_iter().chain(tail.into_iter().rev()) {
        restored.restore(stored);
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
            .map(|item| (item.envelope.author, item.body))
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
        restored.restore(stored);
    }
    restored.restored();
    assert_eq!(summarize(restored, author), original);
}

#[test]
fn an_identity_s_own_entries_are_never_unread_to_it() {
    let mut world = World::new(723);
    let (channel, parties) = shared_channel(&mut world, &["author", "reviewer"]);
    let [(a, author), (b, reviewer)] = parties.as_slice() else {
        unreachable!();
    };
    world.settle();
    let mine = |world: &mut World| world.node(a).unread(author, &channel);
    let before = mine(&mut world);
    world.say(a, author, &channel, "Mine");
    world.settle();
    assert_eq!(mine(&mut world), before, "own messages add nothing");
    world.say(b, reviewer, &channel, "Theirs");
    world.settle();
    assert_eq!(mine(&mut world), before + 1);
    let position = world
        .node(a)
        .read(author, &channel, 0, usize::MAX)
        .unwrap()
        .last()
        .unwrap()
        .position;
    world.node(a).ack(author, &channel, position);
    assert_eq!(mine(&mut world), 0);
    // The reviewer counts the author's message and not its own.
    assert!(world.node(b).unread(reviewer, &channel) >= 1);
}
