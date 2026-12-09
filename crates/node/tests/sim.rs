//! Nodes on the simulated network.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{
    KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey, SeededEntropy, SuiteId,
};
use airc_net::sim::SimNet;
use airc_net::{Datagram, PeerId};
use airc_node::{
    ActivityPreview, Error, ForwardMessage, LeaseRequest, MemberAdmission, Node,
    QuorumLeaseRequest, Quota, ReactionUpdate, Reject, Stored, SubIdentityAdmission,
    SubchannelDraft,
};
use airc_proto::owner::OwnerKeys;
use airc_proto::{
    AclOp, Body, Chain, ChannelId, ChannelScope, Content, ContractOp, Declaration, Delegation,
    Envelope, EpochKeys, Grant, HistoryAccess, IdemKey, KeyBundle, KeyUpdate, Mention,
    MentionTarget, MsgId, Observer, ParticipantKind, Role, Sealed, Signed, Slot, TransportKind,
    Wire, Wrap,
};

mod common;

use common::{Identity, chat_texts};

#[path = "sim/acl_benchmark.rs"]
mod acl_benchmark;
#[path = "sim/attachments.rs"]
mod attachments;
#[path = "sim/bare_headers.rs"]
mod bare_headers;
#[path = "sim/benchmark.rs"]
mod benchmark;
#[path = "sim/checkpoints.rs"]
mod checkpoints;
#[path = "sim/contracts.rs"]
mod contracts;
#[path = "sim/format.rs"]
mod format;
#[path = "sim/keys.rs"]
mod keys;
#[path = "sim/mailbox.rs"]
mod mailbox;
#[path = "sim/migration.rs"]
mod migration;
#[path = "sim/quorum.rs"]
mod quorum;
#[path = "sim/restart.rs"]
mod restart;
#[path = "sim/revisions.rs"]
mod revisions;
#[path = "sim/rotation.rs"]
mod rotation;
#[path = "sim/signing_hold.rs"]
mod signing_hold;
#[path = "sim/social.rs"]
mod social;
#[path = "sim/subchannels.rs"]
mod subchannels;
#[path = "sim/subs.rs"]
mod subs;
#[path = "sim/suite_migration.rs"]
mod suite_migration;

const NOW: u64 = 1_000_000;

/// The classic signing key pair of [`Identity::named`] `seed`.
fn key(seed: &str) -> (SecretKey, PublicKey) {
    let identity = Identity::named(&Registry::default(), Classic::ID, seed);
    (identity.secret, identity.keys.signing)
}

/// The classic KEM key pair of [`Identity::named`] `seed`.
fn kem(seed: &str) -> (KemSecretKey, KemPublicKey) {
    let identity = Identity::named(&Registry::default(), Classic::ID, seed);
    (identity.kem, identity.keys.encapsulation)
}

/// Distinct retry key per call site.
fn idem(n: u64) -> IdemKey {
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&n.to_le_bytes());
    IdemKey(key)
}

/// The bytes before the sync version in a release advertisement.
const RELEASE_PREFIX: &[u8] = b"\0AIRC\x03\x01";

struct World {
    net: SimNet,
    registry: Registry,
    suite: SuiteId,
    nodes: BTreeMap<PeerId, Node>,
    /// KEM key of every identity, as an inviter would have been given it.
    kems: BTreeMap<PublicKey, KemPublicKey>,
    /// Every datagram put on the network.
    sent: Vec<Vec<u8>>,
    /// Nodes whose datagrams travel as sync 9, that drop sync 10, and whose
    /// release advertisements report sync 9, as a build of that version
    /// would.
    sync9: BTreeSet<PeerId>,
    next_idem: u64,
}

impl World {
    fn new(seed: u64) -> Self {
        Self::with_suite(seed, Registry::default(), Classic::ID)
    }

    fn hybrid(seed: u64) -> Self {
        Self::with_suite(seed, Registry::default(), Hybrid::ID)
    }

    fn with_suite(seed: u64, registry: Registry, suite: SuiteId) -> Self {
        Self {
            net: SimNet::new(seed),
            registry,
            suite,
            nodes: BTreeMap::new(),
            kems: BTreeMap::new(),
            sent: Vec::new(),
            sync9: BTreeSet::new(),
            next_idem: 1 << 32,
        }
    }

    /// Adds a node holding one owner identity derived from `name`.
    fn add(&mut self, name: &str) -> (PeerId, PublicKey) {
        self.add_device(name, name)
    }

    /// Adds a node named `device` holding the identity derived from `name`.
    fn add_device(&mut self, device: &str, name: &str) -> (PeerId, PublicKey) {
        let peer = PeerId(device.as_bytes().to_vec());
        let (node, keys) = self.detached_node(device, name, device);
        self.kems.insert(keys.signing.clone(), keys.encapsulation);
        self.nodes.insert(peer.clone(), node);
        (peer, keys.signing)
    }

    /// A node at endpoint `device` with entropy seeded by `seed`, holding
    /// the identity derived from `name`, outside the world: a new device,
    /// or a restarted or restored one. Returns the identity's public keys.
    fn detached_node(&self, device: &str, name: &str, seed: &str) -> (Node, OwnerKeys) {
        let keys = Identity::named(&self.registry, self.suite, name);
        let mut node = common::node(self.registry.clone(), device.as_bytes(), seed.as_bytes());
        node.add_identity(keys.secret, keys.kem, &[], NOW).unwrap();
        (node, keys.keys)
    }

    fn node(&mut self, peer: &PeerId) -> &mut Node {
        self.nodes.get_mut(peer).unwrap()
    }

    fn fresh(&mut self) -> IdemKey {
        self.next_idem += 1;
        idem(self.next_idem)
    }

    fn flush(&mut self) {
        for node in self.nodes.values_mut() {
            for mut datagram in node.take_outbox() {
                if self.sync9.contains(&datagram.from) && datagram.bytes.starts_with(RELEASE_PREFIX)
                {
                    datagram.bytes[RELEASE_PREFIX.len()] = airc_proto::MIN_WIRE_VERSION;
                }
                if datagram.bytes.first() == Some(&airc_proto::WIRE_VERSION) {
                    if self.sync9.contains(&datagram.to) {
                        continue;
                    }
                    if self.sync9.contains(&datagram.from) {
                        let wire = Wire::from_bytes(&datagram.bytes).unwrap();
                        datagram.bytes = wire.to_bytes_as(airc_proto::MIN_WIRE_VERSION).unwrap();
                    }
                }
                self.sent.push(datagram.bytes.clone());
                self.net.send(datagram);
            }
        }
    }

