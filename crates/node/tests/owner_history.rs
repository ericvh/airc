//! Portable owner enrollment and resolution across independently verified paths.

use std::collections::BTreeSet;

use airc_crypto::{Digest, KemSecretKey, Registry, SecretKey, SeededEntropy, SuiteId, suites};
use airc_net::{Datagram, PeerId};
use airc_node::{Node, OwnerConflict, OwnerResolution, Stored, resolve_owner};
use airc_proto::owner::{
    OwnerChange, OwnerEndorsement, OwnerExchange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord,
    OwnerRecordId, RecoveryLink, RecoveryPolicy, VerifiedOwnerHistory,
};
use airc_proto::{
    AclOp, Body, ChannelScope, Content, Delegation, Error, Grant, HistoryAccess, IdemKey,
    KeyUpdate, ParticipantKind, Role, Rotation, Signed, TransportBinding, TransportKind, Wire,
    limits,
};

struct Identity {
    secret: SecretKey,
    kem: KemSecretKey,
    keys: OwnerKeys,
}

impl Identity {
    fn from_seed(registry: &Registry, suite: SuiteId, seed: u8) -> Self {
        let suite = registry.get(suite).unwrap();
        let mut entropy = SeededEntropy::new(&[seed; 32]);
        let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
        let (kem, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
        Self {
            secret,
            kem,
            keys: OwnerKeys {
                signing,
                encapsulation,
            },
        }
    }
}

struct Enrollment {
    registry: Registry,
    owner: Identity,
    offline: [Identity; 2],
    pin: OwnerId,
    root: OwnerRecord,
}

impl Enrollment {
    fn new() -> Self {
        Self::with_seeds(1, [2, 3])
    }

    /// An enrollment whose owner and recovery keys derive from `owner` and
    /// `offline`.
    fn with_seeds(owner: u8, offline: [u8; 2]) -> Self {
        let registry = Registry::default();
        let owner = Identity::from_seed(&registry, suites::Classic::ID, owner);
        let offline = offline.map(|seed| Identity::from_seed(&registry, suites::Classic::ID, seed));
        let keys = owner.keys.clone();
        let recovery = RecoveryPolicy::new(
            2,
            offline.iter().map(|key| key.keys.signing.clone()).collect(),
            &registry,
        )
        .unwrap();
        let change = OwnerChange::Enroll { keys, recovery };
        let pin = change.enrollment_id(&registry).unwrap();
        let root = sign(&change, [&owner, &offline[0], &offline[1]], &registry);
        Self {
            registry,
            owner,
            offline,
            pin,
            root,
        }
    }

    fn classic(&self, seed: u8) -> Identity {
        Identity::from_seed(&self.registry, suites::Classic::ID, seed)
    }

    fn verify(&self, suffix: &[OwnerRecord]) -> airc_proto::Result<VerifiedOwnerHistory> {
        let mut path = vec![self.root.clone()];
        path.extend_from_slice(suffix);
        VerifiedOwnerHistory::verify(&self.pin, &path, &self.registry)
    }

    fn rotation(
        &self,
        history: &VerifiedOwnerHistory,
        former: &Identity,
        next: &Identity,
    ) -> OwnerRecord {
        sign(
            &OwnerChange::Rotate {
                link: link(history),
                replacement: next.keys.clone(),
            },
            [former, next],
            &self.registry,
        )
    }

    fn recovery(&self, history: &VerifiedOwnerHistory, next: &Identity) -> OwnerChange {
        OwnerChange::Recover {
            link: link(history),
            authority: authority(history),
            replacement: next.keys.clone(),
        }
    }
}

fn sign<'a>(
    change: &OwnerChange,
    signers: impl IntoIterator<Item = &'a Identity>,
    registry: &Registry,
) -> OwnerRecord {
    let endorsements = signers
        .into_iter()
        .map(|key| change.endorse(&key.secret, registry).unwrap())
        .collect();
    OwnerRecord::new(change, endorsements).unwrap()
}

fn link(history: &VerifiedOwnerHistory) -> OwnerLink {
    OwnerLink {
        owner: history.owner().clone(),
        previous: history.records().last().unwrap().clone(),
        sequence: history.records().len() as u64,
        current: history.keys().clone(),
    }
}

fn authority(history: &VerifiedOwnerHistory) -> RecoveryLink {
    RecoveryLink {
        previous: history.authority().last().unwrap().clone(),
        sequence: history.authority().len() as u64,
    }
}

fn contact_replica() -> Node {
    replica_at(b"contact replica")
}

fn replica_at(endpoint: &[u8]) -> Node {
    Node::new(
        Registry::default(),
        PeerId(endpoint.to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"contact replica")),
    )
}

fn exchange_owner_round(
    contact: &mut Node,
    provider: &mut Node,
    now_ms: u64,
    interrupted_offset: Option<u32>,
) -> Vec<u32> {
    contact.sync(provider.peer_id(), now_ms).unwrap();
    let mut pages = Vec::new();
    for _ in 0..20 {
        let requests = contact.take_outbox();
        if requests.is_empty() {
            return pages;
        }
        for datagram in requests {
            provider.handle(&datagram, now_ms);
        }
        for mut datagram in provider.take_outbox() {
            if let Ok(OwnerExchange::Page { offset, .. }) =
                OwnerExchange::from_bytes(&datagram.bytes)
            {
                pages.push(offset);
                if Some(offset) == interrupted_offset {
                    // The same authentic proof from an unpaired endpoint
                    // must not complete this endpoint's transfer.
                    datagram.from = PeerId(b"other endpoint".to_vec());
                }
            }
            contact.handle(&datagram, now_ms);
        }
    }
    panic!("bounded owner exchange did not settle");
}

