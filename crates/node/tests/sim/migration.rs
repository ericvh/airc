//! Validate signed cutover boundaries against the normal replica log.

use airc_proto::PROTOCOL_VERSION;
use airc_proto::migration::{
    MigrationCertificate, MigrationHead, MigrationHistory, MigrationOwner, MigrationPolicy,
    MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter,
};

use super::*;

fn held_head(world: &World, peer: &PeerId, channel: &ChannelId, id: &MsgId) -> MigrationHead {
    let envelope = world.nodes[peer]
        .export(channel, id)
        .unwrap()
        .open(&world.registry)
        .unwrap()
        .value;
    MigrationHead {
        author: envelope.author,
        seq: envelope.seq,
        id: id.clone(),
    }
}

fn electorate(world: &World, source: &ChannelId, owners: &[&PublicKey]) -> MigrationPolicy {
    let voters = owners
        .iter()
        .map(|owner| MigrationVoter {
            owner: MigrationOwner::Legacy((*owner).clone()),
            authority: (*owner).clone(),
        })
        .collect();
    MigrationPolicy::new(
        source.clone(),
        u16::try_from(owners.len()).unwrap(),
        0,
        voters,
        &world.registry,
    )
    .unwrap()
}

fn proposal(
    world: &World,
    policy: &MigrationPolicy,
    history: &MigrationHistory,
    acl: Vec<MsgId>,
) -> MigrationProposal {
    let source = history.source();
    let suite = world.registry.get(source.suite()).unwrap();
    let successor_id = suite.hash(&[b"successor"]);
    let successor = if source.is_direct() {
        ChannelId::Direct(successor_id)
    } else {
        ChannelId::Group(successor_id)
    };
    MigrationProposal {
        source: source.clone(),
        policy: policy.id(&world.registry).unwrap(),
        previous: None,
        acl,
        history: history.commitment(&world.registry).unwrap(),
        successor,
        successor_version: PROTOCOL_VERSION,
        roster: suite.hash(&[b"successor roster"]),
    }
}

fn pin(world: &mut World, peer: &PeerId, policy: &MigrationPolicy) {
    let expected = policy.id(&world.registry).unwrap();
    let node = world.node(peer);
    let record = node
        .prepare_migration_policy(&expected, policy)
        .unwrap()
        .unwrap();
    node.restore(record).unwrap();
}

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
    let Body::Sealed(first_body) = &first_signed.open(&world.registry).unwrap().value.body else {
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

fn legacy_seat(world: &World, key: &PublicKey, standing: MigrationStanding) -> MigrationSeat {
    MigrationSeat {
        owner: MigrationOwner::Legacy(key.clone()),
        identity: key.clone(),
        kem_key: world.kems[key].clone(),
        standing,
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
    let template = proposal(&world, &policy, &history, vec![grant.clone()]);
    let successor = template.successor.clone();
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
        let roster = MigrationRoster::new(successor.clone(), seats, &world.registry)
            .map_err(|error| error.to_string())?;
        let proposal = MigrationProposal {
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
    other_key[2].identity = carol.clone();
    assert!(check(&mut world, other_key).is_err());

    // The roster must be the one the proposal commits to.
    let roster = MigrationRoster::new(successor.clone(), seats.clone(), &world.registry).unwrap();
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
