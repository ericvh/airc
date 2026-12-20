//! Cutover boundaries: cut frontiers, gaps, concurrent ACL heads, and late entries.

use super::*;

#[test]
fn migration_group_boundaries_use_the_cut_frontier_after_retention_and_restart() {
    let mut world = World::new(20);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    let genesis = world.valid(&a, &source).into_iter().next().unwrap();
    let grant = world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();

    let first_reply = world.say(&b, &bob, &source, "First reply");
    let reply = world.say(&b, &bob, &source, "Before the certified cutoff");
    world.settle();
    let alice_head = held_head(&world, &a, &source, &grant);
    let bob_head = held_head(&world, &a, &source, &reply);
    let history = MigrationHistory::new(
        source.clone(),
        vec![alice_head.clone(), bob_head.clone()],
        &world.registry,
    )
    .unwrap();

    let policy = electorate(&world, &source, &[&alice]);
    let valid = proposal(&world, &policy, &history, vec![grant.clone()]);
    let signing_key = key("alice").0;
    let certificate = |proposal: MigrationProposal, registry: &Registry| {
        let vote = proposal
            .endorse(&proposal.policy, &policy, &signing_key, registry)
            .unwrap();
        MigrationCertificate::new(proposal, vec![vote]).unwrap()
    };
    let signed = certificate(valid.clone(), &world.registry);
    let expected = valid.id(&world.registry).unwrap();

    for peer in [&a, &b] {
        pin(&mut world, peer, &policy);
        assert_eq!(
            world
                .node(peer)
                .verify_migration_source(&signed, &history)
                .unwrap(),
            expected
        );
    }

    let mut redundant = vec![genesis.clone(), grant.clone()];
    redundant.sort_unstable();
    for wrong_frontier in [vec![genesis.clone()], redundant] {
        let wrong = MigrationProposal {
            acl: wrong_frontier,
            ..valid.clone()
        };
        let wrong = certificate(wrong, &world.registry);
        assert!(world.node(&a).verify_migration_certificate(&wrong).is_ok());
        assert!(
            world
                .node(&a)
                .verify_migration_source(&wrong, &history)
                .is_err()
        );
    }

    let missing_author =
        MigrationHistory::new(source.clone(), vec![bob_head], &world.registry).unwrap();
    let missing_proposal = proposal(&world, &policy, &missing_author, vec![grant.clone()]);
    assert_eq!(
        world
            .node(&a)
            .validate_migration_source(&missing_proposal, &missing_author),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history dependency is outside the cut"
        ))),
    );

    let wrong_head = MigrationHistory::new(
        source.clone(),
        vec![MigrationHead {
            id: genesis,
            ..alice_head
        }],
        &world.registry,
    )
    .unwrap();
    let wrong_proposal = proposal(&world, &policy, &wrong_head, vec![grant.clone()]);
    assert!(
        world
            .node(&a)
            .validate_migration_source(&wrong_proposal, &wrong_head)
            .is_err()
    );
    assert!(
        world
            .node(&a)
            .verify_migration_source(&signed, &wrong_head)
            .is_err()
    );

    let causal_child = world.say(&a, &alice, &source, "Saw both of Bob's replies");
    let child = held_head(&world, &a, &source, &causal_child);
    let short_bob = held_head(&world, &a, &source, &first_reply);
    let missing_parent = MigrationHistory::new(
        source.clone(),
        vec![child.clone(), short_bob],
        &world.registry,
    )
    .unwrap();
    let missing_proposal = proposal(&world, &policy, &missing_parent, vec![grant.clone()]);
    assert_eq!(
        world
            .node(&a)
            .validate_migration_source(&missing_proposal, &missing_parent),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history dependency is outside the cut"
        ))),
    );

    let with_unknown_parent = world.say(&b, &bob, &source, "Claims a parent nobody holds");
    let mut envelope = world
        .node(&b)
        .export(&source, &with_unknown_parent)
        .unwrap()
        .open(&world.registry)
        .unwrap()
        .value;
    let suite = world.registry.get(source.suite()).unwrap();
    envelope.parents = vec![MsgId(suite.hash(&[b"unknown parent"]))];
    let signed_envelope = envelope.seal(&key("bob").0, &world.registry).unwrap();
    let claimed = Envelope::open(&signed_envelope, &world.registry)
        .unwrap()
        .id;
    world
        .node(&a)
        .restore(Stored::Envelope(signed_envelope))
        .unwrap();
    let admitted = held_head(&world, &a, &source, &claimed);
    let unknown =
        MigrationHistory::new(source.clone(), vec![child, admitted], &world.registry).unwrap();
    let unknown_proposal = proposal(&world, &policy, &unknown, vec![grant]);
    assert_eq!(
        world
            .node(&a)
            .validate_migration_source(&unknown_proposal, &unknown),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history dependency is missing"
        ))),
    );

    world
        .node(&a)
        .revoke(&alice, &source, &bob, idem(2), NOW + 10)
        .unwrap();
    world
        .node(&a)
        .set_retention(&source, Some(NOW + 10), idem(3))
        .unwrap();
    assert!(world.node(&a).export(&source, &reply).is_none());
    assert_eq!(
        world
            .node(&a)
            .verify_migration_source(&signed, &history)
            .unwrap(),
        expected
    );

    let checkpoint = world.node(&a).checkpoint().unwrap();
    let (restarted, _) = world.add_device("alice restarted", "alice");
    world
        .node(&restarted)
        .restore_checkpoint(&checkpoint)
        .unwrap();
    assert_eq!(
        world
            .node(&restarted)
            .verify_migration_source(&signed, &history)
            .unwrap(),
        expected,
    );
}

