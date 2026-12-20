//! Applied cutovers: restart, disputes, syncing peers, partitions, forks, and successor proposals.

use super::*;

#[test]
fn an_applied_cutover_closes_its_source_survives_restart_and_a_second_one_disputes_it() {
    let mut world = World::new(22);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    let grant = world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    let before = world.say(&b, &bob, &source, "Inside the boundary");
    world.settle();
    let history = MigrationHistory::new(
        source.clone(),
        vec![
            held_head(&world, &a, &source, &grant),
            held_head(&world, &a, &source, &before),
        ],
        &world.registry,
    )
    .unwrap();
    let policy = electorate(&world, &source, &[&alice]);
    pin(&mut world, &a, &policy);
    let writer = MigrationStanding::Member {
        role: Role::Writer,
        history: HistoryAccess::Full,
    };
    let certify = |world: &World, name: &str| {
        let mut proposal = proposal(world, &policy, &history, vec![grant.clone()]);
        let roster = MigrationRoster::group(
            terms(name),
            vec![
                legacy_seat(world, &alice, MigrationStanding::Creator),
                legacy_seat(world, &bob, writer),
            ],
            &world.registry,
        )
        .unwrap();
        proposal.successor = roster.successor().clone();
        proposal.roster = roster.commitment(&world.registry).unwrap();
        let vote = proposal
            .endorse(&proposal.policy, &policy, &key("alice").0, &world.registry)
            .unwrap();
        (
            MigrationCertificate::new(proposal, vec![vote]).unwrap(),
            roster,
        )
    };
    let (certificate, roster) = certify(&world, "Successor");
    let successor = certificate.proposal().successor.clone();

    // Applying is journaled first; a second application writes nothing.
    let record = world
        .node(&a)
        .apply_migration(&certificate, &history, &roster, None)
        .unwrap()
        .pop()
        .unwrap();
    assert!(world.node(&a).succession(&source).is_none());
    world.node(&a).restore(record).unwrap();
    assert!(
        world
            .node(&a)
            .apply_migration(&certificate, &history, &roster, None)
            .unwrap()
            .is_empty()
    );
    let succession = world.node(&a).succession(&source).unwrap();
    assert_eq!(succession.successor, successor);
    assert!(!succession.disputed);
    assert_eq!(world.node(&a).predecessor(&successor), Some(&source));

    // The closed source takes no local entry.
    assert_eq!(
        world.node(&a).author(
            &alice,
            &source,
            Body::Chat {
                content: Content::text("after"),
                reply_to: None,
            },
            Some(idem(5)),
            NOW
        ),
        Err(Error::Succeeded(successor.clone()))
    );
    // An entry from a replica that has not learned the cutover is held and
    // does not count.
    let late = world.say(&b, &bob, &source, "Outside the boundary");
    world.settle();
    let valid = world.node(&a).valid_ids(&source).unwrap();
    assert!(valid.contains(&before) && !valid.contains(&late));
    assert!(world.node(&a).export(&source, &late).is_some());

    // The creator seat starts the successor that the roster determines and
    // seats bob there; a repeat writes nothing, and bob writes there.
    assert_eq!(
        world
            .node(&b)
            .activate_successor(&bob, &source, NOW)
            .unwrap(),
        None
    );
    assert_eq!(
        world
            .node(&a)
            .activate_successor(&alice, &source, NOW)
            .unwrap(),
        Some(successor.clone())
    );
    let started = world.node(&a).valid_ids(&successor).unwrap();
    assert_eq!(started.len(), 2);
    world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap();
    assert_eq!(world.node(&a).valid_ids(&successor).unwrap(), started);
    world.node(&b).join(&successor);
    world.settle();
    let members = world.node(&b).members(&successor).unwrap();
    assert_eq!(members[&bob].role, Role::Writer);
    assert!(members[&alice].permanent);
    world.say(&b, &bob, &successor, "In the successor");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &successor), ["In the successor"]);

    // The cutover survives a checkpoint.
    let checkpoint = world.node(&a).checkpoint().unwrap();
    let mut restored = Node::new(
        Registry::default(),
        a.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored cutover")),
    );
    restored
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    restored.restore_checkpoint(&checkpoint).unwrap();
    assert_eq!(restored.succession(&source), Some(succession));
    assert!(!restored.valid_ids(&source).unwrap().contains(&late));

    // A second certified cutover of the same source disputes the first.
    let (other, other_roster) = certify(&world, "Other successor");
    let record = world
        .node(&a)
        .apply_migration(&other, &history, &other_roster, None)
        .unwrap()
        .pop()
        .unwrap();
    world.node(&a).restore(record).unwrap();
    assert!(world.node(&a).succession(&source).unwrap().disputed);
    assert_eq!(world.node(&a).predecessor(&successor), None);
    assert_eq!(
        world.node(&a).author(
            &alice,
            &source,
            Body::Chat {
                content: Content::text("after"),
                reply_to: None,
            },
            Some(idem(6)),
            NOW
        ),
        Err(Error::SuccessionDisputed)
    );
}

