//! Migration of group and direct channels to the hybrid suite: peers that
//! restart, a peer offline during the cutover, a peer whose build lacks the
//! successor suite, and refused substitute suites.

use std::sync::Arc;

use airc_crypto::suites::PostQuantum;
use airc_node::{AttachmentUpload, ChannelTerms, SuccessorDraft};
use airc_proto::migration::{
    MigrationCertificate, MigrationOwner, MigrationPolicy, MigrationRoster, MigrationSeat,
    MigrationVoter, SuccessorTerms,
};
use airc_proto::owner::{
    OwnerChange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, RecoveryPolicy, VerifiedOwnerHistory,
};

use super::*;

/// Every built-in suite except hybrid: a build that predates it.
fn registry_without_hybrid() -> Registry {
    let mut registry = Registry::empty();
    registry
        .register(Arc::new(airc_crypto::suites::Classic))
        .unwrap();
    registry.register(Arc::new(PostQuantum)).unwrap();
    registry
}

struct Keys {
    secret: SecretKey,
    kem: KemSecretKey,
    signing: PublicKey,
    encapsulation: KemPublicKey,
}

impl Keys {
    fn new(suite: SuiteId, seed: &str) -> Self {
        let registry = Registry::default();
        let suite = registry.get(suite).unwrap();
        let (secret, signing) = suite
            .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
            .unwrap();
        let (kem, encapsulation) = suite
            .kem_keygen(&mut SeededEntropy::new(format!("kem {seed}").as_bytes()))
            .unwrap();
        Self {
            secret,
            kem,
            signing,
            encapsulation,
        }
    }

    fn owner_keys(&self) -> OwnerKeys {
        OwnerKeys {
            signing: self.signing.clone(),
            encapsulation: self.encapsulation.clone(),
        }
    }
}

fn signed(change: &OwnerChange, signers: &[&Keys]) -> OwnerRecord {
    let registry = Registry::default();
    let endorsements = signers
        .iter()
        .map(|keys| change.endorse(&keys.secret, &registry).unwrap())
        .collect();
    OwnerRecord::new(change, endorsements).unwrap()
}

/// An enrolled owner on one node. Its root key is in the source suite and
/// rotates to `next`, a key pair of the successor suite. Its recovery
/// signer is its migration voting authority.
struct Participant {
    peer: PeerId,
    pin: OwnerId,
    root: OwnerRecord,
    rotation: OwnerRecord,
    owner: Keys,
    /// The identity that holds the source seat: the root key itself, or a
    /// delegate of it.
    device: Keys,
    chain: Vec<Signed<Delegation>>,
    next: Keys,
    voter: Keys,
}

impl Participant {
    fn new(name: &str, source: SuiteId, successor: SuiteId, delegated: bool) -> Self {
        let registry = Registry::default();
        let owner = Keys::new(source, &format!("{name} owner"));
        let voter = Keys::new(source, &format!("{name} voter"));
        let next = Keys::new(successor, &format!("{name} next"));
        let enroll = OwnerChange::Enroll {
            keys: owner.owner_keys(),
            recovery: RecoveryPolicy::new(1, vec![voter.signing.clone()], &registry).unwrap(),
        };
        let pin = enroll.enrollment_id(&registry).unwrap();
        let root = signed(&enroll, &[&owner, &voter]);
        let history =
            VerifiedOwnerHistory::verify(&pin, std::slice::from_ref(&root), &registry).unwrap();
        let rotate = OwnerChange::Rotate {
            link: OwnerLink {
                owner: history.owner().clone(),
                previous: history.records().last().unwrap().clone(),
                sequence: history.records().len() as u64,
                current: history.keys().clone(),
            },
            replacement: next.owner_keys(),
        };
        let rotation = signed(&rotate, &[&owner, &next]);
        let (device, chain) = if delegated {
            let device = Keys::new(source, &format!("{name} device"));
            let delegation = Delegation {
                issuer: owner.signing.clone(),
                subject: device.signing.clone(),
                kind: ParticipantKind::Human,
                may_delegate: false,
                channels: ChannelScope::Any,
                not_before_ms: 0,
                not_after_ms: None,
                sub: false,
            };
            let chain = vec![Signed::seal(&delegation, &owner.secret, &registry).unwrap()];
            (device, chain)
        } else {
            (Keys::new(source, &format!("{name} owner")), Vec::new())
        };
        Self {
            peer: PeerId(name.as_bytes().to_vec()),
            pin,
            root,
            rotation,
            owner,
            device,
            chain,
            next,
            voter,
        }
    }