#[test]
fn a_reconnecting_contact_resumes_a_recovery_path_while_the_provider_advances() {
    let fixture = Enrollment::new();
    let mut contact = contact_replica();
    let mut provider = replica_at(b"owner endpoint");
    let contact_endpoint = contact.peer_id().clone();
    let provider_endpoint = provider.peer_id().clone();
    assert!(
        contact
            .watch_owner_at(provider_endpoint.clone(), fixture.pin.clone())
            .is_err()
    );
    contact
        .pin_owner(fixture.pin.clone(), std::slice::from_ref(&fixture.root))
        .unwrap();
    let mut path = vec![fixture.root.clone()];
    let mut former = &fixture.owner;
    let intermediate = [4, 5, 6, 7, 8, 9].map(|seed| fixture.classic(seed));
    for next in &intermediate {
        let history = fixture.verify(&path[1..]).unwrap();
        path.push(fixture.rotation(&history, former, next));
        former = next;
    }
    let mut prior = path[..3].to_vec();
    let prefix = fixture.verify(&prior[1..]).unwrap();
    prior.push(fixture.rotation(&prefix, &intermediate[1], &fixture.classic(10)));
    contact.learn_owner_history(&fixture.pin, &prior).unwrap();
    let old_contact = fixture.verify(&prior[1..]).unwrap();
    let initial = contact.checkpoint().unwrap();
    drop(contact);

    let next = fixture.classic(11);
    let history = fixture.verify(&path[1..]).unwrap();
    path.push(sign(
        &fixture.recovery(&history, &next),
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    ));
    provider
        .add_identity(next.secret.clone(), next.kem.clone(), &[], 1)
        .unwrap();
    provider.pin_owner(fixture.pin.clone(), &path).unwrap();

    let mut restarted = contact_replica();
    restarted.restore_checkpoint(&initial).unwrap();
    restarted
        .watch_owner_at(provider_endpoint, fixture.pin.clone())
        .unwrap();
    assert!(
        exchange_owner_round(&mut restarted, &mut provider, 1_000, None).is_empty(),
        "provider has not enabled sharing"
    );
    assert_eq!(
        restarted.owner_contact(&fixture.pin),
        OwnerResolution::Active(&old_contact)
    );
    provider
        .share_owner_with(contact_endpoint, fixture.pin.clone())
        .unwrap();

    assert_eq!(
        exchange_owner_round(&mut restarted, &mut provider, 2_000, Some(7)),
        [3, 7]
    );
    assert_eq!(
        restarted.owner_contact(&fixture.pin),
        OwnerResolution::Active(&old_contact)
    );
    assert!(restarted.take_stored().is_empty());
    let later = fixture.classic(12);
    let recovered = fixture.verify(&path[1..]).unwrap();
    path.push(fixture.rotation(&recovered, &next, &later));
    provider.learn_owner_history(&fixture.pin, &path).unwrap();
    let mut resumed = exchange_owner_round(&mut restarted, &mut provider, 3_000, None);
    resumed.extend(exchange_owner_round(
        &mut restarted,
        &mut provider,
        4_000,
        None,
    ));
    assert_eq!(resumed, [7, 8]);
    assert!(
        matches!(restarted.owner_contact(&fixture.pin), OwnerResolution::Active(history) if history.keys() == &later.keys)
    );
    assert_eq!(restarted.take_stored().len(), 2);
    assert!(provider.checkpoint().unwrap().rows.is_empty());
    assert!(restarted.checkpoint().unwrap().rows.is_empty());

    assert!(exchange_owner_round(&mut restarted, &mut provider, 5_000, None).is_empty());
    assert!(
        restarted.take_stored().is_empty(),
        "known tip is not downloaded again"
    );
}

#[test]
fn owner_watches_rotate_across_the_endpoint_response_budget() {
    let fixture = Enrollment::new();
    let policy = fixture.verify(&[]).unwrap().recovery().clone();
    let endpoint = PeerId(b"shared contact endpoint".to_vec());
    let mut node = contact_replica();
    let mut expected = BTreeSet::new();
    for seed in 20..30 {
        let owner = fixture.classic(seed);
        let change = OwnerChange::Enroll {
            keys: owner.keys.clone(),
            recovery: policy.clone(),
        };
        let pin = change.enrollment_id(&fixture.registry).unwrap();
        let record = sign(
            &change,
            [&owner, &fixture.offline[0], &fixture.offline[1]],
            &fixture.registry,
        );
        node.pin_owner(pin.clone(), &[record]).unwrap();
        node.watch_owner_at(endpoint.clone(), pin.clone()).unwrap();
        expected.insert(pin);
    }
    let mut requested = BTreeSet::new();
    for now_ms in [1_000, 2_000] {
        node.sync(&endpoint, now_ms).unwrap();
        let listed: Vec<_> = node
            .take_outbox()
            .into_iter()
            .filter_map(|frame| {
                let Ok(OwnerExchange::List { owner, .. }) = OwnerExchange::from_bytes(&frame.bytes)
                else {
                    return None;
                };
                Some(owner)
            })
            .collect();
        assert_eq!(listed.len(), 8);
        requested.extend(listed);
    }
    assert_eq!(requested, expected);
}

