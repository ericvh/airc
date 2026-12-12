use super::*;

#[test]
fn an_arbiter_reassigns_an_expired_lease_and_readers_converge() {
    let mut world = World::new(40);
    let (a, arbiter) = world.add("arbiter");
    let (b, holder) = world.add("holder");
    let (c, next) = world.add("next");
    let (d, observer) = world.add("observer");
    let observer_spec = Observer {
        identity: observer.clone(),
        kem_key: world.kems[&observer].clone(),
    };
    let channel = world
        .node(&a)
        .create_channel(&arbiter, "ops", &[observer_spec], idem(1), NOW)
        .unwrap();
    let old_chat = world.say(&a, &arbiter, &channel, "before admission");
    for (peer, identity) in [(&b, &holder), (&c, &next)] {
        world.grant(
            &a,
            &arbiter,
            &channel,
            identity,
            Role::Writer,
            HistoryAccess::FromGrant,
        );
        world.node(peer).join(&channel);
    }
    world.node(&d).join(&channel);
    world.settle();
    for peer in [&b, &c] {
        assert!(world.node(peer).export(&channel, &old_chat).is_none());
    }
    let contract = world
        .node(&a)
        .declare(
            &arbiter,
            &channel,
            Declaration {
                name: "build".into(),
                arbiter: arbiter.clone(),
                slots: 1,
                lease_ms: 1_000,
                margin_ms: 100,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    assert_eq!(
        world.node(&d).lease_request(
            &observer,
            &channel,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: false
            },
            idem(3),
            NOW
        ),
        Err(Error::Rejected(Reject::Role))
    );
    // A signed control entry from a reader does not become a lease request.
    world
        .node(&d)
        .author(
            &observer,
            &channel,
            Body::Contract(ContractOp::Request {
                contract: contract.clone(),
                token: "worker".into(),
            }),
            Some(idem(3)),
            NOW,
        )
        .unwrap();
    let first = world
        .node(&b)
        .lease_request(
            &holder,
            &channel,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: false,
            },
            idem(4),
            NOW,
        )
        .unwrap();
    world.settle();
    world.node(&a).tick(NOW);
    world.settle();
    assert_eq!(
        world.node(&d).contracts(&observer, &channel).unwrap()[0].tokens["worker"].leases[0]
            .request,
        first
    );
    assert_eq!(
        world
            .node(&c)
            .lease_release(&next, &channel, &contract, &first, idem(5), NOW),
        Err(Error::Rejected(Reject::Role))
    );

    // A peer can sign an advisory release, but only the arbiter's accepted
    // transition changes the holder's activity.
    world
        .node(&c)
        .author(
            &next,
            &channel,
            Body::Contract(ContractOp::Release {
                contract: contract.clone(),
                request: first.clone(),
            }),
            Some(idem(55)),
            NOW,
        )
        .unwrap();
    world.settle();
    assert!(
        world
            .node(&b)
            .activity_entries(&holder, NOW)
            .unwrap()
            .is_empty()
    );
    let elapsed = world
        .node(&b)
        .activity_entries(&holder, NOW + 1_000)
        .unwrap();
    assert_eq!(elapsed.len(), 1);
    assert_eq!(elapsed[0].preview, ActivityPreview::LeaseExpiredLocally);

    // The first holder disappears. The waiter's request crosses a lossy
    // network while the observer is isolated with the old grant.
    let first_fence =
        world.node(&a).contracts(&arbiter, &channel).unwrap()[0].tokens["worker"].leases[0].counter;
    let offline = world.nodes.remove(&b).unwrap();
    world
        .net
        .partition(std::slice::from_ref(&d), &[a.clone(), c.clone()]);
    world.net.set_drop_per_mille(250);
    world.net.set_duplicate_per_mille(250);
    let second = world
        .node(&c)
        .lease_request(
            &next,
            &channel,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: false,
            },
            idem(5),
            NOW + 100,
        )
        .unwrap();
    for _ in 0..12 {
        world.round();
        world.node(&a).tick(NOW + 999);
        let state = world.node(&a).contracts(&arbiter, &channel).unwrap();
        let token = &state[0].tokens["worker"];
        assert_eq!(token.leases.len(), 1);
        assert_eq!(token.leases[0].request, first);
    }
    assert_eq!(
        world.node(&a).contracts(&arbiter, &channel).unwrap()[0].tokens["worker"].waiting[0]
            .request,
        second
    );
    world.node(&a).tick(NOW + 1_000);
    world.run();
    let current = world.node(&a).contracts(&arbiter, &channel).unwrap();
    let token = &current[0].tokens["worker"];
    assert_eq!(token.leases.len(), 1);
    assert_eq!(token.leases[0].request, second);
    assert!(token.leases[0].counter > first_fence);
    assert!(token.waiting.is_empty());
    assert_eq!(
        world.node(&d).contracts(&observer, &channel).unwrap()[0].tokens["worker"].leases[0]
            .request,
        first
    );

    world.nodes.insert(b.clone(), offline);
    world.net.heal();
    world.settle();
    world.net.set_drop_per_mille(0);
    world.settle();
    for (peer, identity) in [(&b, &holder), (&c, &next), (&d, &observer)] {
        assert_eq!(
            world.node(peer).contracts(identity, &channel).unwrap(),
            current
        );
    }
}

