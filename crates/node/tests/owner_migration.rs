//! Migration of channels whose owners rotate or recover: bootstrap from
//! enrolled owners, successor rosters, history keys for a recovered owner,
//! and history archives.

mod common;

use airc_crypto::{SecretKey, SeededEntropy, suites};
use airc_node::{Node, Stored};
use airc_proto::owner::{OwnerChange, OwnerId, OwnerKeys, RecoveryPolicy};
use airc_proto::{Body, Content, HistoryAccess, IdemKey, Role, limits};

use common::*;

#[test]
fn a_retired_voter_cannot_sign_again_but_its_certificate_remains_verifiable() {
    use airc_proto::migration::{
        MigrationCertificate, MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter,
    };
    use airc_proto::{ChannelId, MsgId};

    let f = Enrollment::new();
    let suite = f.registry.get(suites::Classic::ID).unwrap();
    let source = ChannelId::Group(suite.hash(&[b"source group"]));
    let policy = MigrationPolicy::new(
        source.clone(),
        1,
        0,
        vec![MigrationVoter {
            owner: MigrationOwner::Enrolled(f.pin.clone()),
            authority: f.owner.keys.signing.clone(),
        }],
        &f.registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source,
        policy: policy.id(&f.registry).unwrap(),
        previous: None,
        acl: vec![MsgId(suite.hash(&[b"source ACL"]))],
        history: suite.hash(&[b"history"]),
        successor: ChannelId::Group(suite.hash(&[b"successor"])),
        successor_version: airc_proto::PROTOCOL_VERSION,
        roster: suite.hash(&[b"roster"]),
    };
    let mut node = contact_replica();
    node.pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    let pin = node
        .prepare_migration_policy(&proposal.policy, &policy)
        .unwrap()
        .unwrap();
    node.restore(pin).unwrap();
    let lock = node
        .prepare_migration_vote(&proposal, &f.owner.secret)
        .unwrap()
        .unwrap();
    node.restore(lock).unwrap();
    let vote = node.endorse_migration(&proposal, &f.owner.secret).unwrap();
    let certificate = MigrationCertificate::new(proposal.clone(), vec![vote]).unwrap();

    let successor = f.classic(4);
    node.pin_owner(f.pin.clone(), &f.recovered(&successor))
        .unwrap();
    assert!(
        node.prepare_migration_policy(&proposal.policy, &policy)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        node.endorse_migration(&proposal, &f.owner.secret),
        Err(airc_node::Error::UnavailableSigner)
    );
    assert!(
        node.prepare_migration_vote(&proposal, &successor.secret)
            .is_err()
    );
    assert_eq!(
        node.verify_migration_certificate(&certificate).unwrap(),
        proposal.id(&f.registry).unwrap(),
    );
}

#[test]
fn group_bootstrap_uses_the_genesis_owner_and_observer_across_recovery() {
    use airc_proto::Observer;
    use airc_proto::migration::{
        MigrationApproval, MigrationBootstrap, MigrationOwner, MigrationPolicy, MigrationVoter,
    };

    let f = Enrollment::new();
    let creator = f.classic(63);
    let observer = f.classic(64);
    let recovered = Identity::from_seed(&f.registry, suites::PostQuantum::ID, 65);
    let mut node = contact_replica();
    let creator_key = node
        .add_identity(
            creator.secret.clone(),
            creator.kem.clone(),
            &[f.delegated(&f.owner, &creator)],
            1,
        )
        .unwrap();
    let source = node
        .create_channel(
            &creator_key,
            "source",
            &[Observer {
                identity: observer.keys.signing.clone(),
                kem_key: observer.keys.encapsulation.clone(),
            }],
            IdemKey([90; 16]),
            1,
        )
        .unwrap();
    node.pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();

    let anchor = &f.owner.keys.signing;
    let observer_key = &observer.keys.signing;
    let voters = vec![
        MigrationVoter {
            owner: MigrationOwner::Enrolled(f.pin.clone()),
            authority: recovered.keys.signing.clone(),
        },
        MigrationVoter {
            owner: MigrationOwner::Legacy(observer_key.clone()),
            authority: observer_key.clone(),
        },
    ];
    let policy = MigrationPolicy::new(source.clone(), 2, 0, voters.clone(), &f.registry).unwrap();
    let mut substituted = voters;
    substituted[0].owner = MigrationOwner::Legacy(creator_key.clone());
    let outsider_policy =
        MigrationPolicy::new(source.clone(), 2, 0, substituted, &f.registry).unwrap();
    assert!(
        node.prepare_migration_approval(&outsider_policy, &creator_key, &creator.secret)
            .is_err()
    );
    assert!(
        node.prepare_migration_approval(&policy, anchor, &creator.secret)
            .is_err()
    );

    let lock = node
        .prepare_migration_approval(&policy, anchor, &f.owner.secret)
        .unwrap()
        .unwrap();
    assert!(node.checkpoint().is_err());
    assert!(
        node.endorse_migration_bootstrap(&policy, anchor, &f.owner.secret)
            .is_err()
    );
    node.restore(lock).unwrap();
    let former = node
        .endorse_migration_bootstrap(&policy, anchor, &f.owner.secret)
        .unwrap();
    assert!(
        node.prepare_migration_approval(&policy, observer_key, &observer.secret)
            .unwrap()
            .is_none()
    );
    let observation = node
        .endorse_migration_bootstrap(&policy, observer_key, &observer.secret)
        .unwrap();

    let genesis = node.valid_ids(&source).unwrap().into_iter().next().unwrap();
    let first = node.export(&source, &genesis).unwrap();
    let mut alternative = airc_proto::Envelope::open(&first, &f.registry)
        .unwrap()
        .envelope;
    alternative.timestamp_ms += 1;
    let second = alternative.seal(&creator.secret, &f.registry).unwrap();
    node.restore(Stored::Fork(first, second)).unwrap();
    assert!(node.forked(&source).contains(&creator_key));

    node.pin_owner(f.pin.clone(), &f.recovered(&recovered))
        .unwrap();
    let checkpoint = node.checkpoint().unwrap();
    let mut restarted = contact_replica();
    restarted.restore_checkpoint(&checkpoint).unwrap();
    assert!(
        restarted
            .endorse_migration_bootstrap(&policy, anchor, &f.owner.secret)
            .is_err()
    );
    let stale = MigrationBootstrap::new(policy.clone(), vec![former, observation.clone()]).unwrap();
    assert!(restarted.prepare_migration_bootstrap(&stale).is_err());

    let mut other_voters = policy.voters().to_vec();
    other_voters
        .iter_mut()
        .find(|voter| voter.owner == MigrationOwner::Enrolled(f.pin.clone()))
        .unwrap()
        .authority = f.classic(66).keys.signing;
    let other_policy = MigrationPolicy::new(source, 2, 0, other_voters, &f.registry).unwrap();
    assert!(
        restarted
            .prepare_migration_approval(&other_policy, anchor, &recovered.secret)
            .is_err()
    );
    assert!(
        restarted
            .prepare_migration_policy(&other_policy.id(&f.registry).unwrap(), &other_policy)
            .is_err()
    );

    let mut retired_voters = policy.voters().to_vec();
    retired_voters
        .iter_mut()
        .find(|voter| voter.owner == MigrationOwner::Enrolled(f.pin.clone()))
        .unwrap()
        .authority = anchor.clone();
    let retired_policy =
        MigrationPolicy::new(policy.source().clone(), 2, 0, retired_voters, &f.registry).unwrap();
    let retired_id = retired_policy.id(&f.registry).unwrap();
    let retired_approvals = [
        (anchor, &recovered.secret),
        (observer_key, &observer.secret),
    ]
    .map(|(anchor, secret)| {
        MigrationApproval::endorse(
            retired_policy.source(),
            &retired_id,
            anchor,
            secret,
            &f.registry,
        )
        .unwrap()
    });
    assert_eq!(
        restarted.prepare_migration_policy(&retired_id, &retired_policy),
        Err(airc_node::Error::UnavailableSigner),
    );
    let retired = MigrationBootstrap::new(retired_policy, retired_approvals.into()).unwrap();
    assert_eq!(
        restarted.prepare_migration_bootstrap(&retired),
        Err(airc_node::Error::UnavailableSigner)
    );

    let approval = restarted
        .endorse_migration_bootstrap(&policy, anchor, &recovered.secret)
        .unwrap();
    let partial = MigrationBootstrap::new(policy.clone(), vec![approval.clone()]).unwrap();
    assert!(restarted.prepare_migration_bootstrap(&partial).is_err());
    let full =
        MigrationBootstrap::new(policy.clone(), vec![approval, observation.clone()]).unwrap();
    let pin = restarted
        .prepare_migration_bootstrap(&full)
        .unwrap()
        .unwrap();
    restarted.restore(pin).unwrap();
    assert!(
        restarted
            .prepare_migration_bootstrap(&full)
            .unwrap()
            .is_none()
    );

    let pin = policy.id(&f.registry).unwrap();
    let impostor =
        MigrationApproval::endorse(policy.source(), &pin, anchor, &creator.secret, &f.registry)
            .unwrap();
    let substituted = MigrationBootstrap::new(policy, vec![impostor, observation]).unwrap();
    assert!(matches!(
        restarted.prepare_migration_bootstrap(&substituted),
        Err(airc_node::Error::Proto(airc_proto::Error::Crypto(_)))
    ));
}

