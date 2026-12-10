//! The signing hold after a restore from an older journal (ADR 0037).

use super::*;
use airc_node::HoldReason;

/// A node at `peer` for identity `name`, restored from `records`.
pub(super) fn restored(world: &World, peer: &PeerId, name: &str, records: &[Stored]) -> Node {
    let mut node = Node::new(
        world.registry.clone(),
        peer.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored signer")),
    );
    node.add_identity(key(name).0, kem(name).0, &[], world.now_ms)
        .unwrap();
    for record in records {
        node.restore(record.clone()).unwrap();
    }
    node.restored();
    node
}

#[test]
fn a_restored_stale_journal_writes_nothing_until_a_peer_shows_its_head() {
    let mut world = World::new(3701);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&b, &bob, &channel, "one");
    world.settle();
    let backup = world.node(&b).take_stored();
    world.say(&b, &bob, &channel, "two");
    world.say(&b, &bob, &channel, "three");
    world.settle();
    let head = world.node(&b).own_heads()[0].clone();

    // Bob's node starts again from the copy taken after "one". Without the
    // hold, its next entry would take the position of "two": a fork.
    let mut stale = restored(&world, &b, "bob", &backup);
    assert!(stale.own_heads()[0].2 < head.2);
    stale.hold_signing(HoldReason::OlderJournal, [head.clone()], NOW);
    assert_eq!(
        stale.send(&bob, &channel, Content::text("four"), None, idem(40), NOW),
        Err(airc_node::Error::SigningHeld)
    );
    assert!(
        stale
            .held_streams()
            .contains(&(bob.clone(), channel.clone()))
    );
    world.nodes.insert(b.clone(), stale);

    // Alice's summary and the entries she holds release the channel.
    world.settle();
    assert!(
        !world
            .node(&b)
            .held_streams()
            .contains(&(bob.clone(), channel.clone()))
    );
    assert_eq!(world.node(&b).own_heads()[0].2, head.2);
    let four = world.say(&b, &bob, &channel, "four");
    world.settle();
    assert!(world.valid(&a, &channel).contains(&four));
    assert!(world.node(&a).forked(&channel).is_empty());
    assert_eq!(
        world.chats(&a, &alice, &channel),
        ["one", "two", "three", "four"]
    );
    // The released channel is journaled, and survives a checkpoint.
    let stored = world.node(&b).take_stored();
    assert!(stored.iter().any(
        |record| matches!(record, Stored::SigningHold(Some(hold)) if !hold.released.is_empty())
    ));
    let checkpoint = world.node(&b).checkpoint().unwrap();
    let mut again = restored(&world, &b, "bob", &[]);
    again.restore_checkpoint(&checkpoint).unwrap();
    assert_eq!(again.signing_hold(), world.node(&b).signing_hold());
}

#[test]
fn a_floor_above_what_peers_hold_keeps_the_hold_until_the_owner_releases_it() {
    let mut world = World::new(3702);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, _), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&b, &bob, &channel, "one");
    world.settle();
    let records = world.node(&b).take_stored();
    let (identity, id, seq) = world.node(&b).own_heads()[0].clone();

    // The marker recorded a later position than any peer shows.
    let mut node = restored(&world, &b, "bob", &records);
    node.hold_signing(HoldReason::Moved, [(identity, id, seq + 5)], NOW);
    world.nodes.insert(b.clone(), node);
    world.settle();
    assert!(
        world
            .node(&b)
            .held_streams()
            .contains(&(bob.clone(), channel.clone()))
    );
    assert_eq!(
        world
            .node(&b)
            .send(&bob, &channel, Content::text("held"), None, idem(50), NOW),
        Err(airc_node::Error::SigningHeld)
    );

    // The owner releases the hold.
    let released = world.node(&b).release_signing(None);
    assert_eq!(released, [(bob.clone(), channel.clone())]);
    assert!(world.node(&b).signing_hold().is_none());
    assert!(
        world
            .node(&b)
            .take_stored()
            .contains(&Stored::SigningHold(None))
    );
    let two = world.say(&b, &bob, &channel, "two");
    world.settle();
    assert!(world.valid(&a, &channel).contains(&two));
}

#[test]
fn a_node_that_was_never_held_writes_as_before() {
    let mut world = World::new(3703);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (b, bob) = parties[1].clone();
    assert!(world.node(&b).signing_hold().is_none());
    assert!(world.node(&b).held_streams().is_empty());
    world.say(&b, &bob, &channel, "one");
    assert!(
        world
            .node(&b)
            .take_stored()
            .iter()
            .all(|record| !matches!(record, Stored::SigningHold(_)))
    );
}

#[test]
fn a_held_node_creates_no_channel_whose_id_its_retry_key_fixes() {
    let mut world = World::new(3704);
    let (a, alice) = world.add("alice");
    world
        .node(&a)
        .hold_signing(HoldReason::OlderJournal, [], NOW);
    assert_eq!(
        world
            .node(&a)
            .create_channel(&alice, "retried", &[], idem(7), NOW),
        Err(airc_node::Error::SigningHeld)
    );
    assert!(world.node(&a).channels().next().is_none());
    world.node(&a).release_signing(None);
    world
        .node(&a)
        .create_channel(&alice, "retried", &[], idem(7), NOW)
        .unwrap();
}

#[test]
fn a_moved_hold_in_a_group_needs_two_member_endpoints() {
    let mut world = World::new(3705);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let (b, bob) = parties[1].clone();
    let c = parties[2].0.clone();
    world.say(&b, &bob, &channel, "one");
    world.settle();
    let records = world.node(&b).take_stored();
    let mut node = restored(&world, &b, "bob", &records);
    node.hold_signing(HoldReason::Moved, [], NOW);
    world.nodes.insert(b.clone(), node);

    // Alice alone reports Bob's log: one endpoint is not enough.
    let carol = world.nodes.remove(&c).unwrap();
    world.settle();
    let key = (bob.clone(), channel.clone());
    assert!(world.node(&b).held_streams().contains(&key));
    world.nodes.insert(c, carol);
    world.settle();
    assert!(!world.node(&b).held_streams().contains(&key));
    world.say(&b, &bob, &channel, "two");
}

#[test]
fn a_channel_release_covers_an_identity_added_later() {
    let mut world = World::new(3706);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let b = parties[1].0.clone();
    world.node(&b).hold_signing(HoldReason::Moved, [], NOW);
    world.node(&b).release_signing(Some(&channel));
    let helper = world
        .node(&b)
        .add_identity(key("helper").0, kem("helper").0, &[], NOW)
        .unwrap();
    assert!(!world.node(&b).held_streams().contains(&(helper, channel)));
    assert!(world.node(&b).signing_hold().is_some());
}
