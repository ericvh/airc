//! Unlocks, abandonments, and leases that stop a proposal.

use super::*;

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
        let mut expected = ids.clone();
        expected.sort();
        assert_eq!(abandoned, expected);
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
    let mut expected = ids;
    expected.sort();
    assert_eq!(abandoned, expected);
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