#[test]
fn exchange_keeps_bounded_late_fork_evidence_after_recovery() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let next = fixture.classic(4);
    let recovery = sign(
        &fixture.recovery(&root, &next),
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    let recovered = [fixture.root.clone(), recovery];
    let mut provider = replica_at(b"owner endpoint");
    provider
        .add_identity(next.secret.clone(), next.kem.clone(), &[], 1)
        .unwrap();
    provider.pin_owner(fixture.pin.clone(), &recovered).unwrap();
    for seed in [5, 6, 7] {
        let late = fixture.rotation(&root, &fixture.owner, &fixture.classic(seed));
        provider
            .learn_owner_history(&fixture.pin, &[fixture.root.clone(), late])
            .unwrap();
    }

    let mut contact = contact_replica();
    contact.pin_owner(fixture.pin.clone(), &recovered).unwrap();
    contact.take_stored();
    contact
        .watch_owner_at(provider.peer_id().clone(), fixture.pin.clone())
        .unwrap();
    provider
        .share_owner_with(contact.peer_id().clone(), fixture.pin.clone())
        .unwrap();
    for now_ms in [1_000, 2_000, 3_000] {
        exchange_owner_round(&mut contact, &mut provider, now_ms, None);
        assert!(
            matches!(contact.owner_contact(&fixture.pin), OwnerResolution::Active(history) if history.keys() == &next.keys)
        );
    }
    assert_eq!(
        contact.take_stored().len(),
        2,
        "keep two ordinary fork witnesses after recovery"
    );
}

#[test]
fn known_owner_forks_and_recovery_survive_checkpoint_and_tail_replay() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let enrolled = std::slice::from_ref(&fixture.root);
    let mut node = contact_replica();
    assert!(node.learn_owner_history(&fixture.pin, enrolled).is_err());
    assert!(node.take_stored().is_empty());
    assert!(node.pin_owner(fixture.pin.clone(), enrolled).unwrap());
    assert!(!node.pin_owner(fixture.pin.clone(), enrolled).unwrap());
    assert_eq!(node.take_stored().len(), 1);
    let a = [
        fixture.root.clone(),
        fixture.rotation(&root, &fixture.owner, &fixture.classic(4)),
    ];
    let b = [
        fixture.root.clone(),
        fixture.rotation(&root, &fixture.owner, &fixture.classic(5)),
    ];
    for path in [&a, &b] {
        assert!(node.learn_owner_history(&fixture.pin, path).unwrap());
    }
    let conflicted = node.checkpoint().unwrap();
    node.take_stored();
    let mut restarted = contact_replica();
    restarted.restore_checkpoint(&conflicted).unwrap();
    assert_eq!(
        restarted.owner_contact(&fixture.pin),
        OwnerResolution::Disputed(OwnerConflict::Rotation)
    );

    let next = fixture.classic(6);
    let recovery = fixture.recovery(&root, &next);
    let recovery = sign(
        &recovery,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    let recovered_path = [fixture.root.clone(), recovery];
    assert!(
        node.learn_owner_history(&fixture.pin, &recovered_path)
            .unwrap()
    );
    for record in node.take_stored() {
        let bytes = airc_proto::encode(&record).unwrap();
        let saved: Stored = airc_proto::decode_strict(&bytes).unwrap();
        restarted.restore(saved).unwrap();
    }
    assert!(restarted.take_stored().is_empty());
    assert!(restarted.take_outbox().is_empty());
    assert_eq!(
        restarted.owner_contact(&fixture.pin),
        node.owner_contact(&fixture.pin)
    );
    assert_eq!(restarted.checkpoint().unwrap(), node.checkpoint().unwrap());
    for path in [&a, &b] {
        assert!(!restarted.learn_owner_history(&fixture.pin, path).unwrap());
    }

    let mut recovery_first = contact_replica();
    recovery_first
        .pin_owner(fixture.pin.clone(), &recovered_path)
        .unwrap();
    for path in [&b, &a] {
        assert!(
            recovery_first
                .learn_owner_history(&fixture.pin, path)
                .unwrap()
        );
        assert_eq!(
            recovery_first.owner_contact(&fixture.pin),
            node.owner_contact(&fixture.pin)
        );
    }
    assert_eq!(
        recovery_first.checkpoint().unwrap(),
        restarted.checkpoint().unwrap()
    );
}