#[test]
fn bootstrap_stalls_when_two_trusted_enrollments_claim_the_same_anchor() {
    use airc_proto::migration::{MigrationOwner, MigrationPolicy, MigrationVoter};

    let fixture = Enrollment::new();
    let owner = &fixture.owner;
    let conflicting = OwnerChange::Enroll {
        keys: owner.keys.clone(),
        recovery: RecoveryPolicy::new(
            1,
            vec![fixture.offline[0].keys.signing.clone()],
            &fixture.registry,
        )
        .unwrap(),
    };
    let conflicting_pin = conflicting.enrollment_id(&fixture.registry).unwrap();
    let conflicting_record = sign(
        &conflicting,
        [owner, &fixture.offline[0]],
        &fixture.registry,
    );
    let enrollment = (&fixture.pin, &fixture.root);
    let conflict = (&conflicting_pin, &conflicting_record);
    for order in [[enrollment, conflict], [conflict, enrollment]] {
        let mut node = contact_replica();
        let anchor = node
            .add_identity(owner.secret.clone(), owner.kem.clone(), &[], 1)
            .unwrap();
        let source = node
            .create_channel(&anchor, "group", &[], IdemKey([89; 16]), 1)
            .unwrap();
        for (pin, enrollment) in order {
            node.pin_owner(pin.clone(), std::slice::from_ref(enrollment))
                .unwrap();
        }
        let policy = MigrationPolicy::new(
            source,
            1,
            0,
            vec![MigrationVoter {
                owner: MigrationOwner::Enrolled(fixture.pin.clone()),
                authority: anchor.clone(),
            }],
            &fixture.registry,
        )
        .unwrap();
        assert_eq!(
            node.prepare_migration_approval(&policy, &anchor, &owner.secret),
            Err(airc_node::Error::Proto(airc_proto::Error::Invalid(
                "migration anchor has conflicting owner pins",
            ))),
        );
    }
}

#[test]
fn a_successor_roster_binds_a_recovered_owner_to_its_active_keys() {
    use airc_proto::Observer;
    use airc_proto::migration::{
        MigrationOwner, MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding,
    };

    let f = Enrollment::new();
    let creator = f.classic(70);
    let observer = f.classic(71);
    let next = f.classic(72);
    let mut node = contact_replica();
    let creator_key = node
        .add_identity(
            creator.secret.clone(),
            creator.kem.clone(),
            &[f.delegated(&f.owner, &creator)],
            1,
        )
        .unwrap();
    let source = node
        .create_channel(
            &creator_key,
            "source",
            &[Observer {
                identity: observer.keys.signing.clone(),
                kem_key: observer.keys.encapsulation.clone(),
            }],
            IdemKey([91; 16]),
            1,
        )
        .unwrap();
    node.pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    node.pin_owner(f.pin.clone(), &f.recovered(&next)).unwrap();
    let genesis = node.valid_ids(&source).unwrap().into_iter().next().unwrap();

    let suite = f.registry.get(suites::Classic::ID).unwrap();
    let observer_seat = MigrationSeat {
        owner: MigrationOwner::Legacy(observer.keys.signing.clone()),
        identity: observer.keys.signing.clone(),
        kem_key: observer.keys.encapsulation,
        standing: MigrationStanding::Observer,
    };
    let creator_seat = |keys: &OwnerKeys| MigrationSeat {
        owner: MigrationOwner::Enrolled(f.pin.clone()),
        identity: keys.signing.clone(),
        kem_key: keys.encapsulation.clone(),
        standing: MigrationStanding::Creator,
    };
    let mut check = |seats: Vec<MigrationSeat>| -> Result<(), String> {
        let terms = airc_proto::migration::SuccessorTerms {
            name: "Successor".into(),
            nonce: [4; 16],
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: 0,
        };
        let roster =
            MigrationRoster::group(terms, seats, &f.registry).map_err(|error| error.to_string())?;
        let proposal = MigrationProposal {
            source: source.clone(),
            policy: airc_proto::migration::MigrationPolicyId(suite.hash(&[b"policy"])),
            previous: None,
            acl: vec![genesis.clone()],
            history: suite.hash(&[b"history"]),
            successor: roster.successor().clone(),
            successor_version: airc_proto::PROTOCOL_VERSION,
            roster: roster.commitment(&f.registry).unwrap(),
        };
        node.validate_migration_roster(&creator_key, &proposal, &roster)
            .map_err(|error| error.to_string())
    };

    // The creator's seat belongs to its enrolled owner, at the keys the
    // owner recovered to.
    assert_eq!(
        check(vec![creator_seat(&next.keys), observer_seat.clone()]),
        Ok(())
    );
    // The retired keys and an unrelated pair are refused.
    assert!(check(vec![creator_seat(&f.owner.keys), observer_seat.clone()]).is_err());
    assert!(
        check(vec![
            creator_seat(&f.classic(73).keys),
            observer_seat.clone()
        ])
        .is_err()
    );
    // The owner key cannot claim the seat as a legacy owner.
    let legacy = MigrationSeat {
        owner: MigrationOwner::Legacy(next.keys.signing.clone()),
        ..creator_seat(&next.keys)
    };
    assert!(check(vec![legacy, observer_seat]).is_err());
}