    /// Delivers until the network is idle.
    fn run(&mut self) {
        self.flush();
        while let Some(datagram) = self.net.deliver() {
            if let Some(node) = self.nodes.get_mut(&datagram.to) {
                node.handle(&datagram, NOW);
            }
            self.flush();
        }
    }

    /// Every node advertises its release to every other node, as daemons
    /// do periodically, and starts a round with it.
    fn round(&mut self) {
        let peers: Vec<PeerId> = self.nodes.keys().cloned().collect();
        for a in &peers {
            for b in &peers {
                if a != b {
                    self.node(a).announce_release(b);
                    self.node(a).sync(b, NOW).unwrap();
                }
            }
        }
        self.run();
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.round();
        }
    }

    fn say(&mut self, peer: &PeerId, me: &PublicKey, channel: &ChannelId, text: &str) -> MsgId {
        let key = self.fresh();
        self.node(peer)
            .send(me, channel, Content::text(text), None, key, NOW)
            .unwrap()
    }

    fn grant(
        &mut self,
        peer: &PeerId,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        role: Role,
        history: HistoryAccess,
    ) -> MsgId {
        let key = self.fresh();
        let kem = self.kems[subject].clone();
        self.node(peer)
            .grant(
                me,
                channel,
                MemberAdmission {
                    subject,
                    kem_key: &kem,
                    chain: &[],
                    role,
                    history,
                },
                key,
                NOW,
            )
            .unwrap()
    }

    /// Chat texts `me` can read on `peer`, in read order.
    fn chats(&mut self, peer: &PeerId, me: &PublicKey, channel: &ChannelId) -> Vec<String> {
        chat_texts(self.node(peer).read(me, channel, 0, usize::MAX).unwrap())
    }

    fn valid(&mut self, peer: &PeerId, channel: &ChannelId) -> BTreeSet<MsgId> {
        self.node(peer).valid_ids(channel).unwrap()
    }

    /// Runs rounds until `peer` holds every valid entry `source` holds, and
    /// fails after 20 rounds without progress. Returns the rounds run.
    fn catch_up(&mut self, source: &PeerId, peer: &PeerId, channel: &ChannelId) -> usize {
        let target = self.valid(source, channel);
        self.catch_up_to(&target, peer, channel)
    }

    /// Runs rounds until `peer` holds every entry of `target` as valid, and
    /// fails after 20 rounds without progress. Returns the rounds run.
    fn catch_up_to(
        &mut self,
        target: &BTreeSet<MsgId>,
        peer: &PeerId,
        channel: &ChannelId,
    ) -> usize {
        let (mut rounds, mut idle) = (0, 0);
        let mut held = self.valid(peer, channel).len();
        while !target.is_subset(&self.valid(peer, channel)) {
            self.round();
            rounds += 1;
            let now = self.valid(peer, channel).len();
            idle = if now == held { idle + 1 } else { 0 };
            held = now;
            assert!(
                idle < 20,
                "catch-up stalls at {held} of {} valid entries",
                target.len()
            );
        }
        rounds
    }

    fn inject(&mut self, from: &PeerId, to: &PeerId, wire: &Wire) {
        let datagram = Datagram {
            from: from.clone(),
            to: to.clone(),
            bytes: wire.to_bytes().unwrap(),
        };
        self.node(to).handle(&datagram, NOW);
    }
}

/// Channel created by the first node, with the others admitted as writers
/// with full history and everything synced.
fn shared_channel(world: &mut World, names: &[&str]) -> (ChannelId, Vec<(PeerId, PublicKey)>) {
    let parties: Vec<(PeerId, PublicKey)> = names.iter().map(|name| world.add(name)).collect();
    let (creator_peer, creator) = parties[0].clone();
    let channel = world
        .node(&creator_peer)
        .create_channel(&creator, "ops", &[], idem(1), NOW)
        .unwrap();
    for (peer, identity) in &parties[1..] {
        world.grant(
            &creator_peer,
            &creator,
            &channel,
            identity,
            Role::Writer,
            HistoryAccess::Full,
        );
        world.node(peer).join(&channel);
    }
    world.settle();
    (channel, parties)
}

#[test]
fn members_converge_and_mentions_address() {
    let mut world = World::new(1);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());

    world.say(&b, &bob, &channel, "hi");
    let content = Content {
        text: "@bob status?".into(),
        mentions: vec![Mention {
            target: MentionTarget::Identity(bob.clone()),
            span: None,
        }],
        attachments: Vec::new(),
    };
    let mention = world
        .node(&a)
        .send(&alice, &channel, content, None, idem(2), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "@bob in text only");
    world.settle();

    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));
    assert_eq!(world.valid(&a, &channel).len(), 5);
    assert_eq!(
        world.node(&a).members(&channel).unwrap(),
        world.node(&b).members(&channel).unwrap()
    );
    let addressed: Vec<MsgId> = world
        .node(&b)
        .read(&bob, &channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|item| item.addressed)
        .map(|item| item.id)
        .collect();
    assert_eq!(addressed, vec![mention]);
    let to_alice = world
        .node(&a)
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap();
    assert!(to_alice.iter().all(|item| !item.addressed));
}