#[test]
fn recovery_retires_cached_bindings_and_the_output_they_authorized() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let alice = fixture.classic(5);
    let next = fixture.classic(6);
    let abandoned = fixture.classic(7);
    let old_endpoint = PeerId(b"former endpoint".to_vec());
    let new_endpoint = PeerId(b"replacement endpoint".to_vec());
    let abandoned_endpoint = PeerId(b"abandoned endpoint".to_vec());
    let mut receiver = contact_replica();
    receiver
        .add_identity(alice.secret.clone(), alice.kem.clone(), &[], 1)
        .unwrap();
    receiver
        .pin_owner(fixture.pin.clone(), std::slice::from_ref(&fixture.root))
        .unwrap();
    for (index, contact) in [&fixture.owner, &next, &abandoned].into_iter().enumerate() {
        receiver
            .dm(
                &alice.keys.signing,
                &contact.keys.signing,
                Some(&contact.keys.encapsulation),
                Content::text("message for a verified contact"),
                IdemKey([index as u8; 16]),
                1,
            )
            .unwrap();
    }
    receiver.take_outbox();

    let send_sync = |receiver: &mut Node, endpoint: &PeerId, identity: Option<&Identity>| {
        let bindings = identity
            .map(|identity| {
                Signed::seal(
                    &TransportBinding {
                        identity: identity.keys.signing.clone(),
                        transport: TransportKind::InMemory,
                        node_id: endpoint.0.clone(),
                        not_after_ms: 1_000,
                    },
                    &identity.secret,
                    &fixture.registry,
                )
                .unwrap()
            })
            .into_iter()
            .collect();
        let bytes = Wire::Sync {
            bindings,
            summaries: Vec::new(),
            reply: false,
        }
        .to_bytes()
        .unwrap();
        receiver.handle(
            &Datagram {
                from: endpoint.clone(),
                to: receiver.peer_id().clone(),
                bytes,
            },
            2,
        );
    };
    let sync = |receiver: &mut Node, endpoint: &PeerId, identity: Option<&Identity>| {
        send_sync(receiver, endpoint, identity);
        receiver.take_outbox().iter().any(|reply| matches!(Wire::from_bytes(&reply.bytes), Ok(Wire::Envelopes(items)) if !items.is_empty()))
    };
    assert!(sync(&mut receiver, &old_endpoint, Some(&fixture.owner)));
    assert!(
        sync(&mut receiver, &old_endpoint, None),
        "binding is cached"
    );
    send_sync(&mut receiver, &old_endpoint, None);
    let recover = sign(
        &fixture.recovery(&root, &next),
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    receiver
        .learn_owner_history(&fixture.pin, &[fixture.root.clone(), recover])
        .unwrap();
    assert!(
        receiver.take_outbox().is_empty(),
        "output selected under the former binding is discarded"
    );
    assert!(
        !sync(&mut receiver, &old_endpoint, None),
        "cached binding is revoked"
    );
    assert!(!sync(&mut receiver, &old_endpoint, Some(&fixture.owner)));
    assert!(sync(&mut receiver, &new_endpoint, Some(&next)));
    let late = fixture.rotation(&root, &fixture.owner, &abandoned);
    assert!(
        receiver
            .learn_owner_history(&fixture.pin, &[fixture.root.clone(), late])
            .unwrap()
    );
    assert!(!sync(&mut receiver, &abandoned_endpoint, Some(&abandoned)));

    let mut restarted = contact_replica();
    restarted
        .add_identity(alice.secret, alice.kem, &[], 1)
        .unwrap();
    restarted
        .restore_checkpoint(&receiver.checkpoint().unwrap())
        .unwrap();
    assert!(!sync(&mut restarted, &old_endpoint, Some(&fixture.owner)));
    assert!(!sync(&mut restarted, &abandoned_endpoint, Some(&abandoned)));
    assert!(sync(&mut restarted, &new_endpoint, Some(&next)));
}

#[test]
fn an_expired_binding_cannot_receive_fetch_sync_or_pushed_entries() {
    let fixture = Enrollment::new();
    let alice = fixture.classic(5);
    let bob = fixture.classic(6);
    let endpoint = PeerId(b"bob endpoint".to_vec());
    let mut node = contact_replica();
    node.add_identity(alice.secret, alice.kem, &[], 1).unwrap();
    let post = |node: &mut Node, message: u8, now_ms| {
        node.dm(
            &alice.keys.signing,
            &bob.keys.signing,
            Some(&bob.keys.encapsulation),
            Content::text("direct message"),
            IdemKey([message; 16]),
            now_ms,
        )
        .unwrap()
    };
    let (channel, message) = post(&mut node, 1, 1);
    let binding = Signed::seal(
        &TransportBinding {
            identity: bob.keys.signing.clone(),
            transport: TransportKind::InMemory,
            node_id: endpoint.0.clone(),
            not_after_ms: 100,
        },
        &bob.secret,
        &fixture.registry,
    )
    .unwrap();
    let receive = |node: &mut Node, frame: Wire, now_ms| {
        node.handle(
            &Datagram {
                from: endpoint.clone(),
                to: node.peer_id().clone(),
                bytes: frame.to_bytes().unwrap(),
            },
            now_ms,
        );
    };
    let take = |node: &mut Node| {
        node.take_outbox()
            .into_iter()
            .map(|datagram| Wire::from_bytes(&datagram.bytes).unwrap())
            .collect::<Vec<_>>()
    };
    let contains_entries = |frames: &[Wire]| {
        frames
            .iter()
            .any(|wire| matches!(wire, Wire::Envelopes(items) if !items.is_empty()))
    };
    receive(
        &mut node,
        Wire::Sync {
            bindings: vec![binding],
            summaries: Vec::new(),
            reply: false,
        },
        2,
    );
    assert!(contains_entries(&take(&mut node)));

    for (now_ms, live) in [(99, true), (100, false)] {
        receive(
            &mut node,
            Wire::Fetch {
                channel: channel.clone(),
                message: message.clone(),
            },
            now_ms,
        );
        assert_eq!(
            take(&mut node)
                .iter()
                .any(|wire| matches!(wire, Wire::History(_))),
            live
        );

        receive(
            &mut node,
            Wire::Sync {
                bindings: Vec::new(),
                summaries: Vec::new(),
                reply: false,
            },
            now_ms,
        );
        assert_eq!(contains_entries(&take(&mut node)), live);

        node.sync(&endpoint, now_ms).unwrap();
        assert_eq!(
            take(&mut node)
                .iter()
                .any(|wire| matches!(wire, Wire::Sync { summaries, .. } if !summaries.is_empty())),
            live
        );

        post(&mut node, now_ms as u8, now_ms);
        assert_eq!(contains_entries(&take(&mut node)), live);
    }
}

