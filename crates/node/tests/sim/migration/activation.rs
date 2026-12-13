//! Successor activation: signing holds and activation without the creator.

use super::*;

#[test]
fn a_held_creator_writes_no_successor_genesis_until_released() {
    let mut world = World::new(36);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    // Alice's node may be a copy from after the cutover and before the
    // activation: the genesis the roster fixes may have been written.
    let activated = cut_over_drafted(&mut world, &a, &alice, &source, &[&a, &b], |world| {
        world
            .node(&a)
            .hold_signing(airc_node::HoldReason::Moved, [], NOW);
    });
    assert_eq!(activated, Err(airc_node::Error::SigningHeld));
    world.node(&a).release_signing(None);
    let successor = world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap()
        .unwrap();
    world.node(&b).join(&successor);
    world.settle();
    assert!(world.node(&b).forked(&successor).is_empty());
}

#[test]
fn a_successor_activation_prepared_by_the_creator_starts_the_successor_without_it() {
    use airc_node::{ChannelTerms, SuccessorDraft};

    let mut world = World::new(47);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    for (peer, member) in [(&b, &bob), (&c, &carol)] {
        world.grant(
            &a,
            &alice,
            &source,
            member,
            Role::Writer,
            HistoryAccess::Full,
        );
        world.node(peer).join(&source);
    }
    world.settle();
    world.say(&b, &bob, &source, "Before the cutover");
    world.settle();
    let policy = electorate(&world, &source, &[&alice]);
    for peer in [&a, &b, &c] {
        pin(&mut world, peer, &policy);
    }
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    let drafted = world
        .node(&a)
        .propose_migration(&alice, &source, &draft)
        .unwrap();
    let successor = drafted.roster.successor().clone();

    let certificate = super::common::certify(
        drafted.proposal.clone(),
        &policy,
        &[key("alice").0],
        &world.registry,
    );
    // An uncertified proposal starts nothing.
    let unsigned = MigrationCertificate::new(drafted.proposal.clone(), Vec::new()).unwrap();
    assert!(
        world
            .node(&a)
            .prepare_successor_activation(&alice, &unsigned, &drafted.roster, NOW)
            .is_err()
    );
    assert_eq!(world.node(&a).held(&successor), 0);

    // Only the creator seat prepares the activation; it writes the genesis
    // and the grants of the two member seats before the cutover applies.
    assert!(
        world
            .node(&b)
            .prepare_successor_activation(&bob, &certificate, &drafted.roster, NOW)
            .is_err()
    );
    let activation = world
        .node(&a)
        .prepare_successor_activation(&alice, &certificate, &drafted.roster, NOW)
        .unwrap();
    let again = world
        .node(&a)
        .prepare_successor_activation(&alice, &certificate, &drafted.roster, NOW)
        .unwrap();
    assert_eq!(again, activation);
    let decoded =
        airc_proto::migration::SuccessorActivation::from_bytes(&activation, &world.registry)
            .unwrap();
    assert_eq!(decoded.successor(), &successor);
    assert_eq!(decoded.envelopes().len(), 3);
    // A file that carries a further grant of the creator seat is no
    // activation of the roster.
    let (_, dave) = world.add("dave");
    let extra = world.grant(
        &a,
        &alice,
        &successor,
        &dave,
        Role::Writer,
        HistoryAccess::Full,
    );
    let mut envelopes = decoded.envelopes().to_vec();
    envelopes.push(world.node(&a).export(&successor, &extra).unwrap());
    let padded = airc_proto::migration::SuccessorActivation::new(
        successor.clone(),
        decoded.migration().clone(),
        envelopes,
        &world.registry,
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    let held = world.node(&a).held(&successor);

    // The creator's node goes away before the cutover applies anywhere.
    let away = world.nodes.remove(&a).unwrap();
    assert!(
        world
            .node(&b)
            .import_successor_activation(&activation)
            .is_err()
    );
    apply(
        &mut world,
        &b,
        &certificate,
        &drafted.history,
        &drafted.roster,
        None,
    );
    assert_eq!(
        world.node(&b).import_successor_activation(&padded),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "a successor activation holds one grant per member seat"
        )))
    );
    let (started, stored) = world
        .node(&b)
        .import_successor_activation(&activation)
        .unwrap();
    assert_eq!((started, stored), (successor.clone(), 3));
    // Bob's node passes the cutover and the successor on to carol.
    world.settle();
    assert!(world.node(&c).succession(&source).is_some());
    world.node(&c).join(&successor);
    world.settle();
    world.say(&b, &bob, &successor, "Started without the creator");
    world.settle();
    assert_eq!(
        world.chats(&c, &carol, &successor),
        ["Started without the creator"]
    );

    // Back online, the creator applies the cutover and starts nothing new:
    // its retry keys find the entries it prepared.
    world.nodes.insert(a.clone(), away);
    world.settle();
    assert!(world.node(&a).succession(&source).is_some());
    let before = world.node(&a).held(&successor);
    assert!(before > held);
    assert_eq!(
        world.node(&a).activate_successor(&alice, &source, NOW),
        Ok(Some(successor.clone()))
    );
    assert_eq!(world.node(&a).held(&successor), before);
    world.settle();
    assert_eq!(
        world.chats(&a, &alice, &successor),
        ["Started without the creator"]
    );
}
