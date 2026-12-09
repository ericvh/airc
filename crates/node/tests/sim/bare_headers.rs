//! Headers held without their bodies: fork evidence between them, bare
//! positions in summaries, and catch-up past retracted headers on sync 9
//! and sync 10.

use airc_proto::Visibility;

use super::revisions::{item, retract};
use super::*;

/// `envelope`, of a detachable body, with the body's header alone, signed
/// with [`key`] `signer`.
fn header_alone(world: &World, mut envelope: Envelope, signer: &str) -> Signed<Envelope> {
    let Body::Detachable(held) = &envelope.body else {
        panic!("version 21 seals detachable bodies")
    };
    envelope.body = Body::Detachable(held.header());
    envelope.seal(&key(signer).0, &world.registry).unwrap()
}

/// The envelope of `signed` moved to its author's next position, after
/// `signed`, with no retry key.
fn next_position(world: &World, signed: &Signed<Envelope>) -> Envelope {
    let opened = Envelope::open(signed, &world.registry).unwrap();
    let mut next = opened.envelope;
    next.seq += 1;
    next.prev = Some(opened.id);
    next.idem = None;
    next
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
    let second = header_alone(&world, other, "bob");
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
        let mut next = next_position(&world, &signed);
        next.timestamp_ms += offset;
        header_alone(&world, next, "bob")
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
    world.catch_up(a, &d, &channel);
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
    let (mut restarted, _) = world.detached_node("bob", "bob", "bob restarted");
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
    world.catch_up(a, b, &channel);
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
    world.catch_up(a, &d, &channel);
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
    world.catch_up(a, &b, &channel);
    assert_eq!(world.valid(&b, &channel), world.valid(a, &channel));

    // A new member on each version. The sync 9 one reports no bare
    // positions; senders walk their logs with entries held with a body
    // first, so its batches are not filled with headers it holds.
    let (_, dave_identity) = late_reader(&mut world, (a, alice), &channel, "dave");
    let (erin, erin_identity) = late_reader(&mut world, (a, alice), &channel, "erin");
    for peer in [&dave, &erin] {
        world.catch_up(a, peer, &channel);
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
    let header = header_alone(&world, next_position(&world, &signed), "bob");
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
    world.catch_up_to(&target, &d, &channel);
    assert!(world.node(&d).export(&channel, &bare).is_none());
}