#[test]
fn replies_address_the_identities_that_watch_their_thread() {
    let mut world = World::new(3);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dave"]);
    let [(a, alice), (b, bob), (c, carol), (d, dave)] = [0, 1, 2, 3].map(|i| parties[i].clone());
    let mut key = 100;
    let mut send = |world: &mut World,
                    peer: &PeerId,
                    me: &PublicKey,
                    text: &str,
                    mention: Option<&PublicKey>,
                    reply_to: Option<&MsgId>| {
        key += 1;
        let content = Content {
            text: text.into(),
            mentions: mention
                .map(|target| Mention {
                    target: MentionTarget::Identity(target.clone()),
                    span: None,
                })
                .into_iter()
                .collect(),
            attachments: Vec::new(),
        };
        let id = world
            .node(peer)
            .send(me, &channel, content, reply_to.cloned(), idem(key), NOW)
            .unwrap();
        world.settle();
        id
    };
    let addressed = |world: &mut World, peer: &PeerId, me: &PublicKey| -> Vec<MsgId> {
        let node = world.node(peer);
        let expected: Vec<_> = node
            .read(me, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter(|item| item.addressed)
            .map(|item| item.id)
            .collect();
        let indexed: Vec<_> = node
            .read_addressed(me, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(indexed, expected);
        indexed
    };

    // Alice starts a thread that mentions bob. Carol and dave are neither
    // its author nor mentioned in it.
    let root = send(&mut world, &a, &alice, "@bob look", Some(&bob), None);
    let first = send(&mut world, &c, &carol, "first", None, Some(&root));
    assert_eq!(
        addressed(&mut world, &a, &alice),
        std::slice::from_ref(&first)
    );
    assert_eq!(
        addressed(&mut world, &b, &bob),
        [root.clone(), first.clone()]
    );
    assert!(addressed(&mut world, &c, &carol).is_empty());
    assert!(addressed(&mut world, &d, &dave).is_empty());

    // Carol replied, so later replies address her; her own do not. A reply
    // to a reply belongs to the same thread.
    let second = send(&mut world, &b, &bob, "second", None, Some(&first));
    assert_eq!(
        addressed(&mut world, &c, &carol),
        std::slice::from_ref(&second)
    );
    assert_eq!(
        addressed(&mut world, &b, &bob),
        [root.clone(), first.clone()]
    );
    assert!(addressed(&mut world, &d, &dave).is_empty());

    // Dave chooses to watch, from a reply of the thread. The choice covers
    // the replies already held.
    let watch = world
        .node(&d)
        .watch_thread(&dave, &channel, &second, Some(true))
        .unwrap()
        .unwrap();
    assert_eq!(
        (watch.root.clone(), watch.watched, watch.choice),
        (root.clone(), true, Some(true))
    );
    assert_eq!(
        addressed(&mut world, &d, &dave),
        [first.clone(), second.clone()]
    );

    // Bob stops watching. A reply that mentions him still addresses him.
    let watch = world
        .node(&b)
        .thread_watch(&bob, &channel, &root)
        .unwrap()
        .unwrap();
    assert_eq!((watch.watched, watch.choice), (true, None));
    world
        .node(&b)
        .watch_thread(&bob, &channel, &root, Some(false))
        .unwrap();
    let third = send(&mut world, &a, &alice, "third", None, Some(&root));
    let fourth = send(
        &mut world,
        &a,
        &alice,
        "@bob fourth",
        Some(&bob),
        Some(&root),
    );
    assert_eq!(
        addressed(&mut world, &b, &bob),
        [root.clone(), fourth.clone()]
    );
    assert_eq!(
        addressed(&mut world, &c, &carol),
        [second, third.clone(), fourth]
    );
    assert_eq!(
        world.node(&b).thread_choices(&bob, &channel),
        [(root.clone(), false)].into_iter().collect()
    );
    // The activity of every message of the thread carries the state of
    // the reader's watch.
    let watched = |world: &mut World, peer: &PeerId, me: &PublicKey| -> Vec<Option<bool>> {
        world
            .node(peer)
            .activity(me, &channel, None, &[root.clone(), third.clone()])
            .unwrap()
            .into_iter()
            .map(|activity| activity.watched)
            .collect()
    };
    assert_eq!(watched(&mut world, &b, &bob), [Some(false), Some(false)]);
    assert_eq!(watched(&mut world, &d, &dave), [Some(true), Some(true)]);

    // Clearing the choice restores the default.
    let watch = world
        .node(&b)
        .watch_thread(&bob, &channel, &root, None)
        .unwrap()
        .unwrap();
    assert_eq!((watch.watched, watch.choice), (true, None));
    assert!(world.node(&b).thread_choices(&bob, &channel).is_empty());

    // A message outside the thread addresses nobody through it.
    let aside = send(&mut world, &c, &carol, "aside", None, None);
    assert!(!addressed(&mut world, &a, &alice).contains(&aside));
}

#[test]
fn a_direct_channel_opens_for_a_member_of_a_shared_channel_and_is_keyed_by_the_first_entry() {
    let mut world = World::new(2);
    let (_, carol) = world.add("carol");
    let (group, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());

    let before = world.node(&a).channels().count();
    // Alice stated bob's KEM key when she admitted him. Until bob writes
    // under that admission, nothing of his confirms it.
    assert!(matches!(
        world.node(&a).direct(&alice, &bob),
        Err(airc_node::Error::UnconfirmedKey)
    ));
    let admitted = world
        .node(&b)
        .read(&bob, &group, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|entry| matches!(&entry.body, Body::Acl(AclOp::Grant(grant)) if grant.subject == bob))
        .unwrap()
        .id;
    let mut legacy = Envelope::new(
        group.clone(),
        bob.clone(),
        0,
        None,
        Body::KeyRequest { delivery: None },
    );
    legacy.version = airc_proto::LEGACY_ENVELOPE_VERSION;
    legacy.timestamp_ms = NOW;
    legacy.auth.push(admitted);
    let registry = Registry::default();
    let signed = legacy.seal(&key("bob").0, &registry).unwrap();
    let id = Envelope::open(&signed, &registry).unwrap().id;
    let wire = Wire::Envelopes(vec![signed]);
    world.inject(&b, &a, &wire);
    world.inject(&a, &b, &wire);
    assert!(world.node(&a).export(&group, &id).is_some());
    assert_eq!(
        world.node(&a).direct(&alice, &bob),
        Err(Error::UnconfirmedKey)
    );

    world.say(&b, &bob, &group, "here");
    world.settle();
    let channel = world.node(&a).direct(&alice, &bob).unwrap();
    assert!(channel.is_direct());
    assert_ne!(channel, group);
    assert_eq!(world.node(&a).direct(&alice, &bob).unwrap(), channel);
    assert_eq!(world.node(&a).channels().count(), before + 1);
    assert_eq!(
        world.node(&a).direct_peer(&alice, &channel),
        Some(bob.clone())
    );
    assert!(world.chats(&a, &alice, &channel).is_empty());
    // Nothing tells alice the KEM key of an identity she shares no channel
    // with.
    assert!(matches!(
        world.node(&a).direct(&alice, &carol),
        Err(airc_node::Error::UnconfirmedKey)
    ));
    assert_eq!(world.node(&a).channels().count(), before + 1);
    // Opening wrote nothing: bob does not hold the channel.
    world.settle();
    assert!(!world.node(&b).channels().any(|held| *held == channel));

    world.say(&a, &alice, &channel, "psst");
    world.settle();
    world.say(&b, &bob, &channel, "yes?");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["psst", "yes?"]);
    assert_eq!(world.chats(&b, &bob, &channel), ["psst", "yes?"]);
}

#[test]
fn an_identity_writes_nothing_where_the_key_recorded_for_it_is_not_its_own() {
    let mut world = World::new(2);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let group = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    // Alice admits bob and records carol's KEM key as his.
    world
        .node(&a)
        .grant(
            &alice,
            &group,
            MemberAdmission {
                subject: &bob,
                kem_key: &kem("carol").1,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.grant(
        &a,
        &alice,
        &group,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&group);
    world.node(&c).join(&group);
    world.settle();

    // Bob's node refuses: an entry of his would confirm the key.
    assert!(matches!(
        world
            .node(&b)
            .send(&bob, &group, Content::text("hi"), None, idem(3), NOW),
        Err(airc_node::Error::WrongKey)
    ));
    world.settle();
    // Nobody opens a direct channel to bob from the group's record.
    assert!(matches!(
        world.node(&c).direct(&carol, &bob),
        Err(airc_node::Error::UnconfirmedKey)
    ));
    assert!(matches!(
        world.node(&a).direct(&alice, &bob),
        Err(airc_node::Error::UnconfirmedKey)
    ));
    // Alice created the channel: she stated her own key.
    assert!(world.node(&c).direct(&carol, &alice).is_ok());
    // Carol's key is her own: one entry confirms it.
    world.say(&c, &carol, &group, "hello");
    world.settle();
    assert!(world.node(&a).direct(&alice, &carol).is_ok());
}

#[test]
fn direct_messages_reach_only_the_two_members() {
    direct_message_exchange(World::new(2));
}

#[test]
fn hybrid_direct_epochs_reach_only_the_two_members() {
    direct_message_exchange(World::hybrid(2));
}

fn direct_message_exchange(mut world: World) {
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, _carol) = world.add("carol");
    world.settle();

    let bob_kem = world.kems[&bob].clone();
    let (channel, first) = world
        .node(&a)
        .dm(
            &alice,
            &bob,
            Some(&bob_kem),
            Content::text("psst"),
            idem(1),
            NOW,
        )
        .unwrap();
    world.settle();
    let (same, _) = world
        .node(&b)
        .dm(&bob, &alice, None, Content::text("yes?"), idem(2), NOW)
        .unwrap();
    world.settle();

    assert!(channel.is_direct());
    assert_eq!(channel.suite(), world.suite);
    assert_eq!(channel, same);
    assert_eq!(world.chats(&a, &alice, &channel), ["psst", "yes?"]);
    assert_eq!(world.chats(&b, &bob, &channel), ["psst", "yes?"]);
    let received = world.node(&b).read(&bob, &channel, 0, 2).unwrap();
    assert!(matches!(received[0].body, Body::Acl(AclOp::Rekey(_))) && !received[0].addressed);
    assert_eq!(
        (received[1].id.clone(), received[1].addressed),
        (first.clone(), true)
    );
    // A direct channel has no thread watching.
    let activity = world
        .node(&b)
        .activity(&bob, &channel, None, std::slice::from_ref(&first))
        .unwrap();
    assert_eq!(activity[0].watched, None);
    assert_eq!(world.node(&c).channels().count(), 0);
}

#[test]
fn a_new_member_gets_full_history_or_new_messages_only() {
    let mut world = World::new(3);
    let (a, alice) = world.add("alice");
    let (b, newcomer) = world.add("new-only");
    let (c, veteran) = world.add("full-history");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "one");
    world.say(&a, &alice, &channel, "two");

    world.grant(
        &a,
        &alice,
        &channel,
        &newcomer,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.grant(
        &a,
        &alice,
        &channel,
        &veteran,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&channel);
    world.node(&c).join(&channel);
    world.say(&a, &alice, &channel, "three");
    world.settle();

    assert_eq!(world.chats(&c, &veteran, &channel), ["one", "two", "three"]);
    assert_eq!(world.chats(&b, &newcomer, &channel), ["three"]);
    // The restricted node was never sent the earlier messages, and it still
    // resolves the same membership.
    assert_eq!(
        world.node(&b).held(&channel) + 2,
        world.node(&c).held(&channel)
    );
    assert_eq!(
        world.node(&b).members(&channel).unwrap(),
        world.node(&a).members(&channel).unwrap()
    );
    // It can post, and full members accept the post.
    world.say(&b, &newcomer, &channel, "four");
    world.settle();
    assert_eq!(
        world.chats(&c, &veteran, &channel),
        ["one", "two", "three", "four"]
    );

    // Raising the grant to full history releases the withheld messages.
    world.grant(
        &a,
        &alice,
        &channel,
        &newcomer,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.settle();
    let mut after = world.chats(&b, &newcomer, &channel);
    after.sort();
    assert_eq!(after, ["four", "one", "three", "two"]);
}

#[test]
fn history_is_filtered_per_identity_on_a_shared_node() {
    let mut world = World::new(4);
    let (a, alice) = world.add("alice");
    let (secret, agent) = key("agent");
    let delegation = Delegation {
        issuer: alice.clone(),
        subject: agent.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Any,
        not_before_ms: 0,
        not_after_ms: Some(NOW + 1),
        sub: false,
    };
    let chain = vec![Signed::seal(&delegation, &key("alice").0, &Registry::default()).unwrap()];
    world
        .node(&a)
        .add_identity(secret, kem("agent").0, &chain, NOW)
        .unwrap();

    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "before");
    world
        .node(&a)
        .grant(
            &alice,
            &channel,
            MemberAdmission {
                subject: &agent,
                kem_key: &kem("agent").1,
                chain: &chain,
                role: Role::Writer,
                history: HistoryAccess::FromGrant,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.say(&a, &alice, &channel, "after");

    assert_eq!(world.chats(&a, &alice, &channel), ["before", "after"]);
    assert_eq!(world.chats(&a, &agent, &channel), ["after"]);
    let member = &world.node(&a).members(&channel).unwrap()[&agent];
    assert_eq!(
        (&member.owner, member.kind),
        (&alice, Some(ParticipantKind::Agent))
    );

    // A grant whose chain is expired at the grant's own timestamp is refused.
    let (_, late) = key("late");
    let expired = Delegation {
        subject: late.clone(),
        not_after_ms: Some(NOW),
        sub: false,
        ..delegation
    };
    let expired = vec![Signed::seal(&expired, &key("alice").0, &Registry::default()).unwrap()];
    let refused = world.node(&a).grant(
        &alice,
        &channel,
        MemberAdmission {
            subject: &late,
            kem_key: &kem("late").1,
            chain: &expired,
            role: Role::Reader,
            history: HistoryAccess::Full,
        },
        idem(3),
        NOW,
    );
    assert_eq!(refused, Err(Error::Rejected(Reject::Chain)));
}

#[test]
fn repeated_operations_take_effect_once() {
    let mut world = World::new(5);
    world.net.set_duplicate_per_mille(1000);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");

    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let again = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW + 5)
        .unwrap();
    assert_eq!(channel, again);
    assert_eq!(world.node(&a).held(&channel), 1);

    let grant = |world: &mut World, now| {
        world
            .node(&a)
            .grant(
                &alice,
                &channel,
                MemberAdmission {
                    subject: &bob,
                    kem_key: &kem("bob").1,
                    chain: &[],
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                idem(2),
                now,
            )
            .unwrap()
    };
    assert_eq!(grant(&mut world, NOW), grant(&mut world, NOW + 5));

    let send = |world: &mut World, text: &str| {
        world
            .node(&a)
            .send(&alice, &channel, Content::text(text), None, idem(3), NOW)
            .unwrap()
    };
    assert_eq!(
        send(&mut world, "once"),
        send(&mut world, "retried with other text")
    );
    assert_eq!(world.node(&a).held(&channel), 3);

    // Every datagram is delivered twice.
    world.node(&b).join(&channel);
    world.settle();
    assert_eq!(world.node(&b).held(&channel), 3);
    assert_eq!(world.chats(&b, &bob, &channel), ["once"]);
    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));

    world.node(&b).ack(&bob, &channel, 3);
    world.node(&b).ack(&bob, &channel, 1);
    assert_eq!(world.node(&b).cursor(&bob, &channel), 3);
    assert!(
        world
            .node(&b)
            .read(&bob, &channel, 3, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn replicas_converge_after_loss_duplication_and_reordering() {
    for seed in 0..25 {
        let mut world = World::new(seed);
        let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
        world.net.set_drop_per_mille(300);
        world.net.set_duplicate_per_mille(300);
        for step in 0..6 {
            for (peer, identity) in &parties {
                world.say(peer, identity, &channel, &format!("{step}"));
            }
            world.round();
        }
        world.net.set_drop_per_mille(0);
        world.settle();

        let expected = world.valid(&parties[0].0, &channel);
        assert_eq!(expected.len(), 3 + 18, "seed {seed}");
        for (peer, _) in &parties[1..] {
            assert_eq!(world.valid(peer, &channel), expected, "seed {seed}");
        }
    }
}

#[test]
fn partitioned_sides_merge_on_heal() {
    let mut world = World::new(6);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (c, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());

    world
        .net
        .partition(std::slice::from_ref(&a), &[b.clone(), c.clone()]);
    world.say(&a, &alice, &channel, "alone");
    world.say(&b, &bob, &channel, "together 1");
    world.say(&c, &carol, &channel, "together 2");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["alone"]);
    assert_eq!(world.chats(&b, &bob, &channel).len(), 2);

    world.net.heal();
    world.settle();
    let merged = world.valid(&a, &channel);
    assert_eq!(merged.len(), 3 + 3);
    assert_eq!(world.valid(&b, &channel), merged);
    assert_eq!(world.valid(&c, &channel), merged);
}

#[test]
fn entries_written_after_a_revoke_are_void() {
    let mut world = World::new(7);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "mallory"]);
    let ((a, alice), (b, bob), (m, mallory)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    world.say(&m, &mallory, &channel, "before");
    world.settle();

    // Mallory does not hear of the revoke and keeps writing under the
    // membership state it last saw.
    world
        .net
        .partition(std::slice::from_ref(&m), &[a.clone(), b.clone()]);
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &mallory, key, NOW)
        .unwrap();
    world.say(&m, &mallory, &channel, "after 1");
    world.say(&m, &mallory, &channel, "after 2");
    world.settle();
    world.net.heal();
    world.settle();

    for (peer, reader) in [(&a, &alice), (&b, &bob)] {
        assert_eq!(world.chats(peer, reader, &channel), ["before"]);
        assert!(
            !world
                .node(peer)
                .members(&channel)
                .unwrap()
                .contains_key(&mallory)
        );
    }
    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));
    // Mallory's node learns of the revoke and reaches the same verdict.
    assert!(
        !world
            .node(&m)
            .members(&channel)
            .unwrap()
            .contains_key(&mallory)
    );
    assert_eq!(
        world.say_result(&m, &mallory, &channel, "again"),
        Err(Error::NoKey)
    );
}

