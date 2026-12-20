//! Bootstraps from original contacts and legacy groups, successor rosters, and kept bootstrap evidence.

use super::*;

#[test]
fn direct_bootstrap_chooses_both_original_contacts() {
    use airc_proto::migration::{MigrationApproval, MigrationBootstrap};

    let mut world = World::new(23);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (_, other) = world.add("unrelated author");
    let bob_kem = world.kems[&bob].clone();
    let (source, _) = world
        .node(&a)
        .dm(
            &alice,
            &bob,
            Some(&bob_kem),
            Content::text("first"),
            idem(1),
            NOW,
        )
        .unwrap();
    world.settle();
    let policy = electorate(&world, &source, &[&alice, &bob]);
    let wrong = electorate(&world, &source, &[&alice, &other]);
    let wrong_id = wrong.id(&world.registry).unwrap();
    let approvals = [(&alice, "alice"), (&bob, "bob")].map(|(anchor, name)| {
        MigrationApproval::endorse(&source, &wrong_id, anchor, &key(name).0, &world.registry)
            .unwrap()
    });
    let wrong = MigrationBootstrap::new(wrong, approvals.into()).unwrap();
    assert!(world.node(&a).prepare_migration_bootstrap(&wrong).is_err());

    let approvals = [(&a, &alice, "alice"), (&b, &bob, "bob")].map(|(peer, anchor, name)| {
        let secret = key(name).0;
        let replica = world.node(peer);
        let lock = replica
            .prepare_migration_approval(&policy, anchor, &secret)
            .unwrap()
            .unwrap();
        replica.restore(lock).unwrap();
        replica
            .endorse_migration_bootstrap(&policy, anchor, &secret)
            .unwrap()
    });
    let complete = MigrationBootstrap::new(policy, approvals.into()).unwrap();
    for peer in [&a, &b] {
        let replica = world.node(peer);
        let pin = replica
            .prepare_migration_bootstrap(&complete)
            .unwrap()
            .unwrap();
        replica.restore(pin).unwrap();
        assert!(
            replica
                .prepare_migration_bootstrap(&complete)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn a_successor_roster_keeps_permanent_seats_and_raises_no_one() {
    let mut world = World::new(21);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (o, supervisor) = world.add("supervisor");
    let (_, carol) = world.add("carol");
    let observer = Observer {
        identity: supervisor.clone(),
        kem_key: world.kems[&supervisor].clone(),
    };
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[observer], idem(1), NOW)
        .unwrap();
    let grant = world.grant(
        &a,
        &alice,
        &source,
        &bob,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.node(&b).join(&source);
    world.node(&o).join(&source);
    world.settle();
    let history = MigrationHistory::new(
        source.clone(),
        vec![held_head(&world, &a, &source, &grant)],
        &world.registry,
    )
    .unwrap();
    let policy = electorate(&world, &source, &[&alice, &supervisor]);
    let template = proposal(&world, &policy, &history, vec![grant]);
    let writer = MigrationStanding::Member {
        role: Role::Writer,
        history: HistoryAccess::FromGrant,
    };
    let seats = vec![
        legacy_seat(&world, &alice, MigrationStanding::Creator),
        legacy_seat(&world, &supervisor, MigrationStanding::Observer),
        legacy_seat(&world, &bob, writer),
    ];
    let check = |world: &mut World, seats: Vec<MigrationSeat>| -> Result<(), String> {
        let roster = MigrationRoster::group(terms("Successor"), seats, &world.registry)
            .map_err(|error| error.to_string())?;
        let proposal = MigrationProposal {
            successor: roster.successor().clone(),
            roster: roster.commitment(&world.registry).unwrap(),
            ..template.clone()
        };
        world
            .node(&a)
            .validate_migration_roster(&alice, &proposal, &roster)
            .map_err(|error| error.to_string())
    };
    assert_eq!(check(&mut world, seats.clone()), Ok(()));

    // An ordinary member may be left out.
    assert_eq!(check(&mut world, seats[..2].to_vec()), Ok(()));
    // A permanent seat may not.
    assert!(check(&mut world, vec![seats[0].clone(), seats[2].clone()]).is_err());
    // Nor may it change hands or standing.
    let mut swapped = seats.clone();
    swapped[0].standing = MigrationStanding::Observer;
    swapped[1].standing = MigrationStanding::Creator;
    assert!(check(&mut world, swapped).is_err());
    let mut demoted = seats.clone();
    demoted[1].standing = writer;
    assert!(check(&mut world, demoted).is_err());
    // An ordinary member keeps at most its role and history access.
    for raised in [
        MigrationStanding::Member {
            role: Role::Admin,
            history: HistoryAccess::FromGrant,
        },
        MigrationStanding::Member {
            role: Role::Writer,
            history: HistoryAccess::Full,
        },
        MigrationStanding::Observer,
    ] {
        let mut promoted = seats.clone();
        promoted[2].standing = raised;
        assert!(check(&mut world, promoted).is_err(), "{raised:?}");
    }
    let lowered = MigrationStanding::Member {
        role: Role::Reader,
        history: HistoryAccess::FromGrant,
    };
    let mut reader = seats.clone();
    reader[2].standing = lowered;
    assert_eq!(check(&mut world, reader), Ok(()));
    // Strangers to the source get no seat.
    let mut stranger = seats.clone();
    stranger.push(legacy_seat(&world, &carol, lowered));
    assert!(check(&mut world, stranger).is_err());
    // A legacy owner keeps its signing key and the KEM key the source holds.
    let mut other_kem = seats.clone();
    other_kem[2].kem_key = world.kems[&carol].clone();
    assert!(check(&mut world, other_kem).is_err());
    let mut other_key = seats.clone();
    other_key[2].identity = carol;
    assert!(check(&mut world, other_key).is_err());

    // The roster must be the one the proposal commits to.
    let roster = MigrationRoster::group(terms("Successor"), seats, &world.registry).unwrap();
    assert!(
        world
            .node(&a)
            .validate_migration_roster(&alice, &template, &roster)
            .is_err()
    );

    // With every check, the certificate verifies; a contract with a waiting
    // request or a lease then stops the cutover.
    pin(&mut world, &a, &policy);
    let proposal = MigrationProposal {
        successor: roster.successor().clone(),
        roster: roster.commitment(&world.registry).unwrap(),
        ..template.clone()
    };
    let votes = [("alice", &alice), ("supervisor", &supervisor)]
        .map(|(name, _)| {
            proposal
                .endorse(&proposal.policy, &policy, &key(name).0, &world.registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal.clone(), votes).unwrap();
    assert_eq!(
        world
            .node(&a)
            .verify_migration(&alice, &certificate, &history, &roster)
            .unwrap(),
        proposal.id(&world.registry).unwrap()
    );
    let contract = world
        .node(&a)
        .declare(
            &alice,
            &source,
            Declaration {
                name: "build".into(),
                arbiter: alice.clone(),
                slots: 1,
                lease_ms: 60_000,
                margin_ms: 100,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    world
        .node(&b)
        .lease_request(
            &bob,
            &source,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: false,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    let refused = world
        .node(&a)
        .validate_migration_roster(&alice, &proposal, &roster)
        .unwrap_err();
    assert!(refused.to_string().contains("contract"), "{refused}");
}

#[test]
fn a_legacy_group_bootstrap_by_creator_and_observer_reaches_an_applied_cutover() {
    use airc_proto::migration::MigrationBootstrap;

    let mut world = World::new(31);
    let (a, alice) = world.add("alice");
    let (o, supervisor) = world.add("supervisor");
    let (b, bob) = world.add("bob");
    let observer = Observer {
        identity: supervisor.clone(),
        kem_key: world.kems[&supervisor].clone(),
    };
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[observer], idem(1), NOW)
        .unwrap();
    let grant = world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&o).join(&source);
    world.node(&b).join(&source);
    world.settle();
    let said = world.say(&b, &bob, &source, "Before the cutover");
    world.settle();

    // The creator and the observer anchor the source: both approve the
    // first policy, and no replica has pinned one.
    let policy = electorate(&world, &source, &[&alice, &supervisor]);
    let approvals = [(&a, &alice, "alice"), (&o, &supervisor, "supervisor")]
        .map(|(peer, anchor, name)| {
            let secret = key(name).0;
            let replica = world.node(peer);
            let lock = replica
                .prepare_migration_approval(&policy, anchor, &secret)
                .unwrap()
                .unwrap();
            replica.restore(lock).unwrap();
            replica
                .endorse_migration_bootstrap(&policy, anchor, &secret)
                .unwrap()
        })
        .to_vec();
    let partial = MigrationBootstrap::new(policy.clone(), approvals[..1].to_vec()).unwrap();
    let bootstrap = MigrationBootstrap::new(policy.clone(), approvals).unwrap();
    let history = MigrationHistory::new(
        source.clone(),
        vec![
            held_head(&world, &a, &source, &grant),
            held_head(&world, &a, &source, &said),
        ],
        &world.registry,
    )
    .unwrap();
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
            legacy_seat(&world, &supervisor, MigrationStanding::Observer),
            legacy_seat(&world, &bob, writer),
        ],
        &["alice", "supervisor"],
    );

    // Without a pin, a bootstrap that lacks an anchor proves nothing.
    assert!(
        world
            .node(&b)
            .apply_migration(&certificate, &history, &roster, None)
            .is_err()
    );
    assert!(
        world
            .node(&b)
            .apply_migration(&certificate, &history, &roster, Some(&partial))
            .is_err()
    );
    // The full bootstrap pins the policy and applies the cutover in one
    // journaled step on bob's replica, which held no pin.
    let records = world
        .node(&b)
        .apply_migration(&certificate, &history, &roster, Some(&bootstrap))
        .unwrap();
    assert_eq!(records.len(), 2);
    for record in records {
        world.node(&b).restore(record).unwrap();
    }
    let succession = world.node(&b).succession(&source).unwrap();

    // The others learn the cutover and its bootstrap from bob while syncing.
    world.settle();
    for peer in [&a, &o] {
        assert_eq!(
            world.node(peer).succession(&source),
            Some(succession.clone())
        );
    }
    let successor = world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(successor, succession.successor);
    world.node(&o).join(&successor);
    world.node(&b).join(&successor);
    world.settle();
    world.say(&b, &bob, &successor, "After the cutover");
    world.settle();
    for (peer, reader) in [(&a, &alice), (&o, &supervisor)] {
        assert_eq!(world.chats(peer, reader, &successor), ["After the cutover"]);
    }
}

#[test]
fn a_bootstrap_kept_with_the_pin_reaches_a_peer_without_one() {
    use airc_proto::migration::{MigrationApproval, MigrationBootstrap};

    let mut world = World::new(34);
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

    // Alice pins the policy from the bootstrap and restarts from a
    // checkpoint, which keeps the bootstrap with the pin.
    let pin = world
        .node(&a)
        .prepare_migration_bootstrap(&bootstrap)
        .unwrap()
        .unwrap();
    assert!(matches!(
        pin,
        airc_node::Stored::MigrationBootstrapPin { .. }
    ));
    world.node(&a).restore(pin).unwrap();
    assert_eq!(
        world.node(&a).prepare_migration_bootstrap(&bootstrap),
        Ok(None)
    );
    let checkpoint = world.node(&a).checkpoint().unwrap();
    assert!(world.node(&a).checkpoint_at_version(10).is_err());
    let mut restarted = Node::new(
        Registry::default(),
        a.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restarted alice")),
    );
    restarted
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    restarted.restore_checkpoint(&checkpoint).unwrap();
    world.nodes.insert(a.clone(), restarted);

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

    // A bootstrap that does not verify against the pinned policy is
    // refused, even though the pin alone would do.
    let forged = MigrationApproval::endorse(
        &source,
        &policy.id(&world.registry).unwrap(),
        &alice,
        &key("bob").0,
        &world.registry,
    )
    .unwrap();
    let forged = MigrationBootstrap::new(policy.clone(), vec![forged]).unwrap();
    assert!(
        world
            .node(&a)
            .apply_migration(&certificate, &history, &roster, Some(&forged))
            .is_err()
    );

    // Alice applies without the bootstrap; the cutover record carries the
    // one kept with the pin.
    let records = world
        .node(&a)
        .apply_migration(&certificate, &history, &roster, None)
        .unwrap();
    let [airc_node::Stored::MigrationCutover(evidence)] = records.as_slice() else {
        panic!("expected one cutover record: {records:?}");
    };
    assert_eq!(evidence.bootstrap, Some(bootstrap.to_bytes().unwrap()));
    for record in records {
        world.node(&a).restore(record).unwrap();
    }

    // Bob has no pin and learns the cutover and the policy from the offer.
    let succession = world.node(&a).succession(&source).unwrap();
    world.settle();
    assert_eq!(world.node(&b).succession(&source), Some(succession));
    assert_eq!(world.node(&b).migration_policy(&source), Some(&policy));
}