#[test]
fn migration_direct_boundary_refuses_gaps_and_only_excludes_the_forked_suffix() {
    let mut world = World::new(21);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let bob_kem = world.kems[&bob].clone();
    let (source, first) = world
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
    let last = world.say(&a, &alice, &source, "later");
    let last_signed = world.node(&a).export(&source, &last).unwrap();
    let first_signed = world.node(&a).export(&source, &first).unwrap();
    let Some(first_body) = first_signed
        .open(&world.registry)
        .unwrap()
        .value
        .body
        .sealed()
        .cloned()
    else {
        panic!("direct chat must be sealed")
    };
    let epoch = world.node(&a).export(&source, &first_body.epoch).unwrap();
    let head = held_head(&world, &a, &source, &last);
    let earlier = held_head(&world, &a, &source, &first);
    let history = MigrationHistory::new(source.clone(), vec![head], &world.registry).unwrap();
    let before_fork =
        MigrationHistory::new(source.clone(), vec![earlier], &world.registry).unwrap();
    let policy = electorate(&world, &source, &[&alice, &bob]);
    let full = proposal(&world, &policy, &history, vec![]);
    let older = proposal(&world, &policy, &before_fork, vec![]);

    let receiver = world.node(&b);
    receiver.restore(Stored::Envelope(epoch)).unwrap();
    receiver
        .restore(Stored::Envelope(last_signed.clone()))
        .unwrap();
    assert!(
        receiver.export(&source, &last).is_some(),
        "regular sync permits gaps"
    );
    assert_eq!(
        receiver.validate_migration_source(&full, &history),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history has a missing log position"
        ))),
    );
    receiver.restore(Stored::Envelope(first_signed)).unwrap();
    receiver.validate_migration_source(&full, &history).unwrap();

    // Strip optional causal parents so that Alice's rekey is Bob's
    // only dependency in this test.
    let answer = world.say(&b, &bob, &source, "I use Alice's epoch");
    let mut envelope = world
        .node(&b)
        .export(&source, &answer)
        .unwrap()
        .open(&world.registry)
        .unwrap()
        .value;
    envelope.parents.clear();
    assert!(envelope.prev.is_none() && envelope.auth.is_empty());
    let signed_answer = envelope.seal(&key("bob").0, &world.registry).unwrap();
    let answer = Envelope::open(&signed_answer, &world.registry).unwrap().id;
    world
        .node(&a)
        .restore(Stored::Envelope(signed_answer))
        .unwrap();
    let bob_head = held_head(&world, &a, &source, &answer);
    let without_epoch =
        MigrationHistory::new(source.clone(), vec![bob_head], &world.registry).unwrap();
    let incomplete = proposal(&world, &policy, &without_epoch, vec![]);
    assert_eq!(
        world
            .node(&a)
            .validate_migration_source(&incomplete, &without_epoch),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history dependency is outside the cut"
        ))),
    );

    let mut alternate = last_signed.open(&world.registry).unwrap().value;
    alternate.timestamp_ms += 1;
    let competing = alternate.seal(&key("alice").0, &world.registry).unwrap();
    let receiver = world.node(&b);
    receiver
        .restore(Stored::Fork(last_signed, competing))
        .unwrap();
    assert_eq!(
        receiver.validate_migration_source(&full, &history),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration history includes a forked log"
        ))),
    );
    receiver
        .validate_migration_source(&older, &before_fork)
        .unwrap();
}