#[test]
fn reads_the_original_v1_enrollment_and_recovery() {
    // Frozen Classic records from the initial v1 implementation, signed with
    // the deterministic Enrollment fixture and its replacement at seed 4.
    let enrollment = include_bytes!("fixtures/owner-v1/enrollment.postcard");
    let recovery = include_bytes!("fixtures/owner-v1/recovery.postcard");
    let pin = OwnerId(OwnerRecordId(Digest::new(
        suites::Classic::ID,
        include_bytes!("fixtures/owner-v1/enrollment.digest").to_vec(),
    )));
    let head = OwnerRecordId(Digest::new(
        suites::Classic::ID,
        vec![
            135, 15, 45, 183, 183, 63, 46, 135, 78, 115, 61, 67, 15, 187, 90, 204, 61, 25, 231,
            106, 152, 145, 68, 94, 82, 254, 30, 207, 58, 87, 100, 190,
        ],
    ));
    let records = [enrollment.as_slice(), recovery.as_slice()].map(|bytes| {
        let record = OwnerRecord::from_bytes(bytes).unwrap();
        assert_eq!(record.to_bytes().unwrap(), bytes);
        record
    });
    let verified = VerifiedOwnerHistory::verify(&pin, &records, &Registry::default()).unwrap();
    assert_eq!(verified.records(), &[pin.0, head]);
    assert_eq!(verified.authority(), verified.records());
}

#[test]
fn a_replayed_path_cannot_roll_back_an_accepted_successor() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let successor = fixture.classic(4);
    let rotation = fixture.rotation(&root, &fixture.owner, &successor);
    let latest = fixture.verify(std::slice::from_ref(&rotation)).unwrap();
    let histories = [root.clone(), latest.clone(), root];
    assert_eq!(
        resolve_owner(&fixture.pin, &histories),
        OwnerResolution::Active(&latest)
    );
    assert_eq!(latest.keys(), &successor.keys);
    assert!(fixture.verify(&[rotation.clone(), rotation]).is_err());
}

#[test]
fn recovery_supersedes_competing_rotations_and_their_descendants() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let first = fixture.classic(4);
    let first_child = fixture.classic(5);
    let second = fixture.classic(6);
    let abandoned = fixture.rotation(&root, &fixture.owner, &first);
    let abandoned_head = fixture.verify(std::slice::from_ref(&abandoned)).unwrap();
    let descendant = fixture.rotation(&abandoned_head, &first, &first_child);
    let abandoned = fixture.verify(&[abandoned, descendant]).unwrap();
    let competing = fixture
        .verify(&[fixture.rotation(&root, &fixture.owner, &second)])
        .unwrap();
    let fork = [abandoned.clone(), competing.clone()];
    assert_eq!(
        resolve_owner(&fixture.pin, &fork),
        OwnerResolution::Disputed(OwnerConflict::Rotation)
    );

    let replacement = Identity::from_seed(&fixture.registry, suites::PostQuantum::ID, 7);
    let recover = fixture.recovery(&root, &replacement);
    let incomplete = sign(
        &recover,
        [&fixture.offline[0], &replacement],
        &fixture.registry,
    );
    assert!(fixture.verify(&[incomplete]).is_err());
    let no_acceptance = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1]],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[no_acceptance]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let recovered = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1], &replacement],
        &fixture.registry,
    );
    let recovered_path = fixture.verify(std::slice::from_ref(&recovered)).unwrap();
    let reuse = fixture.recovery(&recovered_path, &fixture.owner);
    let reuse = sign(
        &reuse,
        [&fixture.offline[0], &fixture.offline[1], &fixture.owner],
        &fixture.registry,
    );
    assert!(fixture.verify(&[recovered, reuse]).is_err());
    let recovered = recovered_path;
    assert_eq!(recovered.keys(), &replacement.keys);
    let mut paths = [abandoned, competing, recovered.clone()];
    for _ in 0..3 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Active(&recovered)
        );
        paths.rotate_left(1);
    }
    paths.reverse();
    for _ in 0..3 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Active(&recovered)
        );
        paths.rotate_left(1);
    }
}

