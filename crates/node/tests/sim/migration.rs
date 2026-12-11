//! Validate signed cutover boundaries against the normal replica log.

use airc_proto::MAX_ENVELOPE_VERSION;
use airc_proto::migration::{
    MigrationCertificate, MigrationHead, MigrationHistory, MigrationOwner, MigrationPolicy,
    MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter,
    SuccessorTerms,
};

fn terms(name: &str) -> SuccessorTerms {
    SuccessorTerms {
        name: name.into(),
        nonce: [3; 16],
        max_hops: airc_proto::limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: 0,
    }
}

use super::*;

pub(super) fn held_head(
    world: &World,
    peer: &PeerId,
    channel: &ChannelId,
    id: &MsgId,
) -> MigrationHead {
    super::common::head_of(&world.nodes[peer], channel, id, &world.registry)
}

pub(super) fn electorate(
    world: &World,
    source: &ChannelId,
    owners: &[&PublicKey],
) -> MigrationPolicy {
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
        successor_version: MAX_ENVELOPE_VERSION,
        roster: suite.hash(&[b"successor roster"]),
    }
}

pub(super) fn pin(world: &mut World, peer: &PeerId, policy: &MigrationPolicy) {
    let node = world.nodes.get_mut(peer).unwrap();
    super::common::pin_policy(node, policy, &world.registry);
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

pub(super) fn legacy_seat(
    world: &World,
    key: &PublicKey,
    standing: MigrationStanding,
) -> MigrationSeat {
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

/// Certifies a cutover of `source` by the single legacy voter `voter` to a
/// group successor seating `seats`, and applies it on `peer`.
pub(super) fn certify_group(
    world: &World,
    policy: &MigrationPolicy,
    history: &MigrationHistory,
    acl: Vec<MsgId>,
    seats: Vec<MigrationSeat>,
    voters: &[&str],
) -> (MigrationCertificate, MigrationRoster) {
    let roster = MigrationRoster::group(terms("Successor"), seats, &world.registry).unwrap();
    let mut proposal = proposal(world, policy, history, acl);
    proposal.successor = roster.successor().clone();
    proposal.roster = roster.commitment(&world.registry).unwrap();
    let secrets: Vec<SecretKey> = voters.iter().map(|name| key(name).0).collect();
    let certificate = super::common::certify(proposal, policy, &secrets, &world.registry);
    (certificate, roster)
}

pub(super) fn apply(
    world: &mut World,
    peer: &PeerId,
    certificate: &MigrationCertificate,
    history: &MigrationHistory,
    roster: &MigrationRoster,
    bootstrap: Option<&airc_proto::migration::MigrationBootstrap>,
) {
    super::common::apply(world.node(peer), certificate, history, roster, bootstrap);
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
fn a_drafted_proposal_certifies_and_an_entry_outside_its_boundary_is_resent_once() {
    use airc_node::{ChannelTerms, SuccessorDraft};

    let mut world = World::new(33);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    world.say(&b, &bob, &source, "Inside the boundary");
    world.settle();

    // The first policy names the creator, the one original anchor, with a
    // threshold of one; a proposal needs it pinned.
    let policy = world
        .node(&a)
        .draft_migration_policy(&source, &BTreeMap::new(), None, 0)
        .unwrap();
    assert_eq!(policy.threshold(), 1);
    assert_eq!(policy.voters().len(), 1);
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    assert!(
        world
            .node(&a)
            .propose_migration(&alice, &source, &draft)
            .is_err()
    );
    for peer in [&a, &b] {
        pin(&mut world, peer, &policy);
    }
    let drafted = world
        .node(&a)
        .propose_migration(&alice, &source, &draft)
        .unwrap();
    assert_eq!(drafted.history.heads().len(), 2);
    assert_eq!(drafted.roster.seats().len(), 2);
    // Another replica checks the same draft before voting.
    world
        .node(&b)
        .validate_migration_source(&drafted.proposal, &drafted.history)
        .unwrap();
    world
        .node(&b)
        .validate_migration_roster(&bob, &drafted.proposal, &drafted.roster)
        .unwrap();

    // Bob writes once more before the cutover is applied.
    let late = world.say(&b, &bob, &source, "Outside the boundary");
    let vote = drafted
        .proposal
        .endorse(
            &drafted.proposal.policy,
            &policy,
            &key("alice").0,
            &world.registry,
        )
        .unwrap();
    let certificate = MigrationCertificate::new(drafted.proposal.clone(), vec![vote]).unwrap();
    for peer in [a.clone(), b.clone()] {
        let node = world.node(&peer);
        node.take_addressed_changes();
        node.take_stream_invalidations();
        apply(
            &mut world,
            &peer,
            &certificate,
            &drafted.history,
            &drafted.roster,
            None,
        );
        let node = world.node(&peer);
        node.take_addressed_changes();
        assert_eq!(node.take_stream_invalidations(), [source.clone()].into());
    }
    assert!(
        world
            .node(&a)
            .pending_resends(&alice, &source)
            .unwrap()
            .is_empty()
    );
    let pending = world.node(&b).pending_resends(&bob, &source).unwrap();
    assert_eq!(
        pending.iter().map(|item| &item.id).collect::<Vec<_>>(),
        [&late]
    );
    assert_eq!(world.chats(&b, &bob, &source), ["Inside the boundary"]);

    let successor = world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap()
        .unwrap();
    world.node(&b).join(&successor);
    world.settle();
    let (to, first) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(to, successor);
    let (_, again) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(first, again);
    assert!(world.node(&b).resend(&bob, &source, &first, NOW).is_err());
    world.settle();
    assert_eq!(
        world.chats(&a, &alice, &successor),
        ["Outside the boundary"]
    );
}

/// A proposal fixed at the source frontier before the owner applies it.
pub(super) struct DraftedCutover {
    author: PeerId,
    policy: MigrationPolicy,
    pub(super) draft: airc_node::MigrationDraft,
}

impl DraftedCutover {
    pub(super) fn new(
        world: &mut World,
        peer: &PeerId,
        owner: &PublicKey,
        source: &ChannelId,
    ) -> Self {
        let policy = world
            .node(peer)
            .draft_migration_policy(source, &BTreeMap::new(), None, 0)
            .unwrap();
        pin(world, peer, &policy);
        let draft = world
            .node(peer)
            .propose_migration(
                owner,
                source,
                &airc_node::SuccessorDraft {
                    suite: source.suite(),
                    name: "successor".into(),
                    terms: airc_node::ChannelTerms::default(),
                },
            )
            .unwrap();
        Self {
            author: peer.clone(),
            policy,
            draft,
        }
    }

    pub(super) fn certificate(
        &self,
        signer: &SecretKey,
        registry: &Registry,
    ) -> MigrationCertificate {
        common::certify(
            self.draft.proposal.clone(),
            &self.policy,
            [signer],
            registry,
        )
    }

    pub(super) fn apply(
        self,
        world: &mut World,
        signer: &SecretKey,
        peers: &[&PeerId],
    ) -> ChannelId {
        let certificate = self.certificate(signer, &world.registry);
        for peer in peers {
            if **peer != self.author {
                pin(world, peer, &self.policy);
            }
            apply(
                world,
                peer,
                &certificate,
                &self.draft.history,
                &self.draft.roster,
                None,
            );
        }
        self.draft.roster.successor().clone()
    }
}

/// Drafts at the current frontier, then applies and starts the successor.
/// `before_apply` can create entries outside the proposed boundary.
fn cut_over_drafted(
    world: &mut World,
    a: &PeerId,
    alice: &PublicKey,
    source: &ChannelId,
    peers: &[&PeerId],
    before_apply: impl FnOnce(&mut World),
) -> airc_node::Result<Option<ChannelId>> {
    let drafted = DraftedCutover::new(world, a, alice, source);
    before_apply(world);
    let successor = drafted.apply(world, &key("alice").0, peers);
    let now = world.now_ms;
    let activated = world.node(a).activate_successor(alice, source, now)?;
    if let Some(id) = &activated {
        assert_eq!(id, &successor);
    }
    Ok(activated)
}

#[test]
fn a_resent_attachment_is_published_again_and_opens_in_the_successor_without_its_source() {
    use airc_node::AttachmentUpload;

    let mut world = World::new(34);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    for (peer, identity) in [(&b, &bob), (&c, &carol)] {
        world.grant(
            &a,
            &alice,
            &source,
            identity,
            Role::Writer,
            HistoryAccess::Full,
        );
        world.node(peer).join(&source);
    }
    world.settle();
    world.say(&b, &bob, &source, "Inside the boundary");
    world.settle();

    // Bob attaches a file of three pieces after the proposal is drafted:
    // the message and its pieces fall outside the boundary.
    let bytes: Vec<u8> = (0..2 * airc_proto::limits::BLOB_CHUNK_BYTES + 100)
        .map(|i| (i % 251) as u8)
        .collect();
    let mut late = None;
    let successor = cut_over_drafted(&mut world, &a, &alice, &source, &[&a, &b, &c], |world| {
        let message = world
            .node(&b)
            .attach(
                &bob,
                &source,
                AttachmentUpload {
                    sub: None,
                    reply_to: None,
                    content: Content::text("Report attached"),
                    bytes: &bytes,
                    media_type: "application/octet-stream".into(),
                    name: Some("report.bin".into()),
                    idem: idem(2),
                },
                NOW,
            )
            .unwrap();
        late = Some(message);
    })
    .unwrap()
    .unwrap();
    let late = late.unwrap();
    let pending = world.node(&b).pending_resends(&bob, &source).unwrap();
    assert_eq!(
        pending.iter().map(|item| &item.id).collect::<Vec<_>>(),
        [&late]
    );
    let original = pending[0].body.content().unwrap().attachments[0].clone();
    assert_eq!(original.pieces.len(), 3);

    for peer in [&b, &c] {
        world.node(peer).join(&successor);
    }
    world.settle();
    // Carol is offline while Bob resends.
    let carol_node = world.nodes.remove(&c).unwrap();
    // A resend refused after its files are read writes no piece.
    world.node(&b).take_stored();
    world
        .node(&b)
        .hold_signing(airc_node::HoldReason::OlderJournal, [], NOW);
    world.node(&b).take_stored();
    assert_eq!(
        world.node(&b).resend(&bob, &source, &late, NOW),
        Err(airc_node::Error::SigningHeld)
    );
    assert!(world.node(&b).take_stored().is_empty());
    world.node(&b).release_signing(None);
    let (to, resent) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(to, successor);
    let (_, again) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(resent, again);
    world.settle();
    // Bob goes offline; Carol comes back and syncs with Alice alone.
    let bob_node = world.nodes.remove(&b).unwrap();
    world.nodes.insert(c.clone(), carol_node);
    world.settle();
    let item = world
        .node(&c)
        .read(&carol, &successor, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|item| item.id == resent)
        .unwrap();
    let reference = item.body.content().unwrap().attachments[0].clone();
    assert_eq!(reference.size, original.size);
    assert_eq!(reference.name.as_deref(), Some("report.bin"));
    assert!(
        reference
            .pieces
            .iter()
            .all(|piece| !original.pieces.contains(piece))
    );
    let file = world
        .node(&c)
        .attachment(&carol, &successor, &resent, &reference.hash)
        .unwrap();
    assert_eq!(file.bytes, bytes);
    world.nodes.insert(b.clone(), bob_node);
}

#[test]
fn a_resend_whose_pieces_are_missing_fails_and_writes_nothing() {
    use airc_node::AttachmentUpload;

    let mut world = World::new(35);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    let bytes = vec![7u8; airc_proto::limits::BLOB_CHUNK_BYTES + 1];
    let mut late = None;
    let successor = cut_over_drafted(&mut world, &a, &alice, &source, &[&a, &b], |world| {
        let message = world
            .node(&b)
            .attach(
                &bob,
                &source,
                AttachmentUpload {
                    sub: None,
                    reply_to: None,
                    content: Content::text("With a file"),
                    bytes: &bytes,
                    media_type: "application/octet-stream".into(),
                    name: None,
                    idem: idem(3),
                },
                NOW,
            )
            .unwrap();
        late = Some(message.clone());
        // Bob's node restarts from a journal that kept the message and the
        // header of its first piece, without the piece's body.
        let first_piece = world
            .node(&b)
            .read(&bob, &source, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .find(|item| item.id == message)
            .unwrap()
            .body
            .content()
            .unwrap()
            .attachments[0]
            .pieces[0]
            .clone();
        let records = world.node(&b).take_stored();
        let mut restored = Node::new(
            world.registry.clone(),
            b.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"bob restored")),
        );
        restored
            .add_identity(key("bob").0, kem("bob").0, &[], NOW)
            .unwrap();
        for record in records {
            let record = match record.envelope() {
                Some(signed)
                    if airc_proto::Envelope::open(signed, &world.registry)
                        .unwrap()
                        .id
                        == first_piece =>
                {
                    Stored::Envelope(airc_proto::Envelope::detach(signed).unwrap())
                }
                _ => record,
            };
            restored.restore(record).unwrap();
        }
        restored.restored();
        world.nodes.insert(b.clone(), restored);
    })
    .unwrap()
    .unwrap();
    let late = late.unwrap();
    // No peer is reached: the body of the piece stays missing.
    let restored = world.node(&b);
    restored.join(&successor);
    assert_eq!(restored.pending_resends(&bob, &source).unwrap().len(), 1);
    restored.take_stored();
    let error = restored.resend(&bob, &source, &late, NOW).unwrap_err();
    assert!(
        matches!(error, airc_node::Error::MissingAttachment(_)),
        "{error}"
    );
    assert!(restored.take_stored().is_empty());
    assert!(
        restored
            .read(&bob, &successor, 0, usize::MAX)
            .map_or(true, |items| items
                .iter()
                .all(|item| !matches!(&item.body, Body::Chat { .. })))
    );
}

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

#[test]
fn split_votes_unlock_by_a_joint_abandonment_and_then_certify_once() {
    use airc_proto::migration::{MigrationAbandonment, MigrationUnlock};

    let mut world = World::new(37);
    let (a, alice) = world.add("alice");
    let (o, supervisor) = world.add("supervisor");
    let observer = Observer {
        identity: supervisor.clone(),
        kem_key: world.kems[&supervisor].clone(),
    };
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[observer], idem(1), NOW)
        .unwrap();
    let (_, bob) = world.add("bob");
    let grant = world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&o).join(&source);
    world.settle();
    let said = world.say(&a, &alice, &source, "Before the split");
    world.settle();

    // Two owners, both votes needed: as in a direct channel.
    let policy = electorate(&world, &source, &[&alice, &supervisor]);
    for peer in [&a, &o] {
        pin(&mut world, peer, &policy);
    }
    let history = MigrationHistory::new(
        source.clone(),
        vec![held_head(&world, &a, &source, &said)],
        &world.registry,
    )
    .unwrap();
    let acl = vec![grant];
    let seats = vec![
        legacy_seat(&world, &alice, MigrationStanding::Creator),
        legacy_seat(&world, &supervisor, MigrationStanding::Observer),
    ];
    let candidate = |name: &str| {
        let roster = MigrationRoster::group(terms(name), seats.clone(), &world.registry).unwrap();
        let mut drafted = proposal(&world, &policy, &history, acl.clone());
        drafted.successor = roster.successor().clone();
        drafted.roster = roster.commitment(&world.registry).unwrap();
        (drafted, roster)
    };
    let (first, first_roster) = candidate("First");
    let (second, _) = candidate("Second");
    let (third, third_roster) = candidate("Third");
    let vote = |world: &mut World,
                peer: &PeerId,
                me: &PublicKey,
                name: &str,
                (proposal, roster): (&MigrationProposal, &MigrationRoster)| {
        let secret = key(name).0;
        let replica = world.node(peer);
        replica.validate_migration_source(proposal, &history)?;
        replica.validate_migration_roster(me, proposal, roster)?;
        if let Some(lock) = replica.prepare_migration_vote(proposal, &secret)? {
            replica.restore(lock)?;
        }
        replica.endorse_migration(proposal, &secret)
    };
    let second_roster = candidate("Second").1;

    // The votes split: each owner is locked to its own proposal, and
    // neither proposal reaches both votes.
    let alice_first = vote(&mut world, &a, &alice, "alice", (&first, &first_roster)).unwrap();
    vote(
        &mut world,
        &o,
        &supervisor,
        "supervisor",
        (&second, &second_roster),
    )
    .unwrap();
    for (peer, me, name, other) in [
        (&a, &alice, "alice", (&second, &second_roster)),
        (&o, &supervisor, "supervisor", (&first, &first_roster)),
        (&a, &alice, "alice", (&third, &third_roster)),
    ] {
        assert!(vote(&mut world, peer, me, name, other).is_err());
    }
    let alone = MigrationCertificate::new(first.clone(), vec![alice_first.clone()]).unwrap();
    assert!(world.node(&a).verify_migration_certificate(&alone).is_err());

    // Each owner signs the abandonment of both proposals after committing
    // it to its store.
    let ids = vec![
        first.id(&world.registry).unwrap(),
        second.id(&world.registry).unwrap(),
    ];
    let abandonment = MigrationAbandonment::new(
        source.clone(),
        policy.id(&world.registry).unwrap(),
        ids.clone(),
        &world.registry,
    )
    .unwrap();
    let signatures: Vec<_> = [(&a, "alice"), (&o, "supervisor")]
        .into_iter()
        .map(|(peer, name)| {
            let secret = key(name).0;
            let replica = world.node(peer);
            assert!(
                replica
                    .endorse_migration_abandonment(&abandonment, &secret)
                    .is_err()
            );
            let record = replica
                .prepare_migration_abandonment(&abandonment, &secret)
                .unwrap()
                .unwrap();
            replica.restore(record).unwrap();
            assert_eq!(
                replica
                    .prepare_migration_abandonment(&abandonment, &secret)
                    .unwrap(),
                None
            );
            replica
                .endorse_migration_abandonment(&abandonment, &secret)
                .unwrap()
        })
        .collect();
    // One signature unlocks nothing; the locks still hold.
    let partial = MigrationUnlock::new(abandonment.clone(), signatures[..1].to_vec()).unwrap();
    assert!(world.node(&a).prepare_migration_unlock(&partial).is_err());
    assert!(vote(&mut world, &a, &alice, "alice", (&third, &third_roster)).is_err());

    // Both signatures unlock both locks on every replica that keeps the
    // unlock.
    let unlock = MigrationUnlock::new(abandonment, signatures).unwrap();
    for peer in [&a, &o] {
        let replica = world.node(peer);
        let record = replica.prepare_migration_unlock(&unlock).unwrap().unwrap();
        replica.restore(record).unwrap();
        assert_eq!(replica.prepare_migration_unlock(&unlock).unwrap(), None);
        let mut abandoned = replica.abandoned_migrations(&source);
        abandoned.sort();
        assert_eq!(abandoned, ids);
    }
    // No owner votes for an abandoned proposal again.
    assert!(
        vote(
            &mut world,
            &o,
            &supervisor,
            "supervisor",
            (&first, &first_roster)
        )
        .is_err()
    );
    assert!(vote(&mut world, &a, &alice, "alice", (&second, &second_roster)).is_err());
    // A certificate of an abandoned proposal, made with a key that ignored
    // its store, is refused: each of its votes is covered by an abandonment.
    let forged_vote = first
        .endorse(
            &first.policy,
            &policy,
            &key("supervisor").0,
            &world.registry,
        )
        .unwrap();
    let forged = MigrationCertificate::new(first.clone(), vec![alice_first, forged_vote]).unwrap();
    for peer in [&a, &o] {
        assert!(
            world
                .node(peer)
                .verify_migration_certificate(&forged)
                .is_err()
        );
    }

    // The owners agree on a third proposal: one certificate forms and
    // applies.
    let alice_third = vote(&mut world, &a, &alice, "alice", (&third, &third_roster)).unwrap();
    let supervisor_third = vote(
        &mut world,
        &o,
        &supervisor,
        "supervisor",
        (&third, &third_roster),
    )
    .unwrap();
    let certificate =
        MigrationCertificate::new(third.clone(), vec![alice_third, supervisor_third]).unwrap();
    apply(&mut world, &a, &certificate, &history, &third_roster, None);
    world.settle();
    let succession = world.node(&o).succession(&source).unwrap();
    assert_eq!(succession.successor, *third_roster.successor());
    assert!(!succession.disputed);
    // An unlock that would abandon an applied proposal comes too late.
    let late = MigrationAbandonment::new(
        source.clone(),
        policy.id(&world.registry).unwrap(),
        vec![third.id(&world.registry).unwrap()],
        &world.registry,
    )
    .unwrap();
    let late_votes = [(&a, "alice"), (&o, "supervisor")]
        .into_iter()
        .map(|(peer, name)| {
            let secret = key(name).0;
            let replica = world.node(peer);
            let record = replica
                .prepare_migration_abandonment(&late, &secret)
                .unwrap()
                .unwrap();
            replica.restore(record).unwrap();
            replica
                .endorse_migration_abandonment(&late, &secret)
                .unwrap()
        })
        .collect();
    let late = MigrationUnlock::new(late, late_votes).unwrap();
    assert!(world.node(&o).prepare_migration_unlock(&late).is_err());

    // A checkpoint keeps the abandonments and the unlock.
    let checkpoint = world.node(&o).checkpoint().unwrap();
    let mut restarted = Node::new(
        Registry::default(),
        o.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored unlock")),
    );
    restarted
        .add_identity(key("supervisor").0, kem("supervisor").0, &[], NOW)
        .unwrap();
    restarted.restore_checkpoint(&checkpoint).unwrap();
    let mut abandoned = restarted.abandoned_migrations(&source);
    abandoned.sort();
    assert_eq!(abandoned, ids);
    assert!(
        restarted
            .prepare_migration_vote(&first, &key("supervisor").0)
            .is_err()
    );
}

