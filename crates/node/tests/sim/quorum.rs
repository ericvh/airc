use super::*;

use airc_proto::{
    Consistency, Decision, Electorate, QuorumClaim, QuorumDeclaration, QuorumKind, QuorumOp,
    QuorumRequest, QuorumStatement, Threshold,
};

#[test]
fn one_equivocating_owner_cannot_certify_conflicting_quorum_grants() {
    let mut world = World::new(775);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dax"]);
    let [(a, alice), (b, bob), (c, carol), (d, dax)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(a, alice, &channel, bob, Role::Admin, HistoryAccess::Full);
    world.settle();
    let contract = world
        .node(a)
        .declare_quorum(
            alice,
            &channel,
            QuorumDeclaration {
                name: "build".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::TwoThirds,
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
    let first = world
        .node(b)
        .request_quorum_lease(
            bob,
            &channel,
            airc_node::QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire("slot".into()),
                auto_renew: false,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    let other = world
        .node(c)
        .request_quorum_lease(
            carol,
            &channel,
            airc_node::QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire("slot".into()),
                auto_renew: false,
            },
            idem(4),
            NOW,
        )
        .unwrap();
    world.settle();
    for (peer, _) in &parties {
        world.node(peer).tick(NOW);
    }
    world.settle();

    world
        .node(a)
        .propose_quorum(alice, &channel, &contract, idem(5), NOW)
        .unwrap();
    world.settle();
    let initial = world.node(a).quorums(alice, &channel).unwrap().remove(0);
    assert_eq!(initial.required, 3);
    let (candidate, picked) = initial.pending.first_key_value().unwrap();
    let mut rival = picked.clone();
    let Decision::Grant { request, .. } = &picked.decision else {
        unreachable!()
    };
    let (holder, request) = if *request == first {
        (carol, other)
    } else {
        (bob, first)
    };
    rival.decision = Decision::Grant {
        request,
        token: "slot".into(),
        holder: holder.clone(),
    };
    let registry = Registry::default();
    let alternative = rival.id(&registry).unwrap();
    world
        .node(d)
        .author(
            dax,
            &channel,
            Body::Quorum(QuorumOp::Propose(rival)),
            Some(idem(6)),
            NOW,
        )
        .unwrap();
    world.settle();
    let visible = world.node(a).quorums(alice, &channel).unwrap().remove(0);
    assert_eq!(visible.pending.len(), 2);
    assert!(visible.final_decisions.is_empty());

    world
        .node(a)
        .acknowledge_quorum(alice, &channel, &contract, candidate, idem(7), NOW)
        .unwrap();
    world
        .node(b)
        .acknowledge_quorum(bob, &channel, &contract, candidate, idem(7), NOW)
        .unwrap();
    world
        .node(c)
        .acknowledge_quorum(carol, &channel, &contract, &alternative, idem(8), NOW)
        .unwrap();
    let mut attestations = Vec::new();
    for (n, decision) in [candidate, &alternative].into_iter().enumerate() {
        let signed = Signed::seal(
            &QuorumStatement {
                channel: channel.clone(),
                signer: dax.clone(),
                position: visible.position.clone(),
                timestamp_ms: NOW,
                claim: QuorumClaim::Acknowledge(decision.clone()),
            },
            &key("dax").0,
            &registry,
        )
        .unwrap();
        let id = world
            .node(d)
            .author(
                dax,
                &channel,
                Body::Quorum(QuorumOp::Attest(signed)),
                Some(idem(10 + n as u64)),
                NOW,
            )
            .unwrap();
        attestations.push(id);
    }
    world.settle();
    for (peer, reader) in &parties {
        let state = world
            .node(peer)
            .quorums(reader, &channel)
            .unwrap()
            .remove(0);
        assert_eq!(state.final_decisions.len(), 1);
        assert_eq!(&state.final_decisions[0].id, candidate);
        assert_eq!(state.leases.len(), 1);
        assert_eq!(state.leases.values().next().unwrap().fence, 1);
        assert!(state.conflicting.is_empty());
        assert_eq!(state.equivocations.len(), 1);
        let evidence = &state.equivocations[0];
        assert_eq!(evidence.owner, *dax);
        assert_ne!(
            evidence.first.open(&registry).unwrap().value.claim,
            evidence.second.open(&registry).unwrap().value.claim
        );
    }

    world.node(b).tick(NOW);
    world.settle();
    // A later envelope fork cuts off one signer, but the detached quorum
    // certificate and the conflicting acknowledgements remain verifiable.
    let signed = world.node(d).export(&channel, &attestations[0]).unwrap();
    let mut branch = Envelope::open(&signed, &registry).unwrap().envelope;
    branch.timestamp_ms += 1;
    world.inject(
        d,
        a,
        &Wire::Fork {
            first: signed,
            second: branch.seal(&key("dax").0, &registry).unwrap(),
        },
    );
    world.settle();
    // A relayed declaration is sufficient when the original is no longer
    // in the declaring author's transferable log.
    let signed = world.node(a).export(&channel, &contract).unwrap();
    let mut branch = Envelope::open(&signed, &registry).unwrap().envelope;
    branch.timestamp_ms += 1;
    world.inject(
        a,
        b,
        &Wire::Fork {
            first: signed,
            second: branch.seal(&key("alice").0, &registry).unwrap(),
        },
    );
    world.settle();
    let (late, reader) = world.add("observer");
    world.grant(
        b,
        bob,
        &channel,
        &reader,
        Role::Reader,
        HistoryAccess::FromGrant,
    );
    world.node(&late).join(&channel);
    world.settle();
    let state = world
        .node(&late)
        .quorums(&reader, &channel)
        .unwrap()
        .remove(0);
    assert_eq!(state.final_decisions.len(), 1);
    assert_eq!(&state.final_decisions[0].id, candidate);
    assert_eq!(state.equivocations[0].owner, *dax);
}

#[test]
fn an_owner_counted_vote_finishes_without_more_input_after_the_deadline() {
    let mut world = World::new(776);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dax"]);
    let [(a, alice), (b, bob), (c, carol), (d, dax)] = parties.as_slice() else {
        unreachable!()
    };
    let vote = world
        .node(a)
        .declare_quorum(
            alice,
            &channel,
            QuorumDeclaration {
                name: "Publish?".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::TwoThirds,
                consistency: Consistency::Strict,
                kind: QuorumKind::Vote {
                    deadline_ms: NOW + 1_000,
                },
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    world
        .node(b)
        .cast_ballot(bob, &channel, &vote, true, idem(3), NOW)
        .unwrap();
    world.settle();
    assert!(
        world.node(a).quorums(alice, &channel).unwrap()[0]
            .outcome
            .is_none()
    );
    for _ in 0..5 {
        for (peer, _) in [(a, alice), (b, bob), (c, carol), (d, dax)] {
            world.node(peer).tick(NOW + 1_000);
            world.settle();
        }
    }
    for (peer, reader) in &parties {
        assert_eq!(
            world.node(peer).quorums(reader, &channel).unwrap()[0].outcome,
            Some(false)
        );
    }
}

#[test]
fn a_quorum_reconfigures_after_old_epoch_leases_expire() {
    let mut world = World::new(777);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dax"]);
    let [(a, alice), (b, bob), ..] = parties.as_slice() else {
        unreachable!()
    };
    let contract = world
        .node(a)
        .declare_quorum(
            alice,
            &channel,
            QuorumDeclaration {
                name: "build".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::TwoThirds,
                consistency: Consistency::Strict,
                kind: QuorumKind::Leases {
                    slots: 1,
                    lease_ms: 1_000,
                    margin_ms: 50,
                },
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    world
        .node(b)
        .request_quorum_lease(
            bob,
            &channel,
            airc_node::QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire("token".into()),
                auto_renew: false,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    let drive = |world: &mut World, peers: &[(PeerId, PublicKey)], time| {
        for _ in 0..5 {
            for (peer, _) in peers {
                world.node(peer).tick(time);
                world.settle();
            }
        }
    };
    drive(&mut world, &parties, NOW);
    let state = world.node(a).quorums(alice, &channel).unwrap().remove(0);
    let grant = state.leases.values().next().unwrap().grant.clone();
    let (e, erin) = world.add("erin");
    world.grant(
        a,
        alice,
        &channel,
        &erin,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.node(&e).join(&channel);
    world.settle();
    assert!(world.node(a).quorums(alice, &channel).unwrap()[0].reconfiguring);
    assert_eq!(
        world.node(b).request_quorum_lease(
            bob,
            &channel,
            airc_node::QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Renew(grant),
                auto_renew: false
            },
            idem(4),
            NOW + 1
        ),
        Err(Error::NoLease)
    );
    drive(&mut world, &parties, NOW + 999);
    assert_eq!(
        world.node(a).quorums(alice, &channel).unwrap()[0]
            .position
            .epoch,
        contract
    );
    drive(&mut world, &parties, NOW + 2_000);
    let state = world.node(&e).quorums(&erin, &channel).unwrap().remove(0);
    assert!(!state.reconfiguring);
    assert!(state.leases.is_empty());
    assert_eq!(state.owners.len(), 5);
    assert_eq!(state.required, 4);
    assert_ne!(state.position.epoch, contract);
    let change = state.final_decisions.last().unwrap();
    assert!(matches!(
        change.proposal.decision,
        Decision::Reconfigure { .. }
    ));
    assert_eq!(change.proposal.position.epoch, contract);
    assert_eq!(state.position.epoch, change.id);
}

#[test]
fn a_certified_electorate_keeps_its_roster_after_an_acl_fork() {
    let mut world = World::new(778);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    world.grant(a, alice, &channel, bob, Role::Admin, HistoryAccess::Full);
    world.settle();
    let (c, carol) = world.add("carol");
    let (d, dax) = world.add("dax");
    let first_admission = world.grant(b, bob, &channel, &carol, Role::Writer, HistoryAccess::Full);
    world.grant(b, bob, &channel, &dax, Role::Writer, HistoryAccess::Full);
    world.node(&c).join(&channel);
    world.node(&d).join(&channel);
    world.settle();
    let (_, reader) = world.add("reader");
    world.grant(
        a,
        alice,
        &channel,
        &reader,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.settle();
    let vote = world
        .node(a)
        .declare_quorum(
            alice,
            &channel,
            QuorumDeclaration {
                name: "Ship?".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::TwoThirds,
                consistency: Consistency::Strict,
                kind: QuorumKind::Vote {
                    deadline_ms: NOW + 2_000,
                },
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    let voters = [(a, alice), (b, bob), (&c, &carol), (&d, &dax)];
    for (peer, identity) in voters {
        world
            .node(peer)
            .cast_ballot(identity, &channel, &vote, true, idem(3), NOW)
            .unwrap();
    }
    world.settle();
    for _ in 0..5 {
        for (peer, _) in voters {
            world.node(peer).tick(NOW);
        }
        world.settle();
    }
    let before = world.node(a).quorums(alice, &channel).unwrap().remove(0);
    assert_eq!(before.outcome, Some(true));
    assert_eq!(before.owners.len(), 4);

    let registry = Registry::default();
    let signed = world.node(b).export(&channel, &first_admission).unwrap();
    let mut other = Envelope::open(&signed, &registry).unwrap().envelope;
    other.timestamp_ms += 1;
    world.inject(
        b,
        a,
        &Wire::Fork {
            first: signed,
            second: other.seal(&key("bob").0, &registry).unwrap(),
        },
    );
    world.settle();
    let after = world.node(a).quorums(alice, &channel).unwrap().remove(0);
    assert_eq!(after.final_decisions, before.final_decisions);
    assert_eq!(after.electorates, before.electorates);
    assert!(after.reconfiguring);
}