#[test]
fn a_peer_learns_an_applied_cutover_and_its_first_policy_while_syncing() {
    use airc_proto::migration::MigrationBootstrap;

    let mut world = World::new(23);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    let grant = world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    let history = MigrationHistory::new(
        source.clone(),
        vec![held_head(&world, &a, &source, &grant)],
        &world.registry,
    )
    .unwrap();
    // The source's only original anchor approves the first policy.
    let policy = electorate(&world, &source, &[&alice]);
    let lock = world
        .node(&a)
        .prepare_migration_approval(&policy, &alice, &key("alice").0)
        .unwrap()
        .unwrap();
    world.node(&a).restore(lock).unwrap();
    let approval = world
        .node(&a)
        .endorse_migration_bootstrap(&policy, &alice, &key("alice").0)
        .unwrap();
    let bootstrap = MigrationBootstrap::new(policy.clone(), vec![approval]).unwrap();
    let roster = MigrationRoster::group(
        terms("Successor"),
        vec![
            legacy_seat(&world, &alice, MigrationStanding::Creator),
            legacy_seat(
                &world,
                &bob,
                MigrationStanding::Member {
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
            ),
        ],
        &world.registry,
    )
    .unwrap();
    let mut proposal = proposal(&world, &policy, &history, vec![grant]);
    proposal.successor = roster.successor().clone();
    proposal.roster = roster.commitment(&world.registry).unwrap();
    let vote = proposal
        .endorse(&proposal.policy, &policy, &key("alice").0, &world.registry)
        .unwrap();
    let certificate = MigrationCertificate::new(proposal, vec![vote]).unwrap();

    // Alice's replica pins the policy and applies the cutover from the
    // bootstrap in one journaled step.
    let records = world
        .node(&a)
        .apply_migration(&certificate, &history, &roster, Some(&bootstrap))
        .unwrap();
    assert_eq!(records.len(), 2);
    for record in records {
        world.node(&a).restore(record).unwrap();
    }
    let succession = world.node(&a).succession(&source).unwrap();
    assert!(world.node(&b).succession(&source).is_none());

    // Bob's replica has no pin. Syncing the source brings the offer, the
    // pages, and the bootstrap that authenticates the electorate.
    world.node(&b).take_stored();
    world.settle();
    assert_eq!(world.node(&b).succession(&source), Some(succession.clone()));
    let journaled = world.node(&b).take_stored();
    assert!(
        journaled
            .iter()
            .any(|record| matches!(record, airc_node::Stored::MigrationCutover(_)))
    );
    assert!(
        journaled
            .iter()
            .any(|record| matches!(record, airc_node::Stored::MigrationBootstrapPin { .. }))
    );
    assert_eq!(
        world.node(&b).author(
            &bob,
            &source,
            Body::Chat {
                content: Content::text("late"),
                reply_to: None,
            },
            Some(idem(7)),
            NOW
        ),
        Err(Error::Succeeded(succession.successor))
    );
    // A further round offers again and pulls nothing.
    world.settle();
    assert!(
        !world
            .node(&b)
            .take_stored()
            .iter()
            .any(|record| matches!(record, airc_node::Stored::MigrationCutover(_)))
    );
}

#[test]
fn a_replica_partitioned_from_the_cut_catches_up_certifies_and_applies() {
    let mut world = World::new(32);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    let mut grants = Vec::new();
    for subject in [&bob, &carol] {
        grants.push(world.grant(
            &a,
            &alice,
            &source,
            subject,
            Role::Writer,
            HistoryAccess::Full,
        ));
    }
    world.node(&b).join(&source);
    world.node(&c).join(&source);
    world.settle();

    // Carol is away while bob writes the entries the cut includes.
    world
        .net
        .partition(std::slice::from_ref(&c), &[a.clone(), b.clone()]);
    world.say(&b, &bob, &source, "While carol is away");
    let last = world.say(&b, &bob, &source, "The last before the cut");
    world.settle();
    let history = MigrationHistory::new(
        source.clone(),
        vec![
            held_head(&world, &a, &source, &grants[1]),
            held_head(&world, &a, &source, &last),
        ],
        &world.registry,
    )
    .unwrap();
    let policy = electorate(&world, &source, &[&alice, &carol]);
    let writer = MigrationStanding::Member {
        role: Role::Writer,
        history: HistoryAccess::Full,
    };
    let roster = MigrationRoster::group(
        terms("Successor"),
        vec![
            legacy_seat(&world, &alice, MigrationStanding::Creator),
            legacy_seat(&world, &bob, writer),
            legacy_seat(&world, &carol, writer),
        ],
        &world.registry,
    )
    .unwrap();
    let mut proposal = proposal(&world, &policy, &history, vec![grants[1].clone()]);
    proposal.successor = roster.successor().clone();
    proposal.roster = roster.commitment(&world.registry).unwrap();

    let vote = |world: &mut World, peer: &PeerId, me: &PublicKey, name: &str| {
        let secret = key(name).0;
        let replica = world.node(peer);
        replica.validate_migration_source(&proposal, &history)?;
        replica.validate_migration_roster(me, &proposal, &roster)?;
        if let Some(lock) = replica.prepare_migration_vote(&proposal, &secret)? {
            replica.restore(lock)?;
        }
        replica.endorse_migration(&proposal, &secret)
    };
    for peer in [&a, &c] {
        pin(&mut world, peer, &policy);
    }
    let alice_vote = vote(&mut world, &a, &alice, "alice").unwrap();
    // Carol's replica lacks bob's entries and cannot certify the cut yet.
    assert_eq!(
        vote(&mut world, &c, &carol, "carol"),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history has a missing log prefix"
        ))),
    );
    world.net.heal();
    world.settle();
    let carol_vote = vote(&mut world, &c, &carol, "carol").unwrap();

    let certificate =
        MigrationCertificate::new(proposal.clone(), vec![alice_vote, carol_vote]).unwrap();
    apply(&mut world, &c, &certificate, &history, &roster, None);
    let succession = world.node(&c).succession(&source).unwrap();
    // Bob holds no pin; alice holds one. Both learn the cutover from carol
    // only if they can verify it: alice can, and bob cannot.
    world.settle();
    assert_eq!(world.node(&a).succession(&source), Some(succession.clone()));
    assert_eq!(world.node(&b).succession(&source), None);
    pin(&mut world, &b, &policy);
    world.settle();
    assert_eq!(world.node(&b).succession(&source), Some(succession));
}