impl World {
    fn say_result(
        &mut self,
        peer: &PeerId,
        me: &PublicKey,
        channel: &ChannelId,
        text: &str,
    ) -> Result<MsgId, Error> {
        let key = self.fresh();
        self.node(peer)
            .send(me, channel, Content::text(text), None, key, NOW)
    }
}

#[test]
fn a_revoke_beats_a_concurrent_grant_by_the_revoked_admin() {
    let mut world = World::new(8);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &channel, &bob, Role::Admin, HistoryAccess::Full);
    world.node(&b).join(&channel);
    world.node(&c).join(&channel);
    world.settle();

    world
        .net
        .partition(std::slice::from_ref(&a), &[b.clone(), c.clone()]);
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &bob, key, NOW)
        .unwrap();
    world.grant(
        &b,
        &bob,
        &channel,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.settle();
    assert!(
        world
            .node(&b)
            .members(&channel)
            .unwrap()
            .contains_key(&carol)
    );

    world.net.heal();
    world.settle();
    for peer in [&a, &b] {
        let members = world.node(peer).members(&channel).unwrap();
        assert_eq!(members.keys().collect::<Vec<_>>(), [&alice], "{peer:?}");
    }
}

#[test]
fn equivocation_is_detected_and_voids_the_fork_on_every_node() {
    let mut world = World::new(9);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "mallory"]);
    let ((a, alice), (b, bob), (m1, mallory)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    // A second node holds Mallory's keys and so receives the channel keys too.
    let (m2, _) = world.add_device("mallory-2", "mallory");
    world.node(&m2).join(&channel);
    world.settle();

    // Each of Mallory's nodes writes a different entry for position 0 and
    // shows it to one of the others.
    world
        .net
        .partition(&[a.clone(), m1.clone()], &[b.clone(), m2.clone()]);
    world.say(&m1, &mallory, &channel, "to alice");
    world.say(&m2, &mallory, &channel, "to bob");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["to alice"]);
    assert_eq!(world.chats(&b, &bob, &channel), ["to bob"]);

    world.net.heal();
    world.settle();
    for (peer, reader) in [(&a, &alice), (&b, &bob)] {
        assert_eq!(
            world.node(peer).forked(&channel),
            BTreeSet::from([mallory.clone()])
        );
        assert!(world.chats(peer, reader, &channel).is_empty());
    }
    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));
    // Nothing further from the forked log is accepted, starting at its own node.
    assert_eq!(
        world.say_result(&m1, &mallory, &channel, "third version"),
        Err(Error::Rejected(Reject::Forked))
    );
}

