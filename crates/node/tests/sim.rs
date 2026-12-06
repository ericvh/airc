//! Nodes on the simulated network.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::suites::Classic;
use airc_crypto::{KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey, SeededEntropy};
use airc_net::sim::SimNet;
use airc_net::{Datagram, PeerId};
use airc_node::{Error, Node, Quota, Reject, Stored};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, ChannelScope, Content, ContractOp, Declaration, Delegation,
    Envelope, EpochKeys, Grant, HistoryAccess, IdemKey, KeyBundle, KeyUpdate, Mention,
    MentionTarget, MsgId, Observer, ParticipantKind, Role, Sealed, Signed, Slot, TransportKind,
    Wire, Wrap,
};

const NOW: u64 = 1_000_000;

fn key(seed: &str) -> (SecretKey, PublicKey) {
    Registry::default()
        .get(Classic::ID)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
        .unwrap()
}

fn kem(seed: &str) -> (KemSecretKey, KemPublicKey) {
    Registry::default()
        .get(Classic::ID)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(format!("kem {seed}").as_bytes()))
        .unwrap()
}

/// Distinct retry key per call site.
fn idem(n: u64) -> IdemKey {
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&n.to_le_bytes());
    IdemKey(key)
}

struct World {
    net: SimNet,
    nodes: BTreeMap<PeerId, Node>,
    /// KEM key of every identity, as an inviter would have been given it.
    kems: BTreeMap<PublicKey, KemPublicKey>,
    /// Every datagram put on the network.
    sent: Vec<Vec<u8>>,
    next_idem: u64,
}