#[test]
fn a_recovered_owner_receives_the_keys_of_its_source_history_in_the_successor() {
    use airc_proto::migration::{
        MigrationCertificate, MigrationHead, MigrationHistory, MigrationOwner, MigrationPolicy,
        MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter,
        SuccessorTerms,
    };
    use airc_proto::{Observer, PROTOCOL_VERSION};

    let f = Enrollment::new();
    let creator = f.classic(80);
    let observer = f.classic(81);
    let next = f.classic(82);
    let mut node = contact_replica();
    let creator_key = node
        .add_identity(
            creator.secret.clone(),
            creator.kem.clone(),
            &[f.delegated(&f.owner, &creator)],
            1,
        )
        .unwrap();
    let observer_key = node
        .add_identity(observer.secret.clone(), observer.kem.clone(), &[], 1)
        .unwrap();
    let source = node
        .create_channel(
            &creator_key,
            "source",
            &[Observer {
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
            }],
            IdemKey([92; 16]),
            1,
        )
        .unwrap();
    let said = node
        .send(
            &creator_key,
            &source,
            Content::text("Before the recovery"),
            None,
            IdemKey([93; 16]),
            2,
        )
        .unwrap();
    node.pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    node.pin_owner(f.pin.clone(), &f.recovered(&next)).unwrap();

    // The owner recovered to `next`; the observer and the owner's new key
    // certify a successor that seats the owner as creator.
    let genesis = node.valid_ids(&source).unwrap().into_iter().next().unwrap();
    let head = {
        let envelope =
            airc_proto::Envelope::open(&node.export(&source, &said).unwrap(), &f.registry)
                .unwrap()
                .envelope;
        MigrationHead {
            author: envelope.author,
            seq: envelope.seq,
            id: said,
        }
    };
    let history = MigrationHistory::new(source.clone(), vec![head], &f.registry).unwrap();
    let policy = MigrationPolicy::new(
        source.clone(),
        2,
        0,
        vec![
            MigrationVoter {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                authority: next.keys.signing.clone(),
            },
            MigrationVoter {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                authority: observer_key.clone(),
            },
        ],
        &f.registry,
    )
    .unwrap();
    let pin = node
        .prepare_migration_policy(&policy.id(&f.registry).unwrap(), &policy)
        .unwrap()
        .unwrap();
    node.restore(pin).unwrap();
    let roster = MigrationRoster::group(
        SuccessorTerms {
            name: "Successor".into(),
            nonce: [5; 16],
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: 0,
        },
        vec![
            MigrationSeat {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                identity: next.keys.signing.clone(),
                kem_key: next.keys.encapsulation.clone(),
                standing: MigrationStanding::Creator,
            },
            MigrationSeat {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
                standing: MigrationStanding::Observer,
            },
        ],
        &f.registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source: source.clone(),
        policy: policy.id(&f.registry).unwrap(),
        previous: None,
        acl: vec![genesis],
        history: history.commitment(&f.registry).unwrap(),
        successor: roster.successor().clone(),
        successor_version: PROTOCOL_VERSION,
        roster: roster.commitment(&f.registry).unwrap(),
    };
    let votes = [&next.secret, &observer.secret]
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, &policy, secret, &f.registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal, votes).unwrap();
    for record in node
        .apply_migration(&certificate, &history, &roster, None)
        .unwrap()
    {
        node.restore(record).unwrap();
    }

    // The owner's new key starts the successor and holds none of the
    // source's keys yet.
    let next_key = node
        .add_identity(next.secret.clone(), next.kem, &[], 3)
        .unwrap();
    let successor = node
        .activate_successor(&next_key, &source, 4)
        .unwrap()
        .unwrap();
    let missing = node.missing_history(&next_key, &source).unwrap();
    assert!(!missing.is_empty());
    assert!(
        node.missing_history(&observer_key, &source)
            .unwrap()
            .is_empty()
    );

    // The observer holds the keys and delivers them; a repeat writes nothing.
    let delivered = node
        .deliver_history(&observer_key, &source, &next_key, 5)
        .unwrap();
    assert!(!delivered.is_empty());
    assert_eq!(
        node.deliver_history(&observer_key, &source, &next_key, 6)
            .unwrap(),
        delivered
    );
    assert!(node.missing_history(&next_key, &source).unwrap().is_empty());
    let read = node.read(&next_key, &source, 0, 100).unwrap();
    assert!(read.iter().any(|item| {
        item.body
            .content()
            .is_some_and(|content| content.text == "Before the recovery")
    }));

    // A seat that holds nothing in the successor cannot be addressed, and
    // the successor's members see only that a delivery happened.
    assert!(
        node.deliver_history(&observer_key, &source, &creator_key, 7)
            .is_err()
    );
    assert!(node.read(&observer_key, &successor, 0, 100).is_ok());

    // The retired key holds no key of the successor's first epoch.
    node.send(
        &next_key,
        &successor,
        Content::text("After the recovery"),
        None,
        IdemKey([94; 16]),
        8,
    )
    .unwrap();
    let opened = |reader: &airc_crypto::PublicKey, node: &mut Node| {
        node.read(reader, &successor, 0, 100).is_ok_and(|items| {
            items.iter().any(|item| {
                item.body
                    .content()
                    .is_some_and(|content| content.text == "After the recovery")
            })
        })
    };
    assert!(opened(&observer_key, &mut node));
    assert!(!opened(&creator_key, &mut node));
}