    /// A node of this participant holding its source identity.
    fn node(&self, registry: Registry, entropy: &str) -> Node {
        let mut node = Node::new(
            registry,
            self.peer.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(entropy.as_bytes())),
        );
        node.add_identity(
            self.device.secret.clone(),
            self.device.kem.clone(),
            &self.chain,
            NOW,
        )
        .unwrap();
        node
    }

    fn holds_next(&self, node: &mut Node) {
        node.add_identity(self.next.secret.clone(), self.next.kem.clone(), &[], NOW)
            .unwrap();
    }
}

fn policy(source: &ChannelId, parties: &[&Participant]) -> MigrationPolicy {
    let n = u16::try_from(parties.len()).unwrap();
    let threshold = if source.is_direct() {
        2
    } else {
        u16::midpoint(n, 0) + 1
    };
    MigrationPolicy::new(
        source.clone(),
        threshold,
        0,
        parties
            .iter()
            .map(|party| MigrationVoter {
                owner: MigrationOwner::Enrolled(party.pin.clone()),
                authority: party.voter.signing.clone(),
            })
            .collect(),
        &Registry::default(),
    )
    .unwrap()
}

fn pin_policy(node: &mut Node, policy: &MigrationPolicy) -> Vec<Stored> {
    let expected = policy.id(&Registry::default()).unwrap();
    let record = node
        .prepare_migration_policy(&expected, policy)
        .unwrap()
        .unwrap();
    node.restore(record.clone()).unwrap();
    vec![record]
}

fn certify(
    draft: &airc_node::MigrationDraft,
    policy: &MigrationPolicy,
    voters: &[&Participant],
) -> MigrationCertificate {
    let registry = Registry::default();
    let votes = voters
        .iter()
        .map(|party| {
            draft
                .proposal
                .endorse(
                    &draft.proposal.policy,
                    policy,
                    &party.voter.secret,
                    &registry,
                )
                .unwrap()
        })
        .collect();
    MigrationCertificate::new(draft.proposal.clone(), votes).unwrap()
}

fn apply(node: &mut Node, certificate: &MigrationCertificate, draft: &airc_node::MigrationDraft) {
    for record in node
        .apply_migration(certificate, &draft.history, &draft.roster, None)
        .unwrap()
    {
        node.restore(record).unwrap();
    }
}

/// Chat texts `me` reads, or nothing when it cannot read the channel.
fn readable(node: &mut Node, me: &PublicKey, channel: &ChannelId) -> Vec<String> {
    node.read(me, channel, 0, usize::MAX).map_or_else(
        |_| Vec::new(),
        |items| {
            items
                .into_iter()
                .filter_map(|item| match item.body {
                    Body::Chat { content, .. } => Some(content.text),
                    _ => None,
                })
                .collect()
        },
    )
}

fn sorted(mut texts: Vec<String>) -> Vec<String> {
    texts.sort();
    texts
}

fn attach(node: &mut Node, me: &PublicKey, channel: &ChannelId, bytes: &[u8]) -> MsgId {
    node.attach(
        me,
        channel,
        AttachmentUpload {
            sub: None,
            reply_to: None,
            content: Content::text("Attached before the migration"),
            bytes,
            media_type: "application/octet-stream".into(),
            name: None,
            idem: idem(7_001),
        },
        NOW,
    )
    .unwrap()
}