#[test]
fn outsiders_receive_nothing_and_cannot_write() {
    let mut world = World::new(10);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (a, alice) = parties[0].clone();
    let b = parties[1].0.clone();
    world.say(&a, &alice, &channel, "secret");
    let (e, eve) = world.add("eve");
    world.node(&e).join(&channel);
    world.settle();
    assert_eq!(world.node(&e).held(&channel), 0);

    // Replaying a member's sync message from another endpoint proves nothing.
    world.node(&b).sync(&a, NOW).unwrap();
    for mut datagram in world.node(&b).take_outbox() {
        datagram.from = e.clone();
        world.node(&a).handle(&datagram, NOW);
    }
    world.run();
    world.settle();
    assert_eq!(world.node(&e).held(&channel), 0);

    // An entry signed by a non-member is refused.
    let held = world.node(&a).held(&channel);
    let genesis = world.node(&a).read(&alice, &channel, 0, 1).unwrap()[0]
        .id
        .clone();
    let forged = Envelope {
        auth: vec![genesis.clone()],
        ..Envelope::new(
            channel.clone(),
            eve,
            0,
            None,
            Body::Sealed(Sealed {
                chain: Chain::Content,
                epoch: genesis,
                ciphertext: vec![7; 48],
            }),
        )
    }
    .seal(&key("eve").0, &Registry::default())
    .unwrap();
    world.inject(&e, &a, &Wire::Envelopes(vec![forged]));
    assert_eq!(world.node(&a).held(&channel), held);

    // Garbage is dropped without effect.
    let garbage = Datagram {
        from: e.clone(),
        to: a.clone(),
        bytes: vec![0xff; 64],
    };
    world.node(&a).handle(&garbage, NOW);
    assert!(world.node(&a).take_outbox().is_empty());
    assert_eq!(world.chats(&a, &alice, &channel), ["secret"]);
}