#[test]
fn a_direct_channel_migrates_to_the_direct_channel_of_a_recovered_party() {
    use airc_proto::migration::{
        MigrationApproval, MigrationBootstrap, MigrationCertificate, MigrationHistory,
        MigrationOwner, MigrationPolicy, MigrationProposal, MigrationRoster, MigrationSeat,
        MigrationStanding, MigrationVoter,
    };

    let a = Enrollment::new();
    let b = Enrollment::with_seeds(11, [12, 13]);
    let registry = a.registry.clone();
    let next = a.classic(100);
    let mut x = device(b"alice device");
    let mut y = device(b"bob device");
    let alice = x
        .add_identity(a.owner.secret.clone(), a.owner.kem.clone(), &[], 1)
        .unwrap();
    let bob = y
        .add_identity(b.owner.secret.clone(), b.owner.kem.clone(), &[], 1)
        .unwrap();
    for node in [&mut x, &mut y] {
        node.pin_owner(a.pin.clone(), std::slice::from_ref(&a.root))
            .unwrap();
        node.pin_owner(b.pin.clone(), std::slice::from_ref(&b.root))
            .unwrap();
    }
    let (source, alice_head) = x
        .dm(
            &alice,
            &bob,
            Some(&b.owner.keys.encapsulation),
            Content::text("Before the recovery"),
            IdemKey([1; 16]),
            2,
        )
        .unwrap();
    settle(&mut [&mut x, &mut y], 3);
    let reply = y
        .send(
            &bob,
            &source,
            Content::text("Reply"),
            None,
            IdemKey([2; 16]),
            3,
        )
        .unwrap();
    settle(&mut [&mut x, &mut y], 3);
    let history = MigrationHistory::new(
        source.clone(),
        vec![
            head_of(&x, &source, &alice_head, &registry),
            head_of(&x, &source, &reply, &registry),
        ],
        &registry,
    )
    .unwrap();

    // Alice's owner recovers to `next`; both replicas learn it, and the
    // device of alice holds the new key beside the retired one.
    for node in [&mut x, &mut y] {
        node.pin_owner(a.pin.clone(), &a.recovered(&next)).unwrap();
    }
    let next_key = x
        .add_identity(next.secret.clone(), next.kem.clone(), &[], 4)
        .unwrap();

    // Both original anchors approve the first policy: the recovered owner
    // with its new key, bob with his.
    let policy = MigrationPolicy::new(
        source.clone(),
        2,
        0,
        vec![
            MigrationVoter {
                owner: MigrationOwner::Enrolled(a.pin.clone()),
                authority: next_key.clone(),
            },
            MigrationVoter {
                owner: MigrationOwner::Enrolled(b.pin.clone()),
                authority: bob.clone(),
            },
        ],
        &registry,
    )
    .unwrap();
    let approve = |node: &mut Node, anchor: &airc_crypto::PublicKey, secret: &SecretKey| {
        let lock = node
            .prepare_migration_approval(&policy, anchor, secret)
            .unwrap()
            .unwrap();
        node.restore(lock).unwrap();
        node.endorse_migration_bootstrap(&policy, anchor, secret)
            .unwrap()
    };
    let approvals: Vec<MigrationApproval> = vec![
        approve(&mut x, &alice, &next.secret),
        approve(&mut y, &bob, &b.owner.secret),
    ];
    let bootstrap = MigrationBootstrap::new(policy.clone(), approvals).unwrap();
    let party = |owner: &OwnerId, keys: &OwnerKeys| MigrationSeat {
        owner: MigrationOwner::Enrolled(owner.clone()),
        identity: keys.signing.clone(),
        kem_key: keys.encapsulation.clone(),
        standing: MigrationStanding::Party,
    };
    let roster = MigrationRoster::direct(
        vec![party(&a.pin, &next.keys), party(&b.pin, &b.owner.keys)],
        &registry,
    )
    .unwrap();
    // The successor is the ordinary direct channel of the two parties.
    assert_eq!(
        roster.successor(),
        &airc_proto::ChannelId::direct(&next_key, &bob, &registry).unwrap()
    );
    let proposal = MigrationProposal {
        source: source.clone(),
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![],
        history: history.commitment(&registry).unwrap(),
        successor: roster.successor().clone(),
        successor_version: airc_proto::PROTOCOL_VERSION,
        roster: roster.commitment(&registry).unwrap(),
    };
    let votes = [&next.secret, &b.owner.secret]
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, &policy, secret, &registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal, votes).unwrap();
    // Each replica pins the first policy from the bootstrap and applies the
    // cutover in one journaled step; a direct successor needs no activation.
    for node in [&mut x, &mut y] {
        let records = node
            .apply_migration(&certificate, &history, &roster, Some(&bootstrap))
            .unwrap();
        assert_eq!(records.len(), 2);
        for record in records {
            node.restore(record).unwrap();
        }
        assert_eq!(node.activate_successor(&bob, &source, 5).unwrap(), None);
    }
    let successor = roster.successor().clone();
    assert_eq!(y.succession(&source).unwrap().successor, successor);

    // The source refuses writes and names the successor.
    let chat = Body::Chat {
        content: Content::text("Too late"),
        reply_to: None,
    };
    assert_eq!(
        y.author(&bob, &source, chat, Some(IdemKey([3; 16])), 5),
        Err(airc_node::Error::Succeeded(successor.clone()))
    );

    // Sends go to the successor, and both parties read it.
    let (opened, _) = x
        .dm(
            &next_key,
            &bob,
            Some(&b.owner.keys.encapsulation),
            Content::text("After the recovery"),
            IdemKey([4; 16]),
            6,
        )
        .unwrap();
    assert_eq!(opened, successor);
    settle(&mut [&mut x, &mut y], 6);
    y.send(
        &bob,
        &successor,
        Content::text("Welcome back"),
        None,
        IdemKey([5; 16]),
        7,
    )
    .unwrap();
    settle(&mut [&mut x, &mut y], 7);
    let both = ["After the recovery", "Welcome back"];
    assert_eq!(readable(&mut x, &next_key, &successor), both);
    assert_eq!(readable(&mut y, &bob, &successor), both);
    // The retired key opens nothing of the successor's first epoch.
    assert!(readable(&mut x, &alice, &successor).is_empty());

    // Bob holds every source key and delivers them to alice's new key,
    // which then reads the source.
    assert!(!x.missing_history(&next_key, &source).unwrap().is_empty());
    assert!(
        !y.deliver_history(&bob, &source, &next_key, 8)
            .unwrap()
            .is_empty()
    );
    settle(&mut [&mut x, &mut y], 8);
    assert!(x.missing_history(&next_key, &source).unwrap().is_empty());
    assert_eq!(
        readable(&mut x, &next_key, &source),
        ["Before the recovery", "Reply"]
    );
}