impl World {
    fn new(seed: u64) -> Self {
        Self {
            net: SimNet::new(seed),
            nodes: BTreeMap::new(),
            kems: BTreeMap::new(),
            sent: Vec::new(),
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
        let mut node = Node::new(
            Registry::default(),
            peer.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(device.as_bytes())),
        );
        let (kem_secret, kem_public) = kem(name);
        let identity = node
            .add_identity(key(name).0, kem_secret, &[], NOW)
            .unwrap();
        self.kems.insert(identity.clone(), kem_public);
        self.nodes.insert(peer.clone(), node);
        (peer, identity)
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
            for datagram in node.take_outbox() {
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

    /// Every node starts a round with every other node.
    fn round(&mut self) {
        let peers: Vec<PeerId> = self.nodes.keys().cloned().collect();
        for a in &peers {
            for b in &peers {
                if a != b {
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
            .grant(me, channel, subject, &kem, &[], role, history, key, NOW)
            .unwrap()
    }

    /// Chat texts `me` can read on `peer`, in read order.
    fn chats(&mut self, peer: &PeerId, me: &PublicKey, channel: &ChannelId) -> Vec<String> {
        self.node(peer)
            .read(me, channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter_map(|item| match item.body {
                Body::Chat { content, .. } => Some(content.text),
                _ => None,
            })
            .collect()
    }

    fn valid(&mut self, peer: &PeerId, channel: &ChannelId) -> BTreeSet<MsgId> {
        self.node(peer).valid_ids(channel).unwrap()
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
fn subchannel_patterns_notify_unsubscribed_readers_and_allow_late_catch_up() {
    let mut world = World::new(221);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol", "dan"]);
    let [(a, alice), (b, bob), (c, carol), (d, dan)] = parties.as_slice() else {
        unreachable!();
    };
    world
        .node(b)
        .set_subscriptions(bob, &channel, ["project.*".to_owned()].into())
        .unwrap();
    let parent = world
        .node(a)
        .create_subchannel(
            alice,
            &channel,
            None,
            "project".into(),
            String::new(),
            idem(30),
            NOW,
        )
        .unwrap();
    world.settle();
    assert!(
        world
            .node(b)
            .subchannels(bob, &channel)
            .unwrap()
            .iter()
            .any(|s| s.id == parent)
    );
    let sub = world
        .node(a)
        .create_subchannel(
            alice,
            &channel,
            Some(parent.clone()),
            "build".into(),
            "Build logs".into(),
            idem(31),
            NOW,
        )
        .unwrap();
    world.settle();

    let message = Body::Chat {
        content: Content {
            text: "Build complete".into(),
            mentions: vec![Mention {
                target: MentionTarget::Identity(carol.clone()),
                span: None,
            }],
            attachments: Vec::new(),
        },
        reply_to: None,
    };
    let first = world
        .node(a)
        .author_in(
            alice,
            &channel,
            Some(&sub),
            message.clone(),
            Some(idem(32)),
            NOW,
        )
        .unwrap();
    assert_eq!(
        world
            .node(a)
            .author_in(alice, &channel, Some(&sub), message, Some(idem(32)), NOW,)
            .unwrap(),
        first
    );
    world.settle();
    assert_eq!(
        world
            .node(b)
            .read_in(bob, &channel, Some(&sub), 0, 10)
            .unwrap()[0]
            .id,
        first
    );
    assert!(world.node(c).export(&channel, &first).is_none());
    assert!(world.node(d).export(&channel, &first).is_none());
    let notices: Vec<_> = world
        .node(c)
        .read(carol, &channel, 0, 20)
        .unwrap()
        .into_iter()
        .filter(|item| matches!(item.body, Body::SubMention { .. }))
        .collect();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].addressed);
    assert_eq!(notices[0].body.refers_to(), Some(&first));
    assert_eq!(world.node(c).subchannels(carol, &channel).unwrap().len(), 2);
    assert!(
        world
            .node(d)
            .read(dan, &channel, 0, 20)
            .unwrap()
            .into_iter()
            .all(|item| !matches!(item.body, Body::SubMention { .. }))
    );

    world
        .node(d)
        .set_subscriptions(dan, &channel, ["project.build".to_owned()].into())
        .unwrap();
    world.settle();
    let items = world
        .node(d)
        .read_in(dan, &channel, Some(&sub), 0, 10)
        .unwrap();
    assert_eq!(items[0].id, first);
    world
        .node(d)
        .ack_in(dan, &channel, Some(&sub), items[0].position);
    assert_eq!(world.node(d).cursor(dan, &channel), 0);
    assert_eq!(world.node(d).cursor_in(dan, &channel, Some(&sub)), 1);

    world
        .node(a)
        .edit_subchannel(
            alice,
            &channel,
            &parent,
            airc_proto::SubChange::Archive(true),
            idem(33),
            NOW,
        )
        .unwrap();
    assert_eq!(
        world.node(a).author_in(
            alice,
            &channel,
            Some(&sub),
            Body::Chat {
                content: Content::text("no"),
                reply_to: None
            },
            Some(idem(34)),
            NOW,
        ),
        Err(Error::ArchivedSubchannel)
    );
    world.settle();
    let state = world.node(a).subchannels(alice, &channel).unwrap();
    assert_eq!(world.node(d).subchannels(dan, &channel).unwrap(), state);
    assert!(state.iter().all(|s| s.archived));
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
fn direct_messages_reach_only_the_two_members() {
    let mut world = World::new(2);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, _carol) = world.add("carol");
    world.settle();

    let (channel, first) = world
        .node(&a)
        .dm(
            &alice,
            &bob,
            Some(&kem("bob").1),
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
    assert_eq!(channel, same);
    assert_eq!(world.chats(&a, &alice, &channel), ["psst", "yes?"]);
    assert_eq!(world.chats(&b, &bob, &channel), ["psst", "yes?"]);
    let received = world.node(&b).read(&bob, &channel, 0, 2).unwrap();
    assert!(matches!(received[0].body, Body::Acl(AclOp::Rekey(_))) && !received[0].addressed);
    assert_eq!(
        (received[1].id.clone(), received[1].addressed),
        (first, true)
    );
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
            &agent,
            &kem("agent").1,
            &chain,
            Role::Writer,
            HistoryAccess::FromGrant,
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
        ..delegation
    };
    let expired = vec![Signed::seal(&expired, &key("alice").0, &Registry::default()).unwrap()];
    let refused = world.node(&a).grant(
        &alice,
        &channel,
        &late,
        &kem("late").1,
        &expired,
        Role::Reader,
        HistoryAccess::Full,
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
                &bob,
                &kem("bob").1,
                &[],
                Role::Writer,
                HistoryAccess::Full,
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
            eve.clone(),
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
            &contract,
            "worker",
            false,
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
        .lease_request(&holder, &channel, &contract, "worker", false, idem(4), NOW)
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
            &contract,
            "worker",
            false,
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
        .lease_request(holder, &channel, &contract, "worker", false, idem(2), NOW)
        .unwrap();
    world.settle();
    world.node(a).tick(NOW);
    let second = world
        .node(c)
        .lease_request(next, &channel, &contract, "worker", false, idem(3), NOW)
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
        .lease_request(holder, &channel, &contract, "worker", true, idem(3), NOW)
        .unwrap();
    world.settle();
    world.node(a).tick(NOW);
    world.settle();
    let journal = world.node(b).take_stored();
    let (peer, identity) = world.add("holder");
    assert_eq!((&peer, &identity), (b, holder));
    for record in journal {
        world.node(b).restore(record);
    }
    world.node(b).restored();
    assert_eq!(world.node(b).renewing().count(), 1);
    assert!(world.node(b).take_stored().is_empty());
    world.node(b).tick(NOW + 500);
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
                &contract,
                "worker",
                true,
                idem(3),
                NOW + 700
            )
            .unwrap(),
        request
    );
    assert_eq!(world.node(b).renewing().count(), 0);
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

#[test]
fn concurrent_membership_changes_end_in_an_epoch_for_the_merged_membership() {
    let mut world = World::new(14);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let ((a, alice), (b, bob), (c, carol)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let (d, dave) = world.add("dave");
    world.node(&d).join(&channel);
    world.grant(&a, &alice, &channel, &bob, Role::Admin, HistoryAccess::Full);
    world.settle();

    // Alice removes Carol while Bob admits Dave. Neither epoch fits the
    // merged membership: one lacks Dave, the other includes Carol.
    world
        .net
        .partition(&[a.clone(), c.clone()], &[b.clone(), d.clone()]);
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &carol, key, NOW)
        .unwrap();
    world.grant(
        &b,
        &bob,
        &channel,
        &dave,
        Role::Writer,
        HistoryAccess::FromGrant,
    );
    world.settle();
    world.net.heal();
    world.settle();

    world.say(&b, &bob, &channel, "merged");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["merged"]);
    assert_eq!(world.chats(&d, &dave, &channel), ["merged"]);
    assert!(world.chats(&c, &carol, &channel).is_empty());
    let members = world.node(&a).members(&channel).unwrap();
    assert_eq!(
        members.keys().collect::<BTreeSet<_>>(),
        BTreeSet::from([&alice, &bob, &dave])
    );
}

#[test]
fn a_key_update_that_omits_a_member_is_refused() {
    let mut world = World::new(15);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    let items = world.node(&b).read(&bob, &channel, 0, usize::MAX).unwrap();
    let head = items.last().unwrap();
    assert!(matches!(head.body, Body::Acl(AclOp::Grant(_))));

    // Alice signs an epoch wrapped to herself only.
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"forged epoch");
    let rekey = |recipients: &[(&PublicKey, KemPublicKey)], entropy: &mut SeededEntropy| {
        let slot = Slot {
            channel: &channel,
            author: &alice,
            seq: head.envelope.seq + 1,
        };
        let bundle = KeyBundle {
            fresh: Some(EpochKeys::generate(Classic::ID, &registry, entropy).unwrap()),
            earlier: Vec::new(),
        };
        let mut wraps: Vec<Wrap> = recipients
            .iter()
            .map(|(who, kem)| Wrap::seal(slot, who, kem, &bundle, &registry, entropy).unwrap())
            .collect();
        wraps.sort_by(|x, y| x.recipient.cmp(&y.recipient));
        Envelope {
            auth: vec![head.id.clone()],
            ..Envelope::new(
                channel.clone(),
                alice.clone(),
                slot.seq,
                Some(head.id.clone()),
                Body::Acl(AclOp::Rekey(KeyUpdate { fresh: true, wraps })),
            )
        }
        .seal(&key("alice").0, &registry)
        .unwrap()
    };
    let held = world.node(&b).held(&channel);
    let partial = rekey(&[(&alice, kem("alice").1)], &mut entropy);
    world.inject(&a, &b, &Wire::Envelopes(vec![partial]));
    assert_eq!(world.node(&b).held(&channel), held);

    // The same operation wrapped to both members is accepted.
    let complete = rekey(
        &[(&alice, kem("alice").1), (&bob, kem("bob").1)],
        &mut entropy,
    );
    world.inject(&a, &b, &Wire::Envelopes(vec![complete]));
    assert_eq!(world.node(&b).held(&channel), held + 1);
}

#[test]
fn an_old_epoch_is_not_reused_when_membership_returns_to_its_recipients() {
    let mut world = World::new(16);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    // Carol joins with full history, which hands her the key of the epoch
    // that was wrapped to Alice and Bob only. Then she is removed.
    let (c, carol) = world.add("carol");
    world.node(&c).join(&channel);
    world.grant(
        &a,
        &alice,
        &channel,
        &carol,
        Role::Writer,
        HistoryAccess::Full,
    );
    world.settle();
    let key = world.fresh();
    let revoke = world
        .node(&a)
        .revoke(&alice, &channel, &carol, key, NOW)
        .unwrap();
    world.settle();

    // The members are Alice and Bob again. A message now must not be sealed
    // under the old epoch with the same recipients.
    let after = world.say(&b, &bob, &channel, "carol is gone");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["carol is gone"]);
    let sealed = world.node(&b).export(&channel, &after).unwrap();
    let opened = Envelope::open(&sealed, &Registry::default()).unwrap();
    assert!(matches!(opened.envelope.body, Body::Sealed(s) if s.epoch == revoke));
    world.inject(&b, &c, &Wire::Envelopes(vec![sealed]));
    assert!(world.chats(&c, &carol, &channel).is_empty());
}

#[test]
fn a_node_restored_from_its_stored_envelopes_reads_the_same() {
    let mut world = World::new(17);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let ((a, alice), (b, bob)) = (parties[0].clone(), parties[1].clone());
    world.say(&a, &alice, &channel, "one");
    world
        .node(&b)
        .dm(
            &bob,
            &alice,
            Some(&kem("alice").1),
            Content::text("psst"),
            idem(9),
            NOW,
        )
        .unwrap();
    world.settle();
    world.say(&b, &bob, &channel, "two");
    world.settle();
    let direct = ChannelId::direct(&alice, &bob, &Registry::default()).unwrap();

    let journal = world.node(&b).take_stored();
    assert!(world.node(&b).take_stored().is_empty());
    let mut restored = Node::new(
        Registry::default(),
        b.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored")),
    );
    restored
        .add_identity(key("bob").0, kem("bob").0, &[], NOW)
        .unwrap();
    for signed in journal {
        restored.restore(signed);
    }
    assert!(restored.take_outbox().is_empty() && restored.take_stored().is_empty());
    for id in [&channel, &direct] {
        assert_eq!(
            restored.read(&bob, id, 0, usize::MAX).unwrap(),
            world.node(&b).read(&bob, id, 0, usize::MAX).unwrap()
        );
    }
    // The restored node continues its own log where it stopped.
    let next = restored
        .send(&bob, &channel, Content::text("three"), None, idem(10), NOW)
        .unwrap();
    assert_eq!(restored.take_stored().len(), 1);
    world.nodes.insert(b.clone(), restored);
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["one", "two", "three"]);
    assert!(world.valid(&a, &channel).contains(&next));
}

#[test]
fn a_restored_node_still_knows_a_fork() {
    let mut world = World::new(20);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "mallory"]);
    let ((a, alice), (b, _), (m1, mallory)) =
        (parties[0].clone(), parties[1].clone(), parties[2].clone());
    let (m2, _) = world.add_device("mallory-2", "mallory");
    world.node(&m2).join(&channel);
    world.settle();
    let journal_before = world.node(&a).take_stored();
    world
        .net
        .partition(&[a.clone(), m1.clone()], &[b.clone(), m2.clone()]);
    world.say(&m1, &mallory, &channel, "to alice");
    world.say(&m2, &mallory, &channel, "to bob");
    world.settle();
    world.net.heal();
    world.settle();
    assert_eq!(
        world.node(&a).forked(&channel),
        BTreeSet::from([mallory.clone()])
    );