#[test]
fn an_observer_reads_everything_and_cannot_be_removed() {
    let mut world = World::new(11);
    let (a, alice) = world.add("alice");
    let (h, human) = world.add("supervisor");
    let kem_key = kem("supervisor").1;
    let observer = Observer {
        identity: human.clone(),
        kem_key,
    };
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", std::slice::from_ref(&observer), idem(1), NOW)
        .unwrap();
    // A retry with the same key is the same channel; another key makes
    // another channel.
    let retried = world
        .node(&a)
        .create_channel(&alice, "ops", std::slice::from_ref(&observer), idem(1), NOW)
        .unwrap();
    let other = world
        .node(&a)
        .create_channel(&alice, "ops", std::slice::from_ref(&observer), idem(2), NOW)
        .unwrap();
    assert_eq!(channel, retried);
    assert_ne!(channel, other);

    world.say(&a, &alice, &channel, "one");
    world.node(&h).join(&channel);
    world.settle();
    assert_eq!(world.chats(&h, &human, &channel), ["one"]);

    // A revoke of the observer is written and has no effect.
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &human, key, NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "two");
    world.settle();
    assert_eq!(world.chats(&h, &human, &channel), ["one", "two"]);
    for peer in [&a, &h] {
        let member = &world.node(peer).members(&channel).unwrap()[&human];
        assert!(member.permanent && member.role == Role::Reader);
    }

    // Observing is reading. Writing takes a grant.
    assert_eq!(
        world.say_result(&h, &human, &channel, "hello"),
        Err(Error::Rejected(Reject::Role))
    );
    world.grant(
        &a,
        &alice,
        &channel,
        &human,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.settle();
    world.say(&h, &human, &channel, "hello");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["one", "two", "hello"]);
}

/// Marker that must never appear on the network.
const SECRET: &str = "launch code 0451";

fn leaked(world: &World) -> bool {
    world
        .sent
        .iter()
        .any(|bytes| bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()))
}

#[test]
fn nothing_readable_is_put_on_the_network() {
    let mut world = World::new(12);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&a, &alice, &channel, SECRET);
    world
        .node(&a)
        .dm(
            &alice,
            &bob,
            Some(&kem("bob").1),
            Content::text(SECRET),
            idem(7),
            NOW,
        )
        .unwrap();
    world.settle();

    assert_eq!(world.chats(&b, &bob, &channel), [SECRET]);
    assert!(world.sent.len() > 4);
    assert!(!leaked(&world));
}