fn attachment_hash(
    node: &mut Node,
    me: &PublicKey,
    channel: &ChannelId,
    message: &MsgId,
) -> airc_crypto::Digest {
    let items = node.read(me, channel, 0, usize::MAX).unwrap();
    let item = items.iter().find(|item| &item.id == message).unwrap();
    item.body.content().unwrap().attachments[0].hash.clone()
}

/// Source entries as each replica holds them, by ID.
fn held_bytes(node: &Node, channel: &ChannelId, ids: &[MsgId]) -> Vec<Vec<u8>> {
    ids.iter()
        .map(|id| airc_proto::encode(&node.export(channel, id).unwrap()).unwrap())
        .collect()
}

/// Journals what a node stored since the last call.
fn journal(world: &mut World, peer: &PeerId, into: &mut Vec<Stored>) {
    into.extend(world.node(peer).take_stored());
}

/// A group on `source_suite` with four peers migrates to the hybrid suite
/// while one peer is offline. The offline peer restarts from its journal,
/// learns the cutover from its peers, and joins the successor.
fn group_migrates_with_a_peer_offline(source_suite: SuiteId, seed: u64) {
    let names = ["creator", "writer", "reader", "absent"];
    let parties: Vec<Participant> = names
        .iter()
        .map(|name| Participant::new(name, source_suite, Hybrid::ID, true))
        .collect();
    let [creator, writer, reader, absent] = parties.as_slice() else {
        unreachable!()
    };
    let mut world = World::with_suite(seed, Registry::default(), source_suite);
    let mut absent_journal = Vec::new();
    for party in &parties {
        let mut node = party.node(Registry::default(), &format!("{seed} {:?}", party.peer));
        for other in &parties {
            node.pin_owner(other.pin.clone(), std::slice::from_ref(&other.root))
                .unwrap();
        }
        world.kems.insert(
            party.device.signing.clone(),
            party.device.encapsulation.clone(),
        );
        world.nodes.insert(party.peer.clone(), node);
    }
    let source = world
        .node(&creator.peer)
        .create_channel(&creator.device.signing, "source", &[], idem(1), NOW)
        .unwrap();
    for (n, member) in [writer, reader, absent].into_iter().enumerate() {
        world
            .node(&creator.peer)
            .grant(
                &creator.device.signing,
                &source,
                MemberAdmission {
                    subject: &member.device.signing,
                    kem_key: &member.device.encapsulation,
                    chain: &member.chain,
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                idem(10 + n as u64),
                NOW,
            )
            .unwrap();
        world.node(&member.peer).join(&source);
    }
    world.settle();
    let first = world.say(&creator.peer, &creator.device.signing, &source, "Opened");
    let reply = world.say(&writer.peer, &writer.device.signing, &source, "Replied");
    let payload = vec![0x5a; 3_000];
    let attached = attach(
        world.node(&writer.peer),
        &writer.device.signing,
        &source,
        &payload,
    );
    world.settle();
    let source_ids = [first, reply, attached.clone()];
    let expected_bytes = held_bytes(&world.nodes[&creator.peer], &source, &source_ids);
    assert!(source_ids.iter().all(|id| id.0.suite == source_suite));

    // The electorate is pinned, then every owner rotates its root key to a
    // hybrid key pair and each node holds its owner's new key.
    let policy = policy(&source, &[creator, writer, reader, absent]);
    for party in &parties {
        if party.peer == absent.peer {
            journal(&mut world, &absent.peer, &mut absent_journal);
        }
        let pinned = pin_policy(world.node(&party.peer), &policy);
        if party.peer == absent.peer {
            absent_journal.extend(pinned);
        }
        for other in &parties {
            world
                .node(&party.peer)
                .pin_owner(
                    other.pin.clone(),
                    &[other.root.clone(), other.rotation.clone()],
                )
                .unwrap();
        }
        party.holds_next(world.node(&party.peer));
    }
    journal(&mut world, &absent.peer, &mut absent_journal);

    // The absent peer stops before the proposal.
    let stopped = world.nodes.remove(&absent.peer).unwrap();
    drop(stopped);

    let draft = world
        .node(&writer.peer)
        .propose_migration(
            &writer.device.signing,
            &source,
            &SuccessorDraft {
                suite: Hybrid::ID,
                name: "successor".into(),
                terms: ChannelTerms::default(),
            },
        )
        .unwrap();
    let successor = draft.roster.successor().clone();
    assert_eq!(successor.suite(), Hybrid::ID);
    assert_eq!(draft.roster.seats().len(), 4);
    assert!(
        draft
            .roster
            .seats()
            .iter()
            .all(|seat| { seat.identity.suite == Hybrid::ID && seat.kem_key.suite == Hybrid::ID })
    );
    let certificate = certify(&draft, &policy, &[creator, writer, reader]);

    // The proposer applies the evidence; the creator and the reader learn
    // it while syncing the source. The creator seat starts the successor.
    apply(world.node(&writer.peer), &certificate, &draft);
    world.settle();
    for party in [creator, reader] {
        assert_eq!(
            world
                .node(&party.peer)
                .succession(&source)
                .unwrap()
                .successor,
            successor
        );
    }
    assert_eq!(
        world
            .node(&creator.peer)
            .activate_successor(&creator.next.signing, &source, NOW)
            .unwrap(),
        Some(successor.clone())
    );
    for party in [writer, reader] {
        world.node(&party.peer).join(&successor);
    }
    world.settle();
    world.say(
        &creator.peer,
        &creator.next.signing,
        &successor,
        "First in the successor",
    );
    world.say(
        &writer.peer,
        &writer.next.signing,
        &successor,
        "Second in the successor",
    );
    world.settle();
    let both = ["First in the successor", "Second in the successor"];
    for party in [creator, writer, reader] {
        assert_eq!(
            sorted(readable(
                world.node(&party.peer),
                &party.next.signing,
                &successor
            )),
            both
        );
        // No source identity opens the successor's first epoch.
        assert!(readable(world.node(&party.peer), &party.device.signing, &successor).is_empty());
    }

    // The absent peer restarts from its journal with its keys and catches
    // up: it learns the cutover from a peer, joins the successor, and reads
    // both channels.
    let mut restarted = absent.node(Registry::default(), "absent restarted");
    absent.holds_next(&mut restarted);
    for record in absent_journal {
        restarted.restore(record).unwrap();
    }
    restarted.restored();
    world.nodes.insert(absent.peer.clone(), restarted);
    world.settle();
    assert_eq!(
        world
            .node(&absent.peer)
            .succession(&source)
            .unwrap()
            .successor,
        successor
    );
    world.node(&absent.peer).join(&successor);
    world.settle();
    assert_eq!(
        sorted(readable(
            world.node(&absent.peer),
            &absent.next.signing,
            &successor
        )),
        both
    );
    assert!(readable(world.node(&absent.peer), &absent.device.signing, &successor).is_empty());
    world.say(
        &absent.peer,
        &absent.next.signing,
        &successor,
        "Back after the cutover",
    );
    world.settle();
    assert!(
        readable(world.node(&reader.peer), &reader.next.signing, &successor)
            .contains(&"Back after the cutover".to_owned())
    );

    // Every peer reads the source under its original suite: the same
    // envelopes, IDs, and bytes, and the attachment.
    for party in &parties {
        let node = world.node(&party.peer);
        assert_eq!(
            sorted(readable(node, &party.device.signing, &source)),
            ["Attached before the migration", "Opened", "Replied"]
        );
        assert_eq!(held_bytes(node, &source, &source_ids), expected_bytes);
        let hash = attachment_hash(node, &party.device.signing, &source, &attached);
        assert_eq!(
            node.attachment(&party.device.signing, &source, &attached, &hash)
                .unwrap()
                .bytes,
            payload
        );
    }
}

#[test]
fn a_classic_group_migrates_to_hybrid_with_a_peer_offline_during_the_cutover() {
    group_migrates_with_a_peer_offline(airc_crypto::suites::Classic::ID, 3_101);
}

#[test]
fn a_post_quantum_group_migrates_to_hybrid_with_a_peer_offline_during_the_cutover() {
    group_migrates_with_a_peer_offline(PostQuantum::ID, 3_102);
}

#[test]
fn a_classic_direct_channel_migrates_to_hybrid_across_a_restart() {
    let alice = Participant::new("alice", airc_crypto::suites::Classic::ID, Hybrid::ID, false);
    let bob = Participant::new("bob", airc_crypto::suites::Classic::ID, Hybrid::ID, false);
    let mut world = World::new(3_103);
    let mut bob_journal = Vec::new();
    for party in [&alice, &bob] {
        let mut node = party.node(Registry::default(), &format!("direct {:?}", party.peer));
        for other in [&alice, &bob] {
            node.pin_owner(other.pin.clone(), std::slice::from_ref(&other.root))
                .unwrap();
        }
        world.nodes.insert(party.peer.clone(), node);
    }
    let (source, opened) = world
        .node(&alice.peer)
        .dm(
            &alice.owner.signing,
            &bob.owner.signing,
            Some(&bob.owner.encapsulation),
            Content::text("Opened"),
            idem(1),
            NOW,
        )
        .unwrap();
    world.settle();
    world.node(&bob.peer).join(&source);
    world.settle();
    let reply = world.say(&bob.peer, &bob.owner.signing, &source, "Replied");
    let payload = vec![0x3c; 2_500];
    let attached = attach(
        world.node(&alice.peer),
        &alice.owner.signing,
        &source,
        &payload,
    );
    world.settle();
    let source_ids = [opened, reply, attached.clone()];
    let expected_bytes = held_bytes(&world.nodes[&alice.peer], &source, &source_ids);
    assert_eq!(
        held_bytes(&world.nodes[&bob.peer], &source, &source_ids),
        expected_bytes
    );

    let policy = policy(&source, &[&alice, &bob]);
    for party in [&alice, &bob] {
        if party.peer == bob.peer {
            journal(&mut world, &bob.peer, &mut bob_journal);
        }
        let pinned = pin_policy(world.node(&party.peer), &policy);
        if party.peer == bob.peer {
            bob_journal.extend(pinned);
        }
        for other in [&alice, &bob] {
            world
                .node(&party.peer)
                .pin_owner(
                    other.pin.clone(),
                    &[other.root.clone(), other.rotation.clone()],
                )
                .unwrap();
        }
        party.holds_next(world.node(&party.peer));
    }
    journal(&mut world, &bob.peer, &mut bob_journal);
    let draft = world
        .node(&alice.peer)
        .propose_migration(
            &alice.owner.signing,
            &source,
            &SuccessorDraft {
                suite: Hybrid::ID,
                name: "unused for direct channels".into(),
                terms: ChannelTerms::default(),
            },
        )
        .unwrap();
    let successor = draft.roster.successor().clone();
    assert_eq!(
        successor,
        ChannelId::direct(&alice.next.signing, &bob.next.signing, &world.registry).unwrap()
    );
    let certificate = certify(&draft, &policy, &[&alice, &bob]);
    apply(world.node(&alice.peer), &certificate, &draft);

    // Bob's node restarts from its journal and applies the same evidence,
    // as `airc channel migrate` does with the files.
    world.nodes.remove(&bob.peer);
    let mut restarted = bob.node(Registry::default(), "bob restarted");
    bob.holds_next(&mut restarted);
    for record in bob_journal {
        restarted.restore(record).unwrap();
    }
    restarted.restored();
    apply(&mut restarted, &certificate, &draft);
    world.nodes.insert(bob.peer.clone(), restarted);

    let (to, _) = world
        .node(&alice.peer)
        .dm(
            &alice.next.signing,
            &bob.next.signing,
            Some(&bob.next.encapsulation),
            Content::text("First in the successor"),
            idem(2),
            NOW,
        )
        .unwrap();
    assert_eq!(to, successor);
    world.settle();
    world.node(&bob.peer).join(&successor);
    world.settle();
    world.say(
        &bob.peer,
        &bob.next.signing,
        &successor,
        "Second in the successor",
    );
    world.settle();
    let both = ["First in the successor", "Second in the successor"];
    for party in [&alice, &bob] {
        let node = world.node(&party.peer);
        assert_eq!(
            sorted(readable(node, &party.next.signing, &successor)),
            both
        );
        // The retired root key is no recipient of the successor's first
        // epoch, and still reads the source under the classic suite.
        assert!(readable(node, &party.owner.signing, &successor).is_empty());
        assert_eq!(
            sorted(readable(node, &party.owner.signing, &source)),
            ["Attached before the migration", "Opened", "Replied"]
        );
        assert_eq!(held_bytes(node, &source, &source_ids), expected_bytes);
        let hash = attachment_hash(node, &party.owner.signing, &source, &attached);
        assert_eq!(
            node.attachment(&party.owner.signing, &source, &attached, &hash)
                .unwrap()
                .bytes,
            payload
        );
    }
}

#[test]
fn a_peer_without_the_successor_suite_reports_it_and_joins_after_upgrading() {
    let names = ["creator", "writer", "stale"];
    let parties: Vec<Participant> = names
        .iter()
        .map(|name| Participant::new(name, airc_crypto::suites::Classic::ID, Hybrid::ID, true))
        .collect();
    let [creator, writer, stale] = parties.as_slice() else {
        unreachable!()
    };
    let mut world = World::new(3_104);
    let mut stale_journal = Vec::new();
    for party in &parties {
        let registry = if party.peer == stale.peer {
            registry_without_hybrid()
        } else {
            Registry::default()
        };
        let mut node = party.node(registry, &format!("stale test {:?}", party.peer));
        for other in &parties {
            node.pin_owner(other.pin.clone(), std::slice::from_ref(&other.root))
                .unwrap();
        }
        world.kems.insert(
            party.device.signing.clone(),
            party.device.encapsulation.clone(),
        );
        world.nodes.insert(party.peer.clone(), node);
    }
    let source = world
        .node(&creator.peer)
        .create_channel(&creator.device.signing, "source", &[], idem(1), NOW)
        .unwrap();
    for (n, member) in [writer, stale].into_iter().enumerate() {
        world
            .node(&creator.peer)
            .grant(
                &creator.device.signing,
                &source,
                MemberAdmission {
                    subject: &member.device.signing,
                    kem_key: &member.device.encapsulation,
                    chain: &member.chain,
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                idem(10 + n as u64),
                NOW,
            )
            .unwrap();
        world.node(&member.peer).join(&source);
    }
    world.settle();
    world.say(
        &stale.peer,
        &stale.device.signing,
        &source,
        "From the stale build",
    );
    world.settle();

    // The owners rotate to hybrid keys. The stale build cannot verify the
    // rotations; the owner of the stale node made its new key elsewhere.
    let policy = policy(&source, &[creator, writer, stale]);
    for party in &parties {
        if party.peer == stale.peer {
            journal(&mut world, &stale.peer, &mut stale_journal);
        }
        let pinned = pin_policy(world.node(&party.peer), &policy);
        if party.peer == stale.peer {
            stale_journal.extend(pinned);
        }
        for other in &parties {
            let pinned = world.node(&party.peer).pin_owner(
                other.pin.clone(),
                &[other.root.clone(), other.rotation.clone()],
            );
            assert_eq!(pinned.is_ok(), party.peer != stale.peer);
        }
        if party.peer != stale.peer {
            party.holds_next(world.node(&party.peer));
        }
    }
    let draft = world
        .node(&creator.peer)
        .propose_migration(
            &creator.device.signing,
            &source,
            &SuccessorDraft {
                suite: Hybrid::ID,
                name: "successor".into(),
                terms: ChannelTerms::default(),
            },
        )
        .unwrap();
    let successor = draft.roster.successor().clone();
    assert!(draft.roster.seated(&stale.next.signing).is_some());
    let certificate = certify(&draft, &policy, &[creator, writer]);
    let migration = certificate.proposal().id(&world.registry).unwrap();
    apply(world.node(&creator.peer), &certificate, &draft);
    world
        .node(&creator.peer)
        .activate_successor(&creator.next.signing, &source, NOW)
        .unwrap();
    world.node(&writer.peer).join(&successor);
    world.settle();

    // The stale node verified the certificate and the boundary, refused the
    // successor, and reports its suite. The source stays open there.
    let stale_node = world.node(&stale.peer);
    assert!(stale_node.succession(&source).is_none());
    let notices: Vec<_> = stale_node.unsupported_successors().cloned().collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].source, source);
    assert_eq!(notices[0].successor, successor);
    assert_eq!(notices[0].migration, migration);
    assert_eq!(notices[0].suite(), Hybrid::ID);
    let first_count = notices[0].count;
    // Further offers are counted and not pulled again.
    world.round();
    let stale_node = world.node(&stale.peer);
    assert!(stale_node.unsupported_successors().next().unwrap().count > first_count);
    assert!(
        stale_node
            .take_stored()
            .iter()
            .all(|record| !matches!(record, Stored::MigrationCutover(_)))
    );
    // A peer that applied the cutover has no notice.
    assert_eq!(world.node(&writer.peer).unsupported_successors().count(), 0);
    // The notice expires once no peer offers the cutover.
    let revision = world.node(&stale.peer).version_revision();
    world
        .node(&stale.peer)
        .expire_version_observations(NOW + 60_000);
    assert_eq!(world.node(&stale.peer).unsupported_successors().count(), 0);
    assert_ne!(world.node(&stale.peer).version_revision(), revision);

    // Upgrading: the node restarts with the hybrid suite from its journal,
    // pins the rotations, and holds its owner's new key. It applies the
    // cutover a peer offers and joins the successor.
    world.say(
        &creator.peer,
        &creator.next.signing,
        &successor,
        "Written before the upgrade",
    );
    world.settle();
    journal(&mut world, &stale.peer, &mut stale_journal);
    world.nodes.remove(&stale.peer);
    let mut upgraded = stale.node(Registry::default(), "stale upgraded");
    for record in stale_journal {
        upgraded.restore(record).unwrap();
    }
    upgraded.restored();
    for other in &parties {
        upgraded
            .pin_owner(
                other.pin.clone(),
                &[other.root.clone(), other.rotation.clone()],
            )
            .unwrap();
    }
    stale.holds_next(&mut upgraded);
    world.nodes.insert(stale.peer.clone(), upgraded);
    world.settle();
    let upgraded = world.node(&stale.peer);
    assert_eq!(upgraded.succession(&source).unwrap().successor, successor);
    assert_eq!(upgraded.unsupported_successors().count(), 0);
    upgraded.join(&successor);
    world.settle();
    assert_eq!(
        readable(world.node(&stale.peer), &stale.next.signing, &successor),
        ["Written before the upgrade"]
    );
    assert_eq!(
        readable(world.node(&stale.peer), &stale.device.signing, &source),
        ["From the stale build"]
    );
}

