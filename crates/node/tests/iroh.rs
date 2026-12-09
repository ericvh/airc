//! Nodes on iroh endpoints, with all traffic through a relay.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_crypto::suites::Classic;
use airc_crypto::{Digest, KemPublicKey, OsEntropy, PublicKey, Registry, SeededEntropy};
use airc_net::PeerId;
use airc_net::iroh::Transport;
use airc_net::iroh::testing::Relay;
use airc_net::{Config, PeerAddr, Relays};
use airc_node::{Node, OwnerResolution};
use airc_proto::owner::{OwnerId, OwnerRecord, OwnerRecordId};
use airc_proto::{Body, ChannelId, Content, HistoryAccess, IdemKey, Observer, Role, TransportKind};

const WAIT: Duration = Duration::from_secs(30);

#[allow(
    clippy::disallowed_methods,
    reason = "node tests pass time to the node; airc-node links no crate with a clock"
)]
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn idem(n: u8) -> IdemKey {
    IdemKey([n; 16])
}

/// A node, its endpoint, and the task that moves datagrams between them.
struct Peer {
    node: Arc<Mutex<Node>>,
    transport: Arc<Transport>,
    identity: PublicKey,
    kem: KemPublicKey,
    peers: Arc<Mutex<Vec<PeerId>>>,
}

impl Peer {
    async fn start(name: &str, relay: &Relay) -> Self {
        let transport = Arc::new(
            Transport::bind(Config {
                relays: Relays::Custom(vec![relay.url.clone()]),
                direct: false,
                insecure_relay_certificates: true,
                loopback: true,
                ..Config::default()
            })
            .await
            .unwrap(),
        );
        tokio::time::timeout(WAIT, transport.online())
            .await
            .expect("endpoint reaches the relay");

        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let mut seed = SeededEntropy::new(name.as_bytes());
        let (secret, _) = suite.sig_keygen(&mut seed).unwrap();
        let (kem_secret, kem) = suite.kem_keygen(&mut seed).unwrap();
        let mut node = Node::new(
            registry,
            transport.peer_id(),
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        let identity = node.add_identity(secret, kem_secret, &[], now()).unwrap();
        let node = Arc::new(Mutex::new(node));
        let peers = Arc::new(Mutex::new(Vec::new()));

        tokio::spawn({
            let (node, transport, peers) = (node.clone(), transport.clone(), peers.clone());
            async move {
                let mut timer = tokio::time::interval(Duration::from_millis(100));
                loop {
                    tokio::select! {
                        datagram = transport.recv() => match datagram {
                            Some(datagram) => node.lock().unwrap().handle(&datagram, now()),
                            None => break,
                        },
                        _ = timer.tick() => {
                            let mut node = node.lock().unwrap();
                            node.tick(now());
                            for peer in peers.lock().unwrap().iter() {
                                node.sync(peer, now()).unwrap();
                            }
                        }
                    }
                    let outbox = node.lock().unwrap().take_outbox();
                    for datagram in outbox {
                        let _ = transport.send(&datagram.to, &datagram.bytes).await;
                    }
                }
            }
        });
        Self {
            node,
            transport,
            identity,
            kem,
            peers,
        }
    }

    /// Records where `other` is and syncs with it from now on.
    fn knows(&self, addr: &PeerAddr) {
        self.transport.add_peer(addr).unwrap();
        self.peers.lock().unwrap().push(addr.peer.clone());
    }

    fn chats(&self, channel: &ChannelId) -> Vec<String> {
        let mut node = self.node.lock().unwrap();
        node.read(&self.identity, channel, 0, usize::MAX)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| match item.body {
                Body::Chat { content, .. } => Some(content.text),
                _ => None,
            })
            .collect()
    }