#[test]
fn migration_group_cuts_require_every_concurrent_acl_head() {
    let mut world = World::new(22);
    let (source, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (&parties[0], &parties[1]);
    world.grant(a, alice, &source, bob, Role::Admin, HistoryAccess::Full);
    world.settle();

    world
        .net
        .partition(std::slice::from_ref(a), std::slice::from_ref(b));
    let alice_change = world
        .node(a)
        .set_mailbox(
            alice,
            &source,
            &PeerId(b"first mailbox".to_vec()),
            true,
            idem(2),
            NOW + 2,
        )
        .unwrap();
    let bob_change = world
        .node(b)
        .set_mailbox(
            bob,
            &source,
            &PeerId(b"second mailbox".to_vec()),
            true,
            idem(3),
            NOW + 1,
        )
        .unwrap();
    world.settle();
    world.net.heal();
    world.settle();

    let heads = [&alice_change, &bob_change].map(|id| held_head(&world, a, &source, id));
    let history = MigrationHistory::new(source.clone(), heads.into(), &world.registry).unwrap();
    let policy = electorate(&world, &source, &[alice]);
    let mut both = vec![alice_change.clone(), bob_change];
    both.sort_unstable();
    let complete = proposal(&world, &policy, &history, both);
    let incomplete = proposal(&world, &policy, &history, vec![alice_change]);
    for peer in [a, b] {
        let node = world.node(peer);
        node.validate_migration_source(&complete, &history).unwrap();
        assert_eq!(
            node.validate_migration_source(&incomplete, &history),
            Err(Error::Proto(airc_proto::Error::Invalid(
                "migration history does not match the source ACL frontier",
            ))),
        );
    }
}

#[test]
fn a_late_entry_inside_the_boundary_stays_valid_and_readable_and_none_outside_is_passed_on() {
    let mut world = World::new(30);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (d, dave) = world.add("dave");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.grant(
        &a,
        &alice,
        &source,
        &dave,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&source);
    world.node(&d).join(&source);
    world.settle();
    let early = world.say(&b, &bob, &source, "Early");
    world.settle();
    // A later epoch, so that retention can discard the first one's content.
    let (_, carol) = world.add("carol");
    world.grant(
        &a,
        &alice,
        &source,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    let revoke = world
        .node(&a)
        .revoke(&alice, &source, &carol, idem(2), NOW + 10)
        .unwrap();
    world.settle();
    world
        .node(&a)
        .set_retention(&source, Some(NOW + 10), idem(3))
        .unwrap();
    assert!(world.node(&a).export(&source, &early).is_none());

    let history = MigrationHistory::new(
        source.clone(),
        vec![
            held_head(&world, &a, &source, &revoke),
            held_head(&world, &b, &source, &early),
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
    let (certificate, roster) = certify_group(
        &world,
        &policy,
        &history,
        vec![revoke],
        vec![
            legacy_seat(&world, &alice, MigrationStanding::Creator),
            legacy_seat(&world, &bob, writer),
        ],
        &["alice"],
    );
    // Alice applies the cutover from the headers she kept.
    apply(&mut world, &a, &certificate, &history, &roster, None);
    assert!(world.node(&a).valid_ids(&source).unwrap().contains(&early));
    assert!(
        !world
            .chats(&a, &alice, &source)
            .contains(&"Early".to_owned())
    );

    // Bob has not learned the cutover and writes outside the boundary. Dave
    // syncs only with alice, who holds that entry and does not pass it on.
    pin(&mut world, &d, &policy);
    world
        .net
        .partition(std::slice::from_ref(&d), std::slice::from_ref(&b));
    let outside = world.say(&b, &bob, &source, "Outside");
    world.settle();
    assert!(world.node(&a).export(&source, &outside).is_some());
    assert!(
        !world
            .node(&a)
            .valid_ids(&source)
            .unwrap()
            .contains(&outside)
    );
    assert!(world.node(&d).succession(&source).is_some());
    assert!(world.node(&d).export(&source, &outside).is_none());

    // Retention lifted, the early entry arrives again after the cutover. It
    // is inside the boundary: valid and readable.
    world.net.heal();
    world
        .node(&a)
        .set_retention(&source, None, idem(4))
        .unwrap();
    world.settle();
    assert!(world.node(&a).export(&source, &early).is_some());
    assert!(world.node(&a).valid_ids(&source).unwrap().contains(&early));
    assert!(
        world
            .chats(&a, &alice, &source)
            .contains(&"Early".to_owned())
    );
}