    let mut journal = journal_before;
    journal.extend(world.node(&a).take_stored());
    assert!(journal.iter().any(|s| matches!(s, Stored::Fork(..))));
    let mut restored = Node::new(
        Registry::default(),
        a.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored")),
    );
    restored
        .add_identity(key("alice").0, kem("alice").0, &[], NOW)
        .unwrap();
    for stored in journal {
        restored.restore(stored);
    }
    // Without contact with any peer.
    assert_eq!(restored.forked(&channel), BTreeSet::from([mallory]));
    assert_eq!(
        restored.valid_ids(&channel).unwrap(),
        world.node(&a).valid_ids(&channel).unwrap()
    );
    assert!(restored.take_stored().is_empty() && restored.take_outbox().is_empty());
    let chats: Vec<Body> = restored
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .map(|item| item.body)
        .filter(|body| matches!(body, Body::Chat { .. }))
        .collect();
    assert!(chats.is_empty());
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
        .create_channel_with(&alice, "ops", &[], 2, idem(1), NOW)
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
                agent,
                &kem,
                chain,
                Role::Writer,
                HistoryAccess::Full,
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
fn full_history_is_delivered_however_many_epochs_there_were() {
    let mut world = World::new(21);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (_, carol) = world.add("carol");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "first epoch");
    // Each admission and each removal creates an epoch.
    for _ in 0..70 {
        world.grant(
            &a,
            &alice,
            &channel,
            &carol,
            Role::Writer,
            HistoryAccess::FromGrant,
        );
        let key = world.fresh();
        world
            .node(&a)
            .revoke(&alice, &channel, &carol, key, NOW)
            .unwrap();
    }
    world.say(&a, &alice, &channel, "last epoch");