#[test]
fn a_late_reader_reconciles_a_grant_after_getting_its_requesters_fork_proof() {
    let mut world = World::new(736);
    let (channel, parties) = shared_channel(&mut world, &["arbiter", "holder", "next"]);
    let [(a, arbiter), (b, holder), (c, next)] = parties.as_slice() else {
        unreachable!();
    };
    let old_chat = world.say(b, holder, &channel, "before the lease");
    world.settle();
    let contract = world
        .node(a)
        .declare(
            arbiter,
            &channel,
            Declaration {
                name: "ops".into(),
                arbiter: arbiter.clone(),
                slots: 1,
                lease_ms: 1_000,
                margin_ms: 0,
            },
            idem(4),
            NOW,
        )
        .unwrap();
    world.settle();
    let first = world
        .node(b)
        .lease_request(
            holder,
            &channel,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: false,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.settle();
    world.node(a).tick(NOW);
    let second = world
        .node(c)
        .lease_request(
            next,
            &channel,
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
    world.node(a).tick(NOW + 1_000);
    world.settle();
    let before = world.node(a).contracts(arbiter, &channel).unwrap();
    assert_eq!(before[0].tokens["worker"].leases[0].request, second);

    let registry = Registry::default();
    let signed = world.node(b).export(&channel, &old_chat).unwrap();
    let mut replacement = Envelope::open(&signed, &registry).unwrap().envelope;
    replacement.timestamp_ms += 1;
    let proof = Wire::Fork {
        first: signed,
        second: replacement.seal(&key("holder").0, &registry).unwrap(),
    };
    world.inject(b, a, &proof);
    world.settle();
    let (d, reader) = world.add("late");
    world.grant(
        a,
        arbiter,
        &channel,
        &reader,
        Role::Reader,
        HistoryAccess::FromGrant,
    );
    world.node(&d).join(&channel);
    world.settle();

    assert!(world.node(&d).export(&channel, &first).is_none());
    assert!(world.node(&d).forked(&channel).contains(holder));
    let current = world.node(&d).contracts(&reader, &channel).unwrap();
    assert!(current[0].complete);
    assert_eq!(current, world.node(a).contracts(arbiter, &channel).unwrap());
    assert_eq!(current[0].tokens["worker"], before[0].tokens["worker"]);
}

#[test]
fn a_restored_holder_renews_and_a_retried_release_does_not_reopen_the_request() {
    let mut world = World::new(41);
    let (channel, parties) = shared_channel(&mut world, &["arbiter", "holder"]);
    let [(a, arbiter), (b, holder)] = parties.as_slice() else {
        unreachable!()
    };
    let contract = world
        .node(a)
        .declare(
            arbiter,
            &channel,
            Declaration {
                name: "build".into(),
                arbiter: arbiter.clone(),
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
        .node(b)
        .lease_request(
            holder,
            &channel,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: true,
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    world.node(a).tick(NOW);
    world.settle();
    let journal = world.node(b).take_stored();
    let (peer, identity) = world.add("holder");
    assert_eq!((&peer, &identity), (b, holder));
    for record in journal {
        world.node(b).restore(record).unwrap();
    }
    world.node(b).restored();
    assert_eq!(world.node(b).renewing().count(), 1);
    assert!(world.node(b).take_stored().is_empty());
    assert!(
        world
            .node(b)
            .tick_with_idle_deadline(NOW + 500, NOW + 2_500)
    );
    world.settle();
    world.node(a).tick(NOW + 500);
    world.settle();
    let state = world.node(b).contracts(holder, &channel).unwrap();
    let lease = &state[0].tokens["worker"].leases[0];
    assert_eq!((lease.extensions, lease.deadline_ms), (1, NOW + 1_500));

    let release = world
        .node(b)
        .lease_release(holder, &channel, &contract, &request, idem(4), NOW + 600)
        .unwrap();
    world.settle();
    world.node(a).tick(NOW + 600);
    world.settle();
    // A retained contract and token counter no longer need fast ticks.
    assert!(
        !world
            .node(a)
            .tick_with_idle_deadline(NOW + 700, NOW + 2_700)
    );
    assert!(
        world.node(b).contracts(holder, &channel).unwrap()[0].tokens["worker"]
            .leases
            .is_empty()
    );
    assert_eq!(
        world
            .node(b)
            .lease_release(holder, &channel, &contract, &request, idem(4), NOW + 700)
            .unwrap(),
        release
    );
    assert_eq!(
        world
            .node(b)
            .lease_request(
                holder,
                &channel,
                LeaseRequest {
                    contract: &contract,
                    token: "worker",
                    renew: true
                },
                idem(3),
                NOW + 700
            )
            .unwrap(),
        request
    );
    assert_eq!(world.node(b).renewing().count(), 0);
}