#[test]
fn a_late_replica_applies_a_cutover_below_which_an_author_forked() {
    let mut world = World::new(35);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add_device("carol device", "carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    let grant = world.grant(
        &a,
        &alice,
        &source,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&source);
    world.node(&c).join(&source);
    world.settle();
    let first = world.say(&b, &bob, &source, "First");
    let head = world.say(&b, &bob, &source, "Second");
    world.settle();
    let history = MigrationHistory::new(
        source.clone(),
        vec![
            held_head(&world, &a, &source, &grant),
            held_head(&world, &b, &source, &head),
        ],
        &world.registry,
    )
    .unwrap();
    let policy = electorate(&world, &source, &[&alice]);
    for peer in [&a, &c] {
        pin(&mut world, peer, &policy);
    }
    let writer = MigrationStanding::Member {
        role: Role::Writer,
        history: HistoryAccess::Full,
    };
    let (certificate, roster) = certify_group(
        &world,
        &policy,
        &history,
        vec![grant],
        vec![
            legacy_seat(&world, &alice, MigrationStanding::Creator),
            legacy_seat(&world, &bob, writer),
        ],
        &["alice"],
    );
    apply(&mut world, &a, &certificate, &history, &roster, None);

    // Bob then signs another entry at the position of his first one. A
    // replica that holds the proof has not voted and still applies the
    // cutover: the branch it holds is the certified one.
    let held = world.node(&c).export(&source, &first).unwrap();
    let mut other = held.open(&world.registry).unwrap().value;
    other.timestamp_ms += 1;
    let other = other.seal(&key("bob").0, &world.registry).unwrap();
    world
        .node(&c)
        .restore(airc_node::Stored::Fork(held, other))
        .unwrap();
    assert!(world.node(&c).forked(&source).contains(&bob));
    assert!(
        world
            .node(&c)
            .validate_migration_source(certificate.proposal(), &history)
            .is_err()
    );
    apply(&mut world, &c, &certificate, &history, &roster, None);
    assert_eq!(
        world.node(&c).succession(&source),
        world.node(&a).succession(&source)
    );
}