    // 141 epochs do not fit one entry: the grant is followed by a delivery.
    let held = world.node(&a).held(&channel);
    world.grant(
        &a,
        &alice,
        &channel,
        &bob,
        Role::Writer,
        HistoryAccess::Full,
    );
    assert_eq!(world.node(&a).held(&channel), held + 2);
    world.node(&b).join(&channel);
    for _ in 0..40 {
        world.round();
    }
    assert_eq!(
        world.chats(&b, &bob, &channel),
        ["first epoch", "last epoch"]
    );
    assert_eq!(world.node(&b).held(&channel), world.node(&a).held(&channel));
}

#[test]
fn a_member_whose_wrap_does_not_open_is_given_its_keys_again() {
    let mut world = World::new(22);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "one");
    let items = world
        .node(&a)
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap();
    let (genesis, head) = (items.first().unwrap(), items.last().unwrap());

    // Alice signs a grant whose wrap for Bob is made for another key.
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"bad wrap");
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: head.envelope.seq + 1,
    };
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let mut wraps = vec![
        Wrap::seal(
            slot,
            &alice,
            &kem("alice").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
        Wrap::seal(
            slot,
            &bob,
            &kem("someone else").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
    ];
    wraps.sort_by(|x, y| x.recipient.cmp(&y.recipient));
    let grant = Envelope {
        auth: vec![genesis.id.clone()],
        ..Envelope::new(
            channel.clone(),
            alice.clone(),
            slot.seq,
            Some(head.id.clone()),
            Body::Acl(AclOp::Grant(Grant {
                subject: bob.clone(),
                chain: Vec::new(),
                role: Role::Writer,
                history: HistoryAccess::Full,
                kem_key: kem("bob").1,
                keys: KeyUpdate { fresh: true, wraps },
            })),
        )
    }
    .seal(&key("alice").0, &registry)
    .unwrap();
    world.inject(&b, &a, &Wire::Envelopes(vec![grant]));
    world.node(&b).join(&channel);
    world.settle();
    assert!(world.node(&b).members(&channel).unwrap().contains_key(&bob));

    // Bob's node says so; Alice's node answers with the keys Bob may hold.
    let requests = |world: &mut World| {
        world
            .node(&a)
            .read(&alice, &channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter(|item| matches!(item.body, Body::KeyRequest { .. }))
            .map(|item| item.envelope.author.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(requests(&mut world), std::slice::from_ref(&bob));
    assert_eq!(world.chats(&b, &bob, &channel), ["one"]);
    world.say(&b, &bob, &channel, "two");
    world.settle();
    assert_eq!(world.chats(&a, &alice, &channel), ["one", "two"]);

    // Nothing more is asked or answered: the request, one delivery, "two".
    let held = world.node(&a).held(&channel);
    assert_eq!(held, 6);
    for peer in [&a, &b] {
        world.node(peer).tick(NOW);
    }
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held);

    // A member that keeps asking is answered once per interval.
    world
        .node(&b)
        .request_keys(&bob, &channel, None, NOW)
        .unwrap();
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held + 1);
    world
        .node(&b)
        .request_keys(&bob, &channel, None, NOW)
        .unwrap();
    world.run();
    world.node(&a).tick(NOW + 120_000);
    world.settle();
    assert_eq!(world.node(&a).held(&channel), held + 2);

    // An outsider cannot ask.
    let (c, carol) = world.add("carol");
    world.node(&c).join(&channel);
    world.settle();
    assert!(
        world
            .node(&c)
            .request_keys(&carol, &channel, None, NOW)
            .is_err()
    );
}

#[test]
fn a_restart_writes_no_new_key_requests() {
    let mut world = World::new(22);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &alice, &channel, "one");
    let items = world
        .node(&a)
        .read(&alice, &channel, 0, usize::MAX)
        .unwrap();
    let (genesis, head) = (items.first().unwrap(), items.last().unwrap());
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"bad wrap");
    let slot = Slot {
        channel: &channel,
        author: &alice,
        seq: head.envelope.seq + 1,
    };
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let mut wraps = vec![
        Wrap::seal(
            slot,
            &alice,
            &kem("alice").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
        Wrap::seal(
            slot,
            &bob,
            &kem("someone else").1,
            &bundle,
            &registry,
            &mut entropy,
        )
        .unwrap(),
    ];
    wraps.sort_by(|x, y| x.recipient.cmp(&y.recipient));
    let grant = Envelope {
        auth: vec![genesis.id.clone()],
        ..Envelope::new(
            channel.clone(),
            alice.clone(),
            slot.seq,
            Some(head.id.clone()),
            Body::Acl(AclOp::Grant(Grant {
                subject: bob.clone(),
                chain: Vec::new(),
                role: Role::Writer,
                history: HistoryAccess::Full,
                kem_key: kem("bob").1,
                keys: KeyUpdate { fresh: true, wraps },
            })),
        )
    }
    .seal(&key("alice").0, &registry)
    .unwrap();
    world.inject(&b, &a, &Wire::Envelopes(vec![grant]));
    world.node(&b).join(&channel);
    world.settle();
    let mut journal = world.node(&b).take_stored();
    let count = |j: &[Stored]| {
        j.iter().filter(|s| matches!(s, Stored::Envelope(e) if Envelope::open(e, &Registry::default()).map(|v| matches!(v.envelope.body, Body::KeyRequest{..})).unwrap_or(false))).count()
    };
    let before = count(&journal);
    for restart in 0..3 {
        let mut restored = Node::new(
            Registry::default(),
            b.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(format!("r{restart}").as_bytes())),
        );
        restored
            .add_identity(key("bob").0, kem("bob").0, &[], NOW)
            .unwrap();
        for s in journal.clone() {
            restored.restore(s);
        }
        restored.restored();
        restored.tick(NOW + 1000 * (restart + 1));
        journal.extend(restored.take_stored());
    }
    assert_eq!(count(&journal), before, "restart wrote new key requests");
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
        .into_iter()
        .filter_map(|s| match s {
            Stored::Envelope(e) => Some(e),
            _ => None,
        })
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
        issuer: owner.clone(),
        subject: limited.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Only(vec![channel.clone()]),
        not_before_ms: 0,
        not_after_ms: None,
    };
    let chain = vec![Signed::seal(&scoped, &key("owner of maker").0, &registry).unwrap()];
    let c = PeerId(b"limited".to_vec());
    let mut node = Node::new(
        registry,
        c.clone(),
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