#[test]
fn a_lease_whose_arbiter_is_gone_stays_in_the_source_when_the_voter_leaves_it() {
    use airc_node::{ChannelTerms, ContractPrecondition, SuccessorDraft};

    let mut world = World::new(41);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.grant(
        &a,
        &alice,
        &source,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    for peer in [&b, &c] {
        world.node(peer).join(&source);
    }
    world.settle();
    // Carol arbitrates a lock; bob holds it, and releases it.
    let contract = world
        .node(&a)
        .declare(
            &alice,
            &source,
            Declaration {
                name: "lock".into(),
                arbiter: carol.clone(),
                slots: 1,
                lease_ms: 1_000,
                margin_ms: 100,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    let request = world
        .node(&b)
        .lease_request(
            &bob,
            &source,
            LeaseRequest {
                contract: &contract,
                token: "lock",
                renew: false,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    world.node(&c).tick(NOW);
    world.settle();
    world
        .node(&b)
        .lease_release(&bob, &source, &contract, &request, idem(4), NOW)
        .unwrap();
    world.settle();
    // Carol's node is gone: only the arbiter ends a lease, so the lease
    // stays, released and past its deadline, with no way to end it.
    let state = &world.node(&a).contracts(&alice, &source).unwrap()[0];
    assert_eq!(state.tokens["lock"].leases.len(), 1);
    assert!(state.tokens["lock"].leases[0].released.is_some());
    world.say(&a, &alice, &source, "Before the cutover");
    world.settle();

    let policy = electorate(&world, &source, &[&alice]);
    pin(&mut world, &a, &policy);
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    // By default the unsettled lease stops the proposal and the vote.
    let refused = Err(Error::Proto(airc_proto::Error::Invalid(
        "migration source has a contract with a lease or a waiting request",
    )));
    assert_eq!(
        world
            .node(&a)
            .propose_migration(&alice, &source, &draft)
            .map(|_| ()),
        refused
    );
    // A voter that leaves the contract in the source can propose and vote.
    let airc_node::MigrationDraft {
        proposal: drafted,
        history,
        roster,
    } = world
        .node(&a)
        .propose_migration_under(&alice, &source, &draft, ContractPrecondition::LeftInSource)
        .unwrap();
    assert_eq!(
        world
            .node(&a)
            .validate_migration_roster(&alice, &drafted, &roster),
        refused
    );
    world
        .node(&a)
        .validate_migration_roster_under(
            &alice,
            &drafted,
            &roster,
            ContractPrecondition::LeftInSource,
        )
        .unwrap();
    let certificate = super::common::certify(drafted, &policy, &[key("alice").0], &world.registry);
    apply(&mut world, &a, &certificate, &history, &roster, None);
    let succession = world.node(&a).succession(&source).unwrap();
    assert_eq!(succession.successor, *roster.successor());
    // The contract ends with the source: carol, back, writes no grant or
    // end there, and the lease state is the one at the boundary.
    world.settle();
    world.node(&c).tick(NOW + 10_000);
    world.settle();
    let state = &world.node(&a).contracts(&alice, &source).unwrap()[0];
    assert_eq!(state.tokens["lock"].leases.len(), 1);
}

#[test]
fn a_quorum_lease_request_stops_a_proposal_unless_the_voter_leaves_it() {
    use airc_node::{ChannelTerms, ContractPrecondition, QuorumLeaseRequest, SuccessorDraft};
    use airc_proto::{
        Consistency, Electorate, QuorumDeclaration, QuorumKind, QuorumRequest, Threshold,
    };

    let mut world = World::new(43);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    let contract = world
        .node(&a)
        .declare_quorum(
            &alice,
            &source,
            QuorumDeclaration {
                name: "lock".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::Unanimous,
                consistency: Consistency::Strict,
                kind: QuorumKind::Leases {
                    slots: 1,
                    lease_ms: 5_000,
                    margin_ms: 50,
                },
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    world
        .node(&b)
        .request_quorum_lease(
            &bob,
            &source,
            QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire("lock".into()),
                auto_renew: false,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    let policy = electorate(&world, &source, &[&alice]);
    pin(&mut world, &a, &policy);
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    // The request waits for a certified grant: a quorum contract counts as
    // an arbiter contract does.
    assert_eq!(
        world
            .node(&a)
            .propose_migration(&alice, &source, &draft)
            .map(|_| ()),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "migration source has a contract with a lease or a waiting request"
        )))
    );
    world
        .node(&a)
        .propose_migration_under(&alice, &source, &draft, ContractPrecondition::LeftInSource)
        .unwrap();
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

#[test]
fn an_unlock_refuses_to_abandon_a_proposal_that_reached_its_threshold() {
    use airc_proto::migration::{MigrationAbandonment, MigrationUnlock};

    let mut world = World::new(53);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let suite = world
        .registry
        .get(airc_crypto::suites::Classic::ID)
        .unwrap();
    let source = ChannelId::Group(suite.hash(&[b"two of three source"]));
    // Two of three votes certify.
    let voters = [&alice, &bob, &carol]
        .into_iter()
        .map(|owner| MigrationVoter {
            owner: MigrationOwner::Legacy(owner.clone()),
            authority: owner.clone(),
        })
        .collect();
    let policy = MigrationPolicy::new(source.clone(), 2, 0, voters, &world.registry).unwrap();
    let candidate = |label: &[u8]| MigrationProposal {
        source: source.clone(),
        policy: policy.id(&world.registry).unwrap(),
        previous: None,
        acl: vec![MsgId(suite.hash(&[b"acl"]))],
        history: suite.hash(&[label]),
        successor: ChannelId::Group(suite.hash(&[b"successor", label])),
        successor_version: MAX_ENVELOPE_VERSION,
        roster: suite.hash(&[b"roster", label]),
    };
    let (first, second) = (candidate(b"first"), candidate(b"second"));
    let vote = |world: &mut World, peer: &PeerId, name: &str, proposal: &MigrationProposal| {
        let secret = key(name).0;
        let node = world.node(peer);
        if let Some(lock) = node.prepare_migration_vote(proposal, &secret).unwrap() {
            node.restore(lock).unwrap();
        }
        node.endorse_migration(proposal, &secret).unwrap()
    };
    for peer in [&a, &b, &c] {
        pin(&mut world, peer, &policy);
    }
    // Alice and bob vote for the first proposal, carol for the second: the
    // first one has its threshold, and its certificate can be assembled.
    vote(&mut world, &a, "alice", &first);
    vote(&mut world, &b, "bob", &first);
    vote(&mut world, &c, "carol", &second);
    let abandonment = MigrationAbandonment::new(
        source.clone(),
        policy.id(&world.registry).unwrap(),
        vec![
            first.id(&world.registry).unwrap(),
            second.id(&world.registry).unwrap(),
        ],
        &world.registry,
    )
    .unwrap();
    let signatures: Vec<_> = [(&a, "alice"), (&b, "bob"), (&c, "carol")]
        .into_iter()
        .map(|(peer, name)| {
            let secret = key(name).0;
            let node = world.node(peer);
            let record = node
                .prepare_migration_abandonment(&abandonment, &secret)
                .unwrap()
                .unwrap();
            node.restore(record).unwrap();
            node.endorse_migration_abandonment(&abandonment, &secret)
                .unwrap()
        })
        .collect();
    // Each signature declares its signer's lock.
    assert_eq!(
        signatures[0].locked(),
        Some(&first.id(&world.registry).unwrap())
    );
    let unlock = MigrationUnlock::new(abandonment, signatures).unwrap();
    assert_eq!(
        world.node(&a).prepare_migration_unlock(&unlock),
        Err(Error::Proto(airc_proto::Error::Invalid(
            "an abandoned migration proposal may already have its threshold of votes"
        )))
    );
}