/// What a group source, its applied cutover to a successor that seats a
/// recovered owner's new key, and the holder's node consist of.
struct ServedSource {
    f: Enrollment,
    next: Identity,
    holder: Node,
    creator_key: airc_crypto::PublicKey,
    observer_key: airc_crypto::PublicKey,
    source: airc_proto::ChannelId,
    policy: airc_proto::migration::MigrationPolicy,
}

/// A source whose creator belongs to an owner that then recovers to a new
/// key, with a first epoch whose content the holder later discards and a
/// second epoch, cut over to a successor seating the owner's new key as
/// creator beside the observer. The holder node holds the creator and the
/// observer and applied the cutover.
fn served_source() -> ServedSource {
    use airc_proto::migration::{
        MigrationCertificate, MigrationHistory, MigrationOwner, MigrationPolicy, MigrationProposal,
        MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter, SuccessorTerms,
    };
    use airc_proto::{Observer, PROTOCOL_VERSION};

    let f = Enrollment::new();
    let registry = f.registry.clone();
    let creator = f.classic(110);
    let observer = f.classic(111);
    let next = f.classic(112);
    let member = f.classic(113);
    let mut holder = device(b"holder");
    let creator_key = holder
        .add_identity(
            creator.secret.clone(),
            creator.kem.clone(),
            &[f.delegated(&f.owner, &creator)],
            1,
        )
        .unwrap();
    let observer_key = holder
        .add_identity(observer.secret.clone(), observer.kem.clone(), &[], 1)
        .unwrap();
    let source = holder
        .create_channel(
            &creator_key,
            "source",
            &[Observer {
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
            }],
            IdemKey([110; 16]),
            1,
        )
        .unwrap();
    holder
        .send(
            &creator_key,
            &source,
            Content::text("Before the recovery"),
            None,
            IdemKey([111; 16]),
            2,
        )
        .unwrap();
    // A second epoch, so that retention can discard the first one's content.
    holder
        .grant(
            &creator_key,
            &source,
            airc_node::MemberAdmission {
                subject: &member.keys.signing,
                kem_key: &member.keys.encapsulation,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            IdemKey([112; 16]),
            3,
        )
        .unwrap();
    let revoke = holder
        .revoke(
            &creator_key,
            &source,
            &member.keys.signing,
            IdemKey([113; 16]),
            10,
        )
        .unwrap();
    holder
        .pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    holder
        .pin_owner(f.pin.clone(), &f.recovered(&next))
        .unwrap();

    let history = MigrationHistory::new(
        source.clone(),
        vec![head_of(&holder, &source, &revoke, &registry)],
        &registry,
    )
    .unwrap();
    let policy = MigrationPolicy::new(
        source.clone(),
        2,
        0,
        vec![
            MigrationVoter {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                authority: next.keys.signing.clone(),
            },
            MigrationVoter {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                authority: observer_key.clone(),
            },
        ],
        &registry,
    )
    .unwrap();
    let pin = holder
        .prepare_migration_policy(&policy.id(&registry).unwrap(), &policy)
        .unwrap()
        .unwrap();
    holder.restore(pin).unwrap();
    let roster = MigrationRoster::group(
        SuccessorTerms {
            name: "Successor".into(),
            nonce: [6; 16],
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: 0,
        },
        vec![
            MigrationSeat {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                identity: next.keys.signing.clone(),
                kem_key: next.keys.encapsulation.clone(),
                standing: MigrationStanding::Creator,
            },
            MigrationSeat {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
                standing: MigrationStanding::Observer,
            },
        ],
        &registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source: source.clone(),
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![revoke],
        history: history.commitment(&registry).unwrap(),
        successor: roster.successor().clone(),
        successor_version: PROTOCOL_VERSION,
        roster: roster.commitment(&registry).unwrap(),
    };
    let votes = [&next.secret, &observer.secret]
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, &policy, secret, &registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal, votes).unwrap();
    for record in holder
        .apply_migration(&certificate, &history, &roster, None)
        .unwrap()
    {
        holder.restore(record).unwrap();
    }
    ServedSource {
        f,
        next,
        holder,
        creator_key,
        observer_key,
        source,
        policy,
    }
}

/// A device whose only identity is the recovered owner's new key, with the
/// owner's history and the source's policy pinned.
fn new_key_device(served: &ServedSource) -> (Node, airc_crypto::PublicKey) {
    let f = &served.f;
    let mut device = device(b"new key device");
    let next_key = device
        .add_identity(served.next.secret.clone(), served.next.kem.clone(), &[], 4)
        .unwrap();
    device
        .pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    device
        .pin_owner(f.pin.clone(), &f.recovered(&served.next))
        .unwrap();
    let pin = device
        .prepare_migration_policy(&served.policy.id(&f.registry).unwrap(), &served.policy)
        .unwrap()
        .unwrap();
    device.restore(pin).unwrap();
    (device, next_key)
}

#[test]
fn a_device_holding_only_a_new_key_is_served_the_source_and_checks_delivered_keys() {
    let mut served = served_source();
    let source = served.source.clone();
    let (mut device, next_key) = new_key_device(&served);
    let mut stranger = device_with(b"stranger device", served.f.classic(120));

    // The device joins the source. The holder serves it the source's
    // ciphertext inside the boundary, then the cutover evidence.
    device.join(&source);
    stranger.0.join(&source);
    settle(&mut [&mut served.holder, &mut device, &mut stranger.0], 5);
    let succession = served.holder.succession(&source).unwrap();
    assert_eq!(device.succession(&source), Some(succession.clone()));
    assert_eq!(
        device.valid_ids(&source).unwrap(),
        served.holder.valid_ids(&source).unwrap()
    );
    // An identity without a seat is served nothing.
    assert_eq!(stranger.0.held(&source), 0);
    // The device holds ciphertext and no key.
    assert!(readable(&mut device, &next_key, &source).is_empty());

    // The holder discards the first epoch's content, and keeps its keys.
    served
        .holder
        .set_retention(&source, Some(10), IdemKey([114; 16]))
        .unwrap();
    assert!(
        !readable(&mut served.holder, &served.observer_key, &source)
            .contains(&"Before the recovery".to_owned())
    );

    // The new key starts the successor; the observer's node delivers the
    // source keys, which the device checks against its own copy.
    let successor = device
        .activate_successor(&next_key, &source, 6)
        .unwrap()
        .unwrap();
    assert_eq!(successor, succession.successor);
    served.holder.join(&successor);
    settle(&mut [&mut served.holder, &mut device], 7);
    let missing = device.missing_history(&next_key, &source).unwrap();
    assert!(!missing.is_empty());
    let observer_key = served.observer_key.clone();
    assert!(
        !served
            .holder
            .deliver_history(&observer_key, &source, &next_key, 8)
            .unwrap()
            .is_empty()
    );
    settle(&mut [&mut served.holder, &mut device], 8);
    assert!(
        device
            .missing_history(&next_key, &source)
            .unwrap()
            .is_empty()
    );
    assert!(readable(&mut device, &next_key, &source).contains(&"Before the recovery".to_owned()));
    // The creator's retired delegation cannot read the successor.
    let creator_key = served.creator_key.clone();
    assert!(readable(&mut served.holder, &creator_key, &successor).is_empty());
}