#[test]
fn an_authenticated_cutover_refuses_a_substitute_suite() {
    let names = ["creator", "writer"];
    let parties: Vec<Participant> = names
        .iter()
        .map(|name| Participant::new(name, airc_crypto::suites::Classic::ID, Hybrid::ID, true))
        .collect();
    let [creator, writer] = parties.as_slice() else {
        unreachable!()
    };
    let mut world = World::new(3_105);
    for party in &parties {
        let mut node = party.node(Registry::default(), &format!("substitute {:?}", party.peer));
        for other in &parties {
            node.pin_owner(other.pin.clone(), std::slice::from_ref(&other.root))
                .unwrap();
        }
        world.nodes.insert(party.peer.clone(), node);
    }
    let source = world
        .node(&creator.peer)
        .create_channel(&creator.device.signing, "source", &[], idem(1), NOW)
        .unwrap();
    world
        .node(&creator.peer)
        .grant(
            &creator.device.signing,
            &source,
            MemberAdmission {
                subject: &writer.device.signing,
                kem_key: &writer.device.encapsulation,
                chain: &writer.chain,
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.node(&writer.peer).join(&source);
    world.settle();
    let policy = policy(&source, &[creator, writer]);
    for party in &parties {
        pin_policy(world.node(&party.peer), &policy);
        for other in &parties {
            world
                .node(&party.peer)
                .pin_owner(
                    other.pin.clone(),
                    &[other.root.clone(), other.rotation.clone()],
                )
                .unwrap();
        }
    }
    let draft = world
        .node(&creator.peer)
        .propose_migration(
            &creator.device.signing,
            &source,
            &SuccessorDraft {
                suite: Hybrid::ID,
                name: "successor".into(),
                terms: ChannelTerms::default(),
            },
        )
        .unwrap();
    let certificate = certify(&draft, &policy, &[creator, writer]);
    let registry = world.registry.clone();

    // The same seats and terms under the post-quantum suite: another
    // successor and another roster commitment.
    let genesis = draft.roster.genesis().unwrap();
    let substitute_seats: Vec<MigrationSeat> = draft
        .roster
        .seats()
        .iter()
        .map(|seat| {
            let keys = Keys::new(PostQuantum::ID, &format!("substitute {:?}", seat.owner));
            MigrationSeat {
                identity: keys.signing,
                kem_key: keys.encapsulation,
                ..seat.clone()
            }
        })
        .collect();
    let substitute = MigrationRoster::group(
        SuccessorTerms {
            name: genesis.name.clone(),
            nonce: genesis.nonce,
            max_hops: genesis.max_hops,
            sub_lifetime_ms: genesis.sub_lifetime_ms,
            max_subs: genesis.max_subs,
        },
        substitute_seats,
        &registry,
    )
    .unwrap();
    assert_eq!(substitute.successor().suite(), PostQuantum::ID);
    let node = world.node(&writer.peer);
    assert!(
        node.apply_migration(&certificate, &draft.history, &substitute, None)
            .is_err()
    );

    // A proposal that names the substitute does not carry the votes for
    // the hybrid successor.
    let mut swapped = draft.proposal.clone();
    swapped.successor = substitute.successor().clone();
    swapped.roster = substitute.commitment(&registry).unwrap();
    let votes = [creator, writer]
        .map(|party| {
            draft
                .proposal
                .endorse(
                    &draft.proposal.policy,
                    &policy,
                    &party.voter.secret,
                    &registry,
                )
                .unwrap()
        })
        .to_vec();
    let forged = MigrationCertificate::new(swapped, votes).unwrap();
    assert!(node.verify_migration_certificate(&forged).is_err());
    assert!(
        node.apply_migration(&forged, &draft.history, &substitute, None)
            .is_err()
    );
    // A successor of one suite with a roster commitment of another is not a
    // proposal.
    let mut mixed = draft.proposal.clone();
    mixed.successor = substitute.successor().clone();
    assert!(mixed.id(&registry).is_err());

    // Nothing was applied; the certified evidence still applies.
    assert!(node.succession(&source).is_none());
    apply(node, &certificate, &draft);
    assert_eq!(
        node.succession(&source).unwrap().successor,
        *draft.roster.successor()
    );
}