#[test]
fn recovery_policy_requires_the_current_authority_and_cannot_fork_silently() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let new_offline = fixture.classic(4);
    let new_owner = fixture.classic(5);
    let policy =
        RecoveryPolicy::new(1, vec![new_offline.keys.signing.clone()], &fixture.registry).unwrap();
    let update = OwnerChange::SetRecovery {
        link: link(&root),
        authority: authority(&root),
        replacement: new_owner.keys.clone(),
        recovery: policy,
    };
    let forged = sign(
        &update,
        [&fixture.owner, &new_owner, &new_offline],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[forged]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let former_only = sign(
        &update,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
        ],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[former_only]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let mut reused = update.clone();
    let OwnerChange::SetRecovery { replacement, .. } = &mut reused else {
        unreachable!()
    };
    replacement.encapsulation = fixture.owner.keys.encapsulation.clone();
    let reused = sign(
        &reused,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
            &new_offline,
        ],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[reused]),
        Err(Error::Invalid(
            "replacement owner keys must be fresh and independent"
        ))
    );
    let update = sign(
        &update,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
            &new_offline,
        ],
        &fixture.registry,
    );
    let updated = fixture.verify(std::slice::from_ref(&update)).unwrap();
    let rotation = fixture
        .verify(&[fixture.rotation(&root, &fixture.owner, &fixture.classic(7))])
        .unwrap();
    let competing = [rotation, updated.clone()];
    assert_eq!(
        resolve_owner(&fixture.pin, &competing),
        OwnerResolution::Active(&updated)
    );
    assert_eq!(updated.keys(), &new_owner.keys);
    let next = fixture.classic(6);
    let recover = fixture.recovery(&updated, &next);
    let former_policy = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    assert!(fixture.verify(&[update.clone(), former_policy]).is_err());
    let approved = sign(&recover, [&new_offline, &next], &fixture.registry);
    let latest = fixture.verify(&[update, approved]).unwrap();
    assert_eq!(latest.keys(), &next.keys);

    let conflicting = fixture.recovery(&root, &next);
    let conflicting = sign(
        &conflicting,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    let conflicting = fixture.verify(&[conflicting]).unwrap();
    let mut paths = [latest, conflicting];
    for _ in 0..2 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Disputed(OwnerConflict::Recovery)
        );
        paths.reverse();
    }
}

#[test]
fn detached_records_reject_tampering_and_key_reuse() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let next = fixture.classic(4);
    let change = fixture.recovery(&root, &next);
    let proofs = [&fixture.offline[0], &fixture.offline[1], &next]
        .map(|key| change.endorse(&key.secret, &fixture.registry).unwrap());
    assert!(OwnerRecord::new(&change, vec![proofs[0].clone(), proofs[0].clone()]).is_err());
    let record = OwnerRecord::new(&change, proofs.to_vec()).unwrap();
    let mut bytes = record.to_bytes().unwrap();
    assert_eq!(OwnerRecord::from_bytes(&bytes).unwrap(), record);
    bytes.push(0);
    assert!(OwnerRecord::from_bytes(&bytes).is_err());
    assert!(OwnerRecord::from_bytes(&vec![0; limits::MAX_OWNER_RECORD_BYTES + 1]).is_err());
    let future = airc_proto::encode(&(vec![2u8], Vec::<OwnerEndorsement>::new())).unwrap();
    assert_eq!(
        OwnerRecord::from_bytes(&future),
        Err(Error::Invalid("unsupported owner statement version"))
    );

    let mut tampered = change;
    let OwnerChange::Recover { replacement, .. } = &mut tampered else {
        unreachable!()
    };
    replacement.encapsulation = fixture.classic(5).keys.encapsulation;
    let tampered = OwnerRecord::new(&tampered, proofs.to_vec()).unwrap();
    assert!(fixture.verify(&[tampered]).is_err());

    let mut reused = fixture.recovery(&root, &next);
    let OwnerChange::Recover { replacement, .. } = &mut reused else {
        unreachable!()
    };
    replacement.encapsulation = fixture.owner.keys.encapsulation.clone();
    let reused = sign(
        &reused,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    assert!(fixture.verify(&[reused]).is_err());

    let offline = &fixture.offline[0];
    let reuse_signer = fixture.rotation(&root, &fixture.owner, offline);
    assert!(fixture.verify(&[reuse_signer]).is_err());
}

#[test]
fn pin_and_canonical_public_keys_are_required() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let other = OwnerChange::Enroll {
        keys: fixture.classic(4).keys,
        recovery: root.recovery().clone(),
    };
    let other_pin = other.enrollment_id(&fixture.registry).unwrap();
    assert_eq!(
        VerifiedOwnerHistory::verify(
            &other_pin,
            std::slice::from_ref(&fixture.root),
            &fixture.registry
        ),
        Err(Error::Invalid("owner enrollment does not match pin"))
    );

    let next = fixture.classic(5);
    let mut replacement = next.keys.clone();
    replacement.encapsulation.bytes[31] |= 0x80;
    let rotate = OwnerChange::Rotate {
        link: link(&root),
        replacement,
    };
    let rotate = sign(&rotate, [&fixture.owner, &next], &fixture.registry);
    assert_eq!(
        fixture.verify(&[rotate]),
        Err(Error::Crypto(airc_crypto::Error::InvalidKey))
    );
}

impl Enrollment {
    fn delegated(&self, issuer: &Identity, subject: &Identity) -> Signed<Delegation> {
        let link = Delegation {
            issuer: issuer.keys.signing.clone(),
            subject: subject.keys.signing.clone(),
            kind: ParticipantKind::Human,
            may_delegate: true,
            channels: ChannelScope::Any,
            not_before_ms: 0,
            not_after_ms: None,
            sub: false,
        };
        Signed::seal(&link, &issuer.secret, &self.registry).unwrap()
    }