#[test]
fn a_history_archive_gives_a_new_key_the_source_keys_it_can_check() {
    use airc_proto::migration::HistoryArchive;

    let mut served = served_source();
    let source = served.source.clone();
    let registry = served.f.registry.clone();
    let observer_key = served.observer_key.clone();
    let next_kem = served.next.keys.encapsulation.clone();
    let export = served
        .holder
        .history_export(&observer_key, &source, &next_kem)
        .unwrap();
    assert!(export.epochs >= 2 && export.envelopes > export.epochs);
    // Each export seals under a fresh encapsulation.
    let resealed = served
        .holder
        .history_export(&observer_key, &source, &next_kem)
        .unwrap();
    assert_ne!(resealed.archive, export.archive);
    let stranger = served.f.classic(121);
    assert_eq!(
        served
            .holder
            .history_export(&stranger.keys.signing, &source, &next_kem)
            .map(|_| ()),
        Err(airc_node::Error::UnknownIdentity)
    );

    // A device whose only identity is the new key imports the archive. It
    // holds nothing of the source and does not need the cutover.
    let (mut device, next_key) = device_with(b"new key device", served.f.classic(112));
    let imported = device.history_import(&export.archive).unwrap();
    assert_eq!(imported.source, source);
    assert_eq!(imported.identity, next_key);
    assert_eq!(imported.stored, export.envelopes);
    assert!(imported.installed >= 1);
    assert!(readable(&mut device, &next_key, &source).contains(&"Before the recovery".to_owned()));
    // A repeat changes nothing.
    let again = device.history_import(&export.archive).unwrap();
    assert_eq!((again.stored, again.installed), (0, 0));

    // An archive for another KEM key, and a damaged one, are refused.
    let (mut other, _) = device_with(b"other device", stranger);
    assert_eq!(
        other.history_import(&export.archive).map(|_| ()),
        Err(airc_node::Error::UnknownIdentity)
    );
    let mut damaged = export.archive.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    assert!(device.history_import(&damaged).is_err());

    // Keys that open no held envelope are not installed, and missing epochs
    // stay reported once the device holds the cutover.
    let archive = HistoryArchive::from_bytes(&export.archive, &registry).unwrap();
    let keys = archive.open_keys(&served.next.kem, &registry).unwrap();
    let wrong: Vec<_> = keys
        .iter()
        .map(|(epoch, held)| {
            let mut keys = held.clone();
            keys.control.iter_mut().for_each(|byte| *byte ^= 0xff);
            if let Some(content) = &mut keys.content {
                content.iter_mut().for_each(|byte| *byte ^= 0xff);
            }
            (epoch.clone(), keys)
        })
        .collect();
    let mut entropy = SeededEntropy::new(b"wrong keys");
    let forged = HistoryArchive::seal(
        source.clone(),
        &next_kem,
        &wrong,
        archive.envelopes().to_vec(),
        &registry,
        &mut entropy,
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    let (mut fresh, fresh_key) = new_key_device(&served);
    let refused = fresh.history_import(&forged).unwrap();
    assert_eq!(refused.installed, 0);
    assert!(readable(&mut fresh, &fresh_key, &source).is_empty());
    // The epoch of the only content entry: without its key that entry
    // stays unreadable, and the epoch is reported missing.
    let content_epoch = archive
        .envelopes()
        .iter()
        .filter_map(|signed| airc_proto::Envelope::open(signed, &registry).ok())
        .find_map(|opened| {
            opened
                .envelope
                .body
                .sealed()
                .filter(|sealed| sealed.chain == airc_proto::Chain::Content)
                .map(|sealed| sealed.epoch.clone())
        })
        .unwrap();
    let without: Vec<_> = keys
        .iter()
        .filter(|(epoch, _)| *epoch != content_epoch)
        .cloned()
        .collect();
    let partial = HistoryArchive::seal(
        source.clone(),
        &next_kem,
        &without,
        archive.envelopes().to_vec(),
        &registry,
        &mut entropy,
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    fresh.history_import(&partial).unwrap();
    settle(&mut [&mut served.holder, &mut fresh], 5);
    assert!(fresh.succession(&source).is_some());
    let missing = fresh.missing_history(&fresh_key, &source).unwrap();
    assert_eq!(missing, vec![content_epoch]);
}

#[test]
fn a_certified_cutover_applies_after_a_seat_and_voter_owner_rotates() {
    use airc_proto::migration::{
        MigrationApproval, MigrationBootstrap, MigrationCertificate, MigrationHistory,
        MigrationOwner, MigrationPolicy, MigrationProposal, MigrationRoster, MigrationSeat,
        MigrationStanding, MigrationVoter,
    };

    let a = Enrollment::new();
    let b = Enrollment::with_seeds(11, [12, 13]);
    let registry = a.registry.clone();
    let next = a.classic(100);
    let rotated = a.classic(101);
    let mut x = device(b"alice device");
    let mut y = device(b"bob device");
    let mut z = device(b"bob second device");
    let alice = x
        .add_identity(a.owner.secret.clone(), a.owner.kem.clone(), &[], 1)
        .unwrap();
    let bob = y
        .add_identity(b.owner.secret.clone(), b.owner.kem.clone(), &[], 1)
        .unwrap();
    z.add_identity(b.owner.secret.clone(), b.owner.kem.clone(), &[], 1)
        .unwrap();
    for node in [&mut x, &mut y, &mut z] {
        node.pin_owner(a.pin.clone(), std::slice::from_ref(&a.root))
            .unwrap();
        node.pin_owner(b.pin.clone(), std::slice::from_ref(&b.root))
            .unwrap();
    }
    let (source, alice_head) = x
        .dm(
            &alice,
            &bob,
            Some(&b.owner.keys.encapsulation),
            Content::text("Before the recovery"),
            IdemKey([1; 16]),
            2,
        )
        .unwrap();
    settle(&mut [&mut x, &mut y], 3);
    z.join(&source);
    settle(&mut [&mut y, &mut z], 3);
    let history = MigrationHistory::new(
        source.clone(),
        vec![head_of(&x, &source, &alice_head, &registry)],
        &registry,
    )
    .unwrap();
    let recovered = a.recovered(&next);
    for node in [&mut x, &mut y, &mut z] {
        node.pin_owner(a.pin.clone(), &recovered).unwrap();
    }

    // Alice's owner, recovered to `next`, approves the first policy, votes,
    // and takes its seat with `next`.
    let policy = MigrationPolicy::new(
        source.clone(),
        2,
        0,
        vec![
            MigrationVoter {
                owner: MigrationOwner::Enrolled(a.pin.clone()),
                authority: next.keys.signing.clone(),
            },
            MigrationVoter {
                owner: MigrationOwner::Enrolled(b.pin.clone()),
                authority: bob.clone(),
            },
        ],
        &registry,
    )
    .unwrap();
    let approve = |node: &mut Node, anchor: &airc_crypto::PublicKey, secret: &SecretKey| {
        let lock = node
            .prepare_migration_approval(&policy, anchor, secret)
            .unwrap()
            .unwrap();
        node.restore(lock).unwrap();
        node.endorse_migration_bootstrap(&policy, anchor, secret)
            .unwrap()
    };
    let approvals: Vec<MigrationApproval> = vec![
        approve(&mut x, &alice, &next.secret),
        approve(&mut y, &bob, &b.owner.secret),
    ];
    let bootstrap = MigrationBootstrap::new(policy.clone(), approvals).unwrap();
    let party = |owner: &OwnerId, keys: &OwnerKeys| MigrationSeat {
        owner: MigrationOwner::Enrolled(owner.clone()),
        identity: keys.signing.clone(),
        kem_key: keys.encapsulation.clone(),
        standing: MigrationStanding::Party,
    };
    let roster = MigrationRoster::direct(
        vec![party(&a.pin, &next.keys), party(&b.pin, &b.owner.keys)],
        &registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source: source.clone(),
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![],
        history: history.commitment(&registry).unwrap(),
        successor: roster.successor().clone(),
        successor_version: airc_proto::PROTOCOL_VERSION,
        roster: roster.commitment(&registry).unwrap(),
    };
    let votes = [&next.secret, &b.owner.secret]
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, &policy, secret, &registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal, votes).unwrap();
    for node in [&mut x, &mut y] {
        for record in node
            .apply_migration(&certificate, &history, &roster, Some(&bootstrap))
            .unwrap()
        {
            node.restore(record).unwrap();
        }
    }

    // The owner then rotates from `next`; the late replica learns the
    // rotation before the cutover.
    let rotation = a.rotation(&a.verify(&recovered[1..]).unwrap(), &next, &rotated);
    let mut path = recovered.to_vec();
    path.push(rotation);
    z.pin_owner(a.pin, &path).unwrap();
    // A new pin from the stale approvals is refused...
    assert!(z.prepare_migration_bootstrap(&bootstrap).is_err());
    // ...and the certified cutover still applies.
    let records = z
        .apply_migration(&certificate, &history, &roster, Some(&bootstrap))
        .unwrap();
    assert_eq!(records.len(), 2);
    for record in records {
        z.restore(record).unwrap();
    }
    assert_eq!(z.succession(&source), y.succession(&source));
}

/// A source of `rounds` epochs, each opened by a revoke and holding one
/// message, written by one creator on `holder`.
fn source_of_rounds(
    holder: &mut Node,
    creator: Identity,
    rounds: u32,
) -> (airc_crypto::PublicKey, airc_proto::ChannelId) {
    let registry = airc_crypto::Registry::default();
    let me = holder
        .add_identity(creator.secret, creator.kem, &[], 1)
        .unwrap();
    let source = holder
        .create_channel(&me, "source", &[], IdemKey([1; 16]), 1)
        .unwrap();
    for epoch in 0..rounds {
        let member = Identity::named(&registry, suites::Classic::ID, &format!("member {epoch}"));
        let idem = |kind: u8| {
            let mut key = [kind; 16];
            key[..4].copy_from_slice(&epoch.to_le_bytes());
            IdemKey(key)
        };
        holder
            .grant(
                &me,
                &source,
                airc_node::MemberAdmission {
                    subject: &member.keys.signing,
                    kem_key: &member.keys.encapsulation,
                    chain: &[],
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                idem(2),
                2,
            )
            .unwrap();
        holder
            .send(
                &me,
                &source,
                Content::text(format!("epoch {epoch}")),
                None,
                idem(3),
                2,
            )
            .unwrap();
        holder
            .revoke(&me, &source, &member.keys.signing, idem(4), 2)
            .unwrap();
    }
    (me, source)
}

#[test]
fn a_multi_part_archive_carries_more_than_four_mib_and_resumes_an_interrupted_import() {
    use airc_proto::migration::{HistoryManifest, history_archive_version};

    // Each removal delivers the earlier keys again, so 200 rounds need
    // more than 4 MiB of evidence: more than one archive file can hold.
    let registry = airc_crypto::Registry::default();
    let recipient = Identity::named(&registry, suites::Classic::ID, "large recipient");
    let mut holder = device(b"large holder");
    let creator = Identity::named(&registry, suites::Classic::ID, "large creator");
    let (me, source) = source_of_rounds(&mut holder, creator, 200);
    let export = holder
        .history_export(&me, &source, &recipient.keys.encapsulation)
        .unwrap();
    let total: usize = export.parts.iter().map(Vec::len).sum();
    assert!(total > limits::MAX_HISTORY_ARCHIVE_BYTES, "{total} bytes");
    assert_eq!(history_archive_version(&export.archive), Some(2));
    assert!(export.parts.len() >= 2);
    assert!(
        export
            .parts
            .iter()
            .all(|part| part.len() <= limits::MAX_HISTORY_ARCHIVE_PART_BYTES)
    );
    assert!(export.archive.len() <= limits::MAX_HISTORY_ARCHIVE_PART_BYTES);
    let manifest = HistoryManifest::from_bytes(&export.archive, &registry).unwrap();
    assert_eq!(manifest.total(), total as u64);
    assert_eq!(manifest.parts().len(), export.parts.len());
    assert_eq!(manifest.boundary(), None);

    let (mut device, reader) = device_with(b"large recipient device", recipient);
    // A part before its manifest has nothing to be checked against.
    assert!(device.history_import_part(&export.parts[0]).is_err());
    let opened = device.history_import(&export.archive).unwrap();
    assert_eq!(opened.source, source);
    assert_eq!(opened.identity, reader);
    assert_eq!((opened.stored, opened.installed), (0, 0));
    assert_eq!(opened.unchecked, export.epochs);
    let all: Vec<usize> = (0..export.parts.len()).collect();
    assert_eq!(opened.missing_parts, all);

    // The import stops after the first part: the parts after it are
    // reported missing, and the keys their entries check stay unchecked.
    let first = device.history_import_part(&export.parts[0]).unwrap();
    assert_eq!(first.missing_parts, all[1..]);
    assert!(first.stored > 0);
    assert!(first.unchecked > 0);
    // A damaged part, or a part of another archive, is refused.
    let mut damaged = export.parts[1].clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    assert!(device.history_import_part(&damaged).is_err());

    // A restart keeps the stored entries, as the journal does, and loses
    // the keys: the manifest and the part kept are imported again, and the
    // import continues with the missing parts.
    let mut restarted = device_with(
        b"large recipient device",
        Identity::named(&registry, suites::Classic::ID, "large recipient"),
    )
    .0;
    for record in device.take_stored() {
        restarted.restore(record).unwrap();
    }
    restarted.restored();
    let again = restarted.history_import(&export.archive).unwrap();
    assert_eq!(again.missing_parts, all);
    let repeat = restarted.history_import_part(&export.parts[0]).unwrap();
    assert_eq!(
        (repeat.stored, repeat.missing_parts.clone()),
        (0, all[1..].to_vec())
    );
    let mut done = repeat;
    for part in &export.parts[1..] {
        done = restarted.history_import_part(part).unwrap();
    }
    assert!(done.missing_parts.is_empty());
    // Epochs with no held control entry keep their control key unchecked.
    assert!(done.unchecked < first.unchecked);
    assert_eq!(restarted.held(&source), export.envelopes);
    let texts = readable(&mut restarted, &reader, &source);
    assert_eq!(texts.len(), 200);
    assert!(texts.contains(&"epoch 0".to_owned()));
    assert!(texts.contains(&"epoch 199".to_owned()));
}

#[test]
fn a_small_archive_in_parts_is_checked_part_by_part() {
    use airc_proto::migration::{HistoryArchivePart, HistoryManifest};

    let registry = airc_crypto::Registry::default();
    let recipient = Identity::named(&registry, suites::Classic::ID, "parts recipient");
    let mut holder = device(b"parts holder");
    let creator = Identity::named(&registry, suites::Classic::ID, "parts creator");
    let (me, source) = source_of_rounds(&mut holder, creator, 3);
    // Without a part size the archive is one file of version 1.
    let single = holder
        .history_export(&me, &source, &recipient.keys.encapsulation)
        .unwrap();
    assert_eq!(single.archive[0], 1);
    assert!(single.parts.is_empty());
    let parts = holder
        .history_export_in(
            &me,
            &source,
            &recipient.keys.encapsulation,
            Some(limits::MIN_HISTORY_ARCHIVE_PART_BYTES),
        )
        .unwrap();
    assert!(parts.parts.len() > 1);
    assert_eq!(parts.envelopes, single.envelopes);
    let manifest = HistoryManifest::from_bytes(&parts.archive, &registry).unwrap();
    for (index, bytes) in parts.parts.iter().enumerate() {
        let part = manifest.check_part(bytes, &registry).unwrap();
        assert_eq!(part.index(), index);
        assert_eq!(part.source(), &source);
        assert_eq!(
            HistoryArchivePart::from_bytes(bytes, &registry).unwrap(),
            part
        );
    }
    // Swapping two parts' bytes breaks their commitments.
    let mut wrong = parts.parts[1].clone();
    wrong[2] ^= 1;
    assert!(manifest.check_part(&wrong, &registry).is_err());
    // Altering the manifest breaks the sealing of its keys.
    let mut altered = parts.archive.clone();
    let last = altered.len() - 1;
    altered[last] ^= 1;
    let (mut device, reader) = device_with(b"parts device", recipient);
    if let Ok(manifest) = HistoryManifest::from_bytes(&altered, &registry) {
        assert!(
            device
                .history_import(&manifest.to_bytes().unwrap())
                .is_err()
        );
    }
    let mut last = device.history_import(&parts.archive).unwrap();
    for part in parts.parts.iter().rev() {
        last = device.history_import_part(part).unwrap();
    }
    assert!(last.missing_parts.is_empty());
    assert_eq!(readable(&mut device, &reader, &source).len(), 3);
    // A complete import is dropped from memory: a part alone has no
    // manifest left, and the manifest imported again starts over.
    assert!(device.history_import_part(&parts.parts[0]).is_err());
    let again = device.history_import(&parts.archive).unwrap();
    assert_eq!(again.missing_parts.len(), parts.parts.len());
}

/// Release benchmark of history archive export and import: a source with
/// `AIRC_ARCHIVE_EPOCHS` epochs, each opened by a revoke and holding one
/// message, exported by its creator to another device's KEM key.
#[test]
#[ignore = "release benchmark"]
fn benchmark_history_archive() {
    use common::bench::{millis, setting, timed};

    let epochs: u32 = setting("AIRC_ARCHIVE_EPOCHS", 1_000);
    let registry = airc_crypto::Registry::default();
    let creator = Identity::named(&registry, suites::Classic::ID, "creator");
    let recipient = Identity::named(&registry, suites::Classic::ID, "recipient");
    let mut holder = device(b"holder");
    let start = std::time::Instant::now();
    let (me, source) = source_of_rounds(&mut holder, creator, epochs);
    let build = start.elapsed();
    let (export, exported) = timed(|| {
        holder
            .history_export(&me, &source, &recipient.keys.encapsulation)
            .unwrap()
    });
    let (mut device, reader) = device_with(b"recipient device", recipient);
    let (imported, import) = timed(|| device.history_import(&export.archive).unwrap());
    let (read, first_read) = timed(|| readable(&mut device, &reader, &source).len());
    assert_eq!(read, epochs as usize);
    let (again, repeat) = timed(|| device.history_import(&export.archive).unwrap());
    assert_eq!(again.installed, 0);
    let ms = millis;
    println!(
        "epochs={} envelopes={} archive_bytes={} build_ms={:.0} export_ms={:.1} import_ms={:.1} \
         installed={} first_read_ms={:.1} repeat_import_ms={:.1}",
        export.epochs,
        export.envelopes,
        export.archive.len(),
        ms(build),
        ms(exported),
        ms(import),
        imported.installed,
        ms(first_read),
        ms(repeat),
    );
}
