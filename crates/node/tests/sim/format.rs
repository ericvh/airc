use super::*;

#[test]
fn unaddressed_messages_leave_address_subscriptions_unchanged() {
    let mut world = World::new(202);
    let (channel, parties) = shared_channel(&mut world, &["sender", "waiting", "other"]);
    let [(a, sender), (b, waiting), (c, _other)] = parties.as_slice() else {
        unreachable!()
    };
    for (peer, _) in &parties {
        world.node(peer).take_addressed_changes();
    }
    for _ in 0..3 {
        world.say(a, sender, &channel, "unrelated");
    }
    world.settle();
    assert!(world.node(b).take_addressed_changes().is_empty());
    assert!(world.node(c).take_addressed_changes().is_empty());

    let retry = world.fresh();
    let mut content = Content::text("for the waiting member");
    content.mentions.push(Mention {
        target: MentionTarget::Identity(waiting.clone()),
        span: None,
    });
    let id = world
        .node(a)
        .send(sender, &channel, content, None, retry, NOW)
        .unwrap();
    world.settle();
    assert_eq!(
        world.node(b).take_addressed_changes(),
        [waiting.clone()].into()
    );
    assert!(world.node(c).take_addressed_changes().is_empty());
    let indexed = world
        .node(b)
        .read_addressed(waiting, &channel, 0, 1)
        .unwrap();
    assert_eq!(indexed[0].id, id);
    assert!(
        world
            .node(b)
            .read_addressed(waiting, &channel, indexed[0].position, 1)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn arrival_times_use_the_receiving_clock_and_survive_both_restore_paths() {
    let mut world = World::new(201);
    let (channel, parties) = shared_channel(&mut world, &["sender", "receiver"]);
    let [(a, sender), (b, receiver)] = parties.as_slice() else {
        unreachable!();
    };
    let sent_ms = NOW - 1_000;
    let key = world.fresh();
    let message = world
        .node(a)
        .send(sender, &channel, Content::text("timed"), None, key, sent_ms)
        .unwrap();
    world.settle();
    let times = |node: &mut Node, reader: &PublicKey| {
        let item = node
            .read(reader, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .find(|item| item.id == message)
            .unwrap();
        (item.envelope.timestamp_ms, item.arrived_ms)
    };
    assert_eq!(times(world.node(a), sender), (sent_ms, Some(sent_ms)));
    assert_eq!(times(world.node(b), receiver), (sent_ms, Some(NOW)));

    let checkpoint = world.node(b).checkpoint().unwrap();
    let tail = world.node(b).take_stored();
    let (checkpoint_peer, _) = world.add_device("checkpoint", "receiver");
    let restarted = world.node(&checkpoint_peer);
    restarted.restore_checkpoint(&checkpoint).unwrap();
    restarted.restored();
    assert_eq!(times(restarted, receiver), (sent_ms, Some(NOW)));

    for (device, legacy) in [("timed tail", false), ("legacy tail", true)] {
        let (tail_peer, _) = world.add_device(device, "receiver");
        let restarted = world.node(&tail_peer);
        for record in tail.iter().cloned() {
            restarted
                .restore(match record {
                    Stored::TimedEnvelope { signed, .. } if legacy => Stored::Envelope(signed),
                    record => record,
                })
                .unwrap();
        }
        restarted.restored();
        assert_eq!(
            times(restarted, receiver),
            (sent_ms, (!legacy).then_some(NOW))
        );
    }
}