#[test]
fn a_proposal_for_a_successor_names_the_cutover_that_started_it() {
    use airc_node::{ChannelTerms, SuccessorDraft};

    let mut world = World::new(36);
    let (a, alice) = world.add("alice");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    let policy = world
        .node(&a)
        .draft_migration_policy(&source, &BTreeMap::new(), None, 0)
        .unwrap();
    pin(&mut world, &a, &policy);
    let first = world
        .node(&a)
        .propose_migration(&alice, &source, &draft)
        .unwrap();
    assert_eq!(first.proposal.previous, None);
    let vote = first
        .proposal
        .endorse(
            &first.proposal.policy,
            &policy,
            &key("alice").0,
            &world.registry,
        )
        .unwrap();
    let certificate = MigrationCertificate::new(first.proposal.clone(), vec![vote]).unwrap();
    apply(
        &mut world,
        &a,
        &certificate,
        &first.history,
        &first.roster,
        None,
    );
    let applied = world.node(&a).succession(&source).unwrap().migration;
    let successor = world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap()
        .unwrap();

    let policy = world
        .node(&a)
        .draft_migration_policy(&successor, &BTreeMap::new(), None, 0)
        .unwrap();
    pin(&mut world, &a, &policy);
    let next = world
        .node(&a)
        .propose_migration(&alice, &successor, &draft)
        .unwrap();
    assert_eq!(next.proposal.previous, Some(applied));
    world
        .node(&a)
        .validate_migration_source(&next.proposal, &next.history)
        .unwrap();
    // A proposal that names no previous cutover, or another one, is refused.
    let mut unlinked = next.proposal.clone();
    unlinked.previous = None;
    assert!(
        world
            .node(&a)
            .validate_migration_source(&unlinked, &next.history)
            .is_err()
    );
    let mut misnamed = next.proposal.clone();
    misnamed.previous = Some(airc_proto::migration::MigrationId(
        world
            .registry
            .get(source.suite())
            .unwrap()
            .hash(&[b"other"]),
    ));
    assert!(
        world
            .node(&a)
            .validate_migration_source(&misnamed, &next.history)
            .is_err()
    );
    let vote = unlinked
        .endorse(&unlinked.policy, &policy, &key("alice").0, &world.registry)
        .unwrap();
    let certificate = MigrationCertificate::new(unlinked, vec![vote]).unwrap();
    assert!(
        world
            .node(&a)
            .apply_migration(&certificate, &next.history, &next.roster, None)
            .is_err()
    );
}