    fn recovered(&self, next: &Identity) -> [OwnerRecord; 2] {
        let proof = self.recovery(&self.verify(&[]).unwrap(), next);
        [
            self.root.clone(),
            sign(
                &proof,
                [&self.offline[0], &self.offline[1], next],
                &self.registry,
            ),
        ]
    }
}

#[test]
fn retired_delegations_cannot_create_grants_but_existing_grants_replay() {
    let fixture = Enrollment::new();
    let admin = fixture.classic(70);
    let old_delegate = fixture.classic(71);
    let candidate = fixture.classic(72);
    let active_owner = fixture.classic(73);
    let chain = [fixture.delegated(&fixture.owner, &old_delegate)];
    let stale = [fixture.delegated(&fixture.owner, &candidate)];
    let active = [fixture.delegated(&active_owner, &candidate)];
    let mut node = contact_replica();
    let restore_identity = |node: &mut Node| {
        node.add_identity(admin.secret.clone(), admin.kem.clone(), &[], 1)
            .unwrap();
        node.add_identity(
            old_delegate.secret.clone(),
            old_delegate.kem.clone(),
            &chain,
            1,
        )
        .unwrap();
    };
    restore_identity(&mut node);
    let by = &admin.keys.signing;
    let channel = node
        .create_channel(by, "Delegation authority", &[], IdemKey([80; 16]), 1)
        .unwrap();
    let grant = |node: &mut Node, subject: &Identity, chain: &[Signed<Delegation>], idem, now| {
        node.grant(
            by,
            &channel,
            airc_node::MemberAdmission {
                subject: &subject.keys.signing,
                kem_key: &subject.keys.encapsulation,
                chain,
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem,
            now,
        )
    };
    let retry = IdemKey([81; 16]);
    let prior = grant(&mut node, &old_delegate, &chain, retry, 2).unwrap();
    let message = node
        .send(
            &old_delegate.keys.signing,
            &channel,
            Content::text("History remains readable"),
            None,
            IdemKey([82; 16]),
            3,
        )
        .unwrap();
    let history = node.take_stored();
    let recovered = fixture.recovered(&active_owner);
    node.pin_owner(fixture.pin.clone(), &recovered).unwrap();
    node.take_stored();

    assert_eq!(
        grant(&mut node, &old_delegate, &chain, retry, 4).unwrap(),
        prior
    );
    assert!(matches!(
        grant(&mut node, &candidate, &stale, IdemKey([83; 16]), 4),
        Err(airc_node::Error::UnavailableSigner)
    ));
    let raw = Body::Acl(AclOp::Grant(Grant {
        subject: candidate.keys.signing.clone(),
        chain: stale.to_vec(),
        role: Role::Writer,
        history: HistoryAccess::Full,
        kem_key: candidate.keys.encapsulation.clone(),
        keys: KeyUpdate::default(),
    }));
    assert!(matches!(
        node.author(by, &channel, raw, None, 4),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(node.take_stored().is_empty());
    assert!(!node.has_member(&channel, &candidate.keys.signing));
    grant(&mut node, &candidate, &active, IdemKey([83; 16]), 4).unwrap();

    let mut restarted = contact_replica();
    restore_identity(&mut restarted);
    restarted.pin_owner(fixture.pin, &recovered).unwrap();
    for record in history {
        restarted.restore(record).unwrap();
    }
    assert!(restarted.has_member(&channel, &old_delegate.keys.signing));
    assert!(restarted.valid_ids(&channel).unwrap().contains(&message));
    assert!(
        restarted
            .read(by, &channel, 0, 10)
            .unwrap()
            .iter()
            .any(|entry| entry.id == message)
    );
    assert!(matches!(
        grant(&mut restarted, &candidate, &stale, IdemKey([83; 16]), 5),
        Err(airc_node::Error::UnavailableSigner)
    ));
}

#[test]
fn retirement_checks_cover_intermediate_keys_and_fresh_helper_authority() {
    let fixture = Enrollment::new();
    let root = &fixture.owner;
    let sponsor = fixture.classic(74);
    let delegate = fixture.classic(75);
    let successor = fixture.classic(76);
    let mut node = contact_replica();
    let issuer = node
        .add_identity(root.secret.clone(), root.kem.clone(), &[], 1)
        .unwrap();
    let channel = node
        .create_channel(&issuer, "Helper retirement", &[], IdemKey([84; 16]), 1)
        .unwrap();
    let (direct, _) = node
        .dm(
            &issuer,
            &sponsor.keys.signing,
            Some(&sponsor.keys.encapsulation),
            Content::text("Existing direct epoch"),
            IdemKey([89; 16]),
            1,
        )
        .unwrap();
    let helper = fixture.classic(77);
    let admission = |identity: &Identity| airc_node::SubIdentityAdmission {
        secret: identity.secret.clone(),
        kem_secret: identity.kem.clone(),
        kind: ParticipantKind::Agent,
        role: Role::Reader,
        lifetime_ms: 60_000,
    };
    let key = IdemKey([85; 16]);
    let held = node
        .admit_sub(&issuer, &channel, admission(&helper), key, 2)
        .unwrap();
    node.pin_owner(fixture.pin.clone(), &fixture.recovered(&successor))
        .unwrap();
    node.take_stored();

    assert!(matches!(
        node.author(
            &issuer,
            &direct,
            Body::Acl(AclOp::Rekey(KeyUpdate {
                fresh: true,
                wraps: Vec::new()
            })),
            None,
            3,
        ),
        Err(airc_node::Error::UnavailableSigner)
    ));
    let via_retired = [
        fixture.delegated(&sponsor, root),
        fixture.delegated(root, &delegate),
    ];
    assert!(matches!(
        node.verify_current_delegation(&via_retired, &delegate.keys.signing, Some(&channel), 3),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(matches!(
        node.add_identity(
            delegate.secret.clone(),
            delegate.kem.clone(),
            &via_retired,
            3
        ),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(matches!(
        node.request_join(&issuer, &PeerId(vec![1]), &channel, [0; 16], 3),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(matches!(
        node.admit_sub(
            &issuer,
            &channel,
            admission(&delegate),
            IdemKey([86; 16]),
            3
        ),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(matches!(
        node.renew_sub(
            &issuer,
            &channel,
            &held.subject,
            60_000,
            IdemKey([87; 16]),
            3
        ),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(matches!(
        node.rotation_proof(&issuer, &channel, &delegate.keys.signing, 3),
        Err(airc_node::Error::UnavailableSigner)
    ));
    let rotation = Signed::seal(
        &Rotation {
            channel: channel.clone(),
            former: issuer.clone(),
            replacement: delegate.keys.signing.clone(),
            replacement_kem: delegate.keys.encapsulation.clone(),
            replacement_chain: via_retired.to_vec(),
        },
        &delegate.secret,
        &fixture.registry,
    )
    .unwrap();
    assert!(matches!(
        node.rotate_identity(&issuer, &channel, rotation, IdemKey([88; 16]), 3),
        Err(airc_node::Error::UnavailableSigner)
    ));
    assert!(node.has_member(&channel, &held.subject));
    assert!(node.take_stored().is_empty());
    assert_eq!(
        node.admit_sub(&issuer, &channel, admission(&helper), key, 3)
            .unwrap(),
        held
    );
}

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

/// A replica at `endpoint` whose entropy also derives from it.
fn device(endpoint: &[u8]) -> Node {
    Node::new(
        Registry::default(),
        PeerId(endpoint.to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(endpoint)),
    )
}

/// Runs sync rounds between every pair of `nodes` until no datagram is left.
fn settle(nodes: &mut [&mut Node], now_ms: u64) {
    for _ in 0..6 {
        for i in 0..nodes.len() {
            for j in 0..nodes.len() {
                if i != j {
                    let to = nodes[j].peer_id().clone();
                    nodes[i].sync(&to, now_ms).unwrap();
                }
            }
        }
        for _ in 0..200 {
            let datagrams: Vec<Datagram> = nodes.iter_mut().flat_map(|n| n.take_outbox()).collect();
            if datagrams.is_empty() {
                break;
            }
            for datagram in datagrams {
                if let Some(node) = nodes.iter_mut().find(|n| *n.peer_id() == datagram.to) {
                    node.handle(&datagram, now_ms);
                }
            }
        }
    }
}

fn texts(
    node: &mut Node,
    reader: &airc_crypto::PublicKey,
    channel: &airc_proto::ChannelId,
) -> Vec<String> {
    node.read(reader, channel, 0, usize::MAX).map_or_else(
        |_| Vec::new(),
        |items| {
            items
                .into_iter()
                .filter_map(|item| item.body.content().map(|content| content.text.clone()))
                .collect()
        },
    )
}

fn head_of(
    node: &Node,
    channel: &airc_proto::ChannelId,
    id: &airc_proto::MsgId,
    registry: &Registry,
) -> airc_proto::migration::MigrationHead {
    let envelope = airc_proto::Envelope::open(&node.export(channel, id).unwrap(), registry)
        .unwrap()
        .envelope;
    airc_proto::migration::MigrationHead {
        author: envelope.author,
        seq: envelope.seq,
        id: id.clone(),
    }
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
    assert_eq!(texts(&mut x, &next_key, &successor), both);
    assert_eq!(texts(&mut y, &bob, &successor), both);
    // The retired key opens nothing of the successor's first epoch.
    assert!(texts(&mut x, &alice, &successor).is_empty());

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
        texts(&mut x, &next_key, &source),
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
    assert!(texts(&mut device, &next_key, &source).is_empty());

    // The holder discards the first epoch's content, and keeps its keys.
    served
        .holder
        .set_retention(&source, Some(10), IdemKey([114; 16]))
        .unwrap();
    assert!(
        !texts(&mut served.holder, &served.observer_key, &source)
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
    assert!(texts(&mut device, &next_key, &source).contains(&"Before the recovery".to_owned()));
    // The creator's retired delegation cannot read the successor.
    let creator_key = served.creator_key.clone();
    assert!(texts(&mut served.holder, &creator_key, &successor).is_empty());
}

/// A device holding one identity derived from `identity`.
fn device_with(endpoint: &[u8], identity: Identity) -> (Node, airc_crypto::PublicKey) {
    let mut node = device(endpoint);
    let key = node
        .add_identity(identity.secret, identity.kem, &[], 1)
        .unwrap();
    (node, key)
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
    assert!(texts(&mut device, &next_key, &source).contains(&"Before the recovery".to_owned()));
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
    assert!(texts(&mut fresh, &fresh_key, &source).is_empty());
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