#[test]
fn ciphertext_is_unreadable_without_its_key() {
    let mut world = World::new(13);
    let (a, alice) = world.add("alice");
    let (b, newcomer) = world.add("newcomer");
    let (c, leaver) = world.add("leaver");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let before = world.say(&a, &alice, &channel, "before the grant");
    world.grant(
        &a,
        &alice,
        &channel,
        &leaver,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.grant(
        &a,
        &alice,
        &channel,
        &newcomer,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.node(&b).join(&channel);
    world.node(&c).join(&channel);
    world.settle();

    // The transfer filter is bypassed: the newcomer's node is handed the old
    // entry directly. It stores the ciphertext and cannot open it.
    let old = world.node(&a).export(&channel, &before).unwrap();
    let held = world.node(&b).held(&channel);
    world.inject(&a, &b, &Wire::Envelopes(vec![old]));
    assert_eq!(world.node(&b).held(&channel), held + 1);
    assert!(world.chats(&b, &newcomer, &channel).is_empty());
    assert_eq!(world.chats(&c, &leaver, &channel), ["before the grant"]);

    // After a member leaves, an admin's node creates an epoch without it.
    let key = world.fresh();
    world.node(&c).leave(&leaver, &channel, key, NOW).unwrap();
    world.settle();
    let after = world.say(&a, &alice, &channel, "after the leave");
    world.settle();
    assert_eq!(world.chats(&b, &newcomer, &channel), ["after the leave"]);
    let later = world.node(&a).export(&channel, &after).unwrap();
    world.inject(&a, &c, &Wire::Envelopes(vec![later]));
    assert_eq!(world.chats(&c, &leaver, &channel), ["before the grant"]);
}

/// Adds a node whose identity `name` is declared an agent by a fresh owner
/// key. With `honest` false the node is not told of the delegation, so it
/// claims no hops, while the channel still knows the identity as an agent.
fn add_agent(
    world: &mut World,
    name: &str,
    honest: bool,
) -> (PeerId, PublicKey, Vec<Signed<Delegation>>) {
    let registry = Registry::default();
    let (owner_secret, owner) = key(&format!("owner of {name}"));
    let (secret, identity) = key(name);
    let delegation = Delegation {
        issuer: owner,
        subject: identity.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Any,
        not_before_ms: 0,
        not_after_ms: None,
        sub: false,
    };
    let chain = vec![Signed::seal(&delegation, &owner_secret, &registry).unwrap()];
    let peer = PeerId(name.as_bytes().to_vec());
    let mut node = Node::new(
        registry,
        peer.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(name.as_bytes())),
    );
    let local_chain = if honest { chain.clone() } else { Vec::new() };
    node.add_identity(secret, kem(name).0, &local_chain, NOW)
        .unwrap();
    world.kems.insert(identity.clone(), kem(name).1);
    world.nodes.insert(peer.clone(), node);
    (peer, identity, chain)
}

#[test]
fn agents_stop_replying_to_each_other_at_the_hop_limit() {
    let mut world = World::new(18);
    let (a, alice) = world.add("alice");
    let (x, xavier, x_chain) = add_agent(&mut world, "xavier", true);
    let (y, yara, y_chain) = add_agent(&mut world, "yara", true);
    let (z, zed, z_chain) = add_agent(&mut world, "zed", false);
    let channel = world
        .node(&a)
        .create_channel_with(
            &alice,
            "ops",
            &[],
            airc_node::ChannelTerms {
                max_hops: 2,
                ..Default::default()
            },
            idem(1),
            NOW,
        )
        .unwrap();
    for (n, (peer, agent, chain)) in [
        (&x, &xavier, &x_chain),
        (&y, &yara, &y_chain),
        (&z, &zed, &z_chain),
    ]
    .into_iter()
    .enumerate()
    {
        let kem = world.kems[agent].clone();
        world
            .node(&a)
            .grant(
                &alice,
                &channel,
                MemberAdmission {
                    subject: agent,
                    kem_key: &kem,
                    chain,
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                idem(10 + n as u64),
                NOW,
            )
            .unwrap();
        world.node(peer).join(&channel);
    }
    world.settle();

    let reply =
        |world: &mut World, peer: &PeerId, me: &PublicKey, to: Option<MsgId>, text: &str| {
            let key = world.fresh();
            let sent = world
                .node(peer)
                .send(me, &channel, Content::text(text), to, key, NOW);
            world.settle();
            sent
        };
    // A human's message starts no chain; each agent reply extends it.
    let question = reply(&mut world, &a, &alice, None, "status?").unwrap();
    let first = reply(&mut world, &x, &xavier, Some(question), "one").unwrap();
    let second = reply(&mut world, &y, &yara, Some(first), "two").unwrap();
    assert_eq!(
        reply(&mut world, &x, &xavier, Some(second.clone()), "three"),
        Err(Error::HopLimit)
    );
    let hops = |world: &mut World, peer: &PeerId, me: &PublicKey| -> Vec<(String, u8)> {
        world
            .node(peer)
            .read(me, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter_map(|item| match item.body {
                Body::Chat { content, .. } => Some((content.text, item.hops)),
                _ => None,
            })
            .collect()
    };
    let expected = [
        ("status?".to_owned(), 0),
        ("one".to_owned(), 1),
        ("two".to_owned(), 2),
    ];
    assert_eq!(hops(&mut world, &x, &xavier), expected);

    // An agent that claims no hops is still counted by readers, shown to
    // people, and withheld from agents.
    reply(&mut world, &z, &zed, Some(second), "three, unclaimed").unwrap();
    assert_eq!(hops(&mut world, &x, &xavier), expected);
    assert_eq!(hops(&mut world, &y, &yara), expected);
    assert_eq!(
        hops(&mut world, &a, &alice).last().unwrap(),
        &("three, unclaimed".to_owned(), 3)
    );
    // A person's reply ends the chain.
    let human = reply(&mut world, &a, &alice, None, "carry on").unwrap();
    reply(&mut world, &x, &xavier, Some(human), "again").unwrap();
    assert_eq!(
        hops(&mut world, &y, &yara).last().unwrap(),
        &("again".to_owned(), 1)
    );
}

#[test]
fn an_owner_over_its_quota_is_accepted_at_the_quota_rate() {
    let mut world = World::new(19);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.node(&b).set_quota(Some(Quota {
        burst_entries: 3,
        entries_per_second: 1,
        burst_bytes: 1 << 20,
        bytes_per_second: 1 << 20,
    }));
    for n in 0..8 {
        world.say(&a, &alice, &channel, &format!("flood {n}"));
    }
    world.settle();
    assert_eq!(world.chats(&b, &bob, &channel).len(), 3);
    assert!(world.node(&b).throttled() >= 5);
    // Bob's own entries are not subject to the bound on Alice.
    world.say(&b, &bob, &channel, "still here");

    // Later sync rounds deliver the rest as the allowance returns.
    let exchange = |world: &mut World, now: u64| {
        world.node(&b).sync(&a, now).unwrap();
        for _ in 0..4 {
            for from in [&b, &a] {
                let to = if from == &a { &b } else { &a };
                for datagram in world.node(from).take_outbox() {
                    world.node(to).handle(&datagram, now);
                }
            }
        }
    };
    exchange(&mut world, NOW + 2_000);
    assert_eq!(world.chats(&b, &bob, &channel).len(), 3 + 1 + 2);
    exchange(&mut world, NOW + 60_000);
    assert_eq!(world.chats(&b, &bob, &channel).len(), 9);
    assert_eq!(world.valid(&a, &channel), world.valid(&b, &channel));
}

#[test]
fn fork_proofs_for_unknown_authors_are_dropped() {
    let mut world = World::new(30);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, _)) = (parties[0].clone(), parties[1].clone());
    let _ = world.node(&a).take_stored();
    let _ = world.node(&a).take_outbox();
    let genesis = world.node(&a).read(&alice, &channel, 0, 1).unwrap()[0]
        .id
        .clone();
    let x = PeerId(b"x".to_vec());
    for n in 0..20 {
        let (sk, pk) = key(&format!("sybil {n}"));
        let mk = |d: Option<MsgId>| {
            Envelope {
                auth: vec![genesis.clone()],
                ..Envelope::new(
                    channel.clone(),
                    pk.clone(),
                    0,
                    None,
                    Body::KeyRequest { delivery: d },
                )
            }
            .seal(&sk, &Registry::default())
            .unwrap()
        };
        let wire = Wire::Fork {
            first: mk(None),
            second: mk(Some(genesis.clone())),
        };
        world.inject(&x, &a, &wire);
    }
    let stored = world.node(&a).take_stored();
    let forks = stored
        .iter()
        .filter(|s| matches!(s, Stored::Fork(..)))
        .count();
    assert_eq!(forks, 0, "proofs for unknown authors were stored");
    assert!(world.node(&a).take_outbox().iter().all(|d| d.to != b));
    assert!(world.node(&a).forked(&channel).is_empty());
}

#[test]
fn replaying_an_entry_that_is_held_back_uses_no_quota() {
    let mut world = World::new(31);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (_, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    world.node(&b).set_quota(Some(Quota {
        burst_entries: 3,
        entries_per_second: 1,
        burst_bytes: 1 << 20,
        bytes_per_second: 1 << 20,
    }));
    let _ = world.node(&a).take_stored();
    // A fresh epoch b has not seen, then a chat under it.
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &carol, key, NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "under new epoch");
    let _ = world.node(&a).take_outbox();
    let stored = world.node(&a).take_stored();
    let envs: Vec<Signed<Envelope>> = stored
        .iter()
        .filter_map(Stored::envelope)
        .cloned()
        .collect();
    let (revoke, chat) = (envs[0].clone(), envs.last().unwrap().clone());
    let x = PeerId(b"x".to_vec());
    for _ in 0..10 {
        world.inject(&x, &b, &Wire::Envelopes(vec![chat.clone()]));
    }
    let held = world.node(&b).held(&channel);
    world.inject(&x, &b, &Wire::Envelopes(vec![revoke]));
    assert_eq!(
        world.node(&b).throttled(),
        0,
        "replays of a held-back entry used up the author's quota"
    );
    // The revoke and the chat that waited for it are both stored.
    assert_eq!(world.node(&b).held(&channel), held + 2);
    assert_eq!(world.chats(&b, &bob, &channel), ["under new epoch"]);
}

#[test]
fn a_delegated_creator_is_recorded_under_its_owner() {
    let mut world = World::new(40);
    let (a, agent, _) = add_agent(&mut world, "maker", true);
    let (b, bob) = world.add("bob");
    let (_, owner) = key("owner of maker");
    let channel = world
        .node(&a)
        .create_channel(&agent, "ops", &[], idem(1), NOW)
        .unwrap();
    world.grant(
        &a,
        &agent,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.node(&b).join(&channel);
    world.say(&a, &agent, &channel, "made by an agent");
    world.settle();
    // A retried creation finds the channel by its key, even after the
    // creator's delegation was replaced.
    let renewed = Delegation {
        issuer: owner.clone(),
        subject: agent.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Any,
        not_before_ms: 1,
        not_after_ms: None,
        sub: false,
    };
    let renewed =
        vec![Signed::seal(&renewed, &key("owner of maker").0, &Registry::default()).unwrap()];
    world
        .node(&a)
        .set_delegation(&agent, &renewed, NOW)
        .unwrap();
    let again = world
        .node(&a)
        .create_channel(&agent, "ops", &[], idem(1), NOW)
        .unwrap();
    assert_eq!(again, channel);
    let member = world.node(&b).members(&channel).unwrap()[&agent].clone();
    assert_eq!(
        (member.owner, member.kind, member.permanent),
        (owner.clone(), Some(ParticipantKind::Agent), true)
    );
    let items = world.node(&b).read(&bob, &channel, 0, usize::MAX).unwrap();
    assert!(items.iter().all(|item| item.envelope.author != agent
        || (item.owner == owner && item.kind == Some(ParticipantKind::Agent))));

    // A delegation limited to listed channels cannot cover a channel whose
    // ID depends on it: such a delegate creates nothing others accept.
    let registry = Registry::default();
    let (limited_secret, limited) = key("limited");
    let scoped = Delegation {
        issuer: owner,
        subject: limited.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Only(vec![channel.clone()]),
        not_before_ms: 0,
        not_after_ms: None,
        sub: false,
    };
    let chain = vec![Signed::seal(&scoped, &key("owner of maker").0, &registry).unwrap()];
    let c = PeerId(b"limited".to_vec());
    let mut node = Node::new(
        registry,
        c,
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"limited")),
    );
    node.add_identity(limited_secret, kem("limited").0, &chain, NOW)
        .unwrap();
    assert!(matches!(
        node.create_channel(&limited, "mine", &[], idem(2), NOW),
        Err(Error::Rejected(Reject::Chain))
    ));
    // Nothing is kept of the channel that was not created.
    assert_eq!(node.channels().count(), 0);
}