    async fn sees(&self, channel: &ChannelId, expected: &[&str]) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let mut got = self.chats(channel);
            got.sort();
            let mut want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            want.sort();
            if got == want {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "expected {want:?}, read {got:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pinned_contact_learns_recovery_through_a_relay_without_a_channel() {
    let relay = Relay::spawn().await;
    let provider = Peer::start("owner history provider", &relay).await;
    let contact = Peer::start("owner history contact", &relay).await;
    let owner = OwnerId(OwnerRecordId(Digest::new(
        Classic::ID,
        include_bytes!("fixtures/owner-v1/enrollment.digest").to_vec(),
    )));
    let enrollment =
        OwnerRecord::from_bytes(include_bytes!("fixtures/owner-v1/enrollment.postcard")).unwrap();
    let recovery =
        OwnerRecord::from_bytes(include_bytes!("fixtures/owner-v1/recovery.postcard")).unwrap();

    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let mut seed = SeededEntropy::new(&[4; 32]);
    let (secret, replacement) = suite.sig_keygen(&mut seed).unwrap();
    let (kem, _) = suite.kem_keygen(&mut seed).unwrap();
    {
        let mut node = provider.node.lock().unwrap();
        node.add_identity(secret, kem, &[], now()).unwrap();
        node.pin_owner(owner.clone(), &[enrollment.clone(), recovery])
            .unwrap();
        node.share_owner_with(contact.transport.peer_id(), owner.clone())
            .unwrap();
    }
    {
        let mut node = contact.node.lock().unwrap();
        node.pin_owner(owner.clone(), &[enrollment]).unwrap();
        node.watch_owner_at(provider.transport.peer_id(), owner.clone())
            .unwrap();
    }
    assert!(provider.transport.addr().direct.is_empty());
    contact.knows(&provider.transport.addr());
    tokio::time::timeout(WAIT, async {
        loop {
            if matches!(contact.node.lock().unwrap().owner_contact(&owner), OwnerResolution::Active(history) if history.keys().signing == replacement) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await.expect("contact learns the recovered key across the relay");
    for peer in [&contact, &provider] {
        assert!(
            peer.node
                .lock()
                .unwrap()
                .checkpoint()
                .unwrap()
                .rows
                .is_empty()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_and_a_direct_message_work_through_a_relay() {
    let relay = Relay::spawn().await;
    let alice = Peer::start("alice", &relay).await;
    let bob = Peer::start("bob", &relay).await;
    let human = Peer::start("human", &relay).await;
    assert!(alice.transport.addr().direct.is_empty());

    // Bob and the observer are told where Alice is. Alice learns of them
    // from the connections they open.
    bob.knows(&alice.transport.addr());
    human.knows(&alice.transport.addr());

    let observer = Observer {
        identity: human.identity.clone(),
        kem_key: human.kem.clone(),
    };
    let channel = {
        let mut node = alice.node.lock().unwrap();
        let channel = node
            .create_channel(&alice.identity, "ops", &[observer], idem(1), now())
            .unwrap();
        node.send(
            &alice.identity,
            &channel,
            Content::text("before bob"),
            None,
            idem(2),
            now(),
        )
        .unwrap();
        node.grant(
            &alice.identity,
            &channel,
            airc_node::MemberAdmission {
                subject: &bob.identity,
                kem_key: &bob.kem,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::FromGrant,
            },
            idem(3),
            now(),
        )
        .unwrap();
        node.send(
            &alice.identity,
            &channel,
            Content::text("welcome"),
            None,
            idem(4),
            now(),
        )
        .unwrap();
        channel
    };
    bob.node.lock().unwrap().join(&channel);
    human.node.lock().unwrap().join(&channel);

    bob.sees(&channel, &["welcome"]).await;
    human.sees(&channel, &["before bob", "welcome"]).await;

    bob.node
        .lock()
        .unwrap()
        .send(
            &bob.identity,
            &channel,
            Content::text("hello"),
            None,
            idem(5),
            now(),
        )
        .unwrap();
    alice
        .sees(&channel, &["before bob", "welcome", "hello"])
        .await;
    human
        .sees(&channel, &["before bob", "welcome", "hello"])
        .await;

    bob.node
        .lock()
        .unwrap()
        .dm(
            &bob.identity,
            &alice.identity,
            Some(&alice.kem),
            Content::text("psst"),
            idem(6),
            now(),
        )
        .unwrap();
    let direct = ChannelId::direct(&bob.identity, &alice.identity, &Registry::default()).unwrap();
    alice.sees(&direct, &["psst"]).await;
    assert!(human.chats(&direct).is_empty());

    for peer in [&alice, &bob, &human] {
        peer.transport.close().await;
    }
}
