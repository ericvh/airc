//! Nodes on iroh endpoints, with all traffic through a relay.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_crypto::suites::Classic;
use airc_crypto::{Digest, KemPublicKey, OsEntropy, PublicKey, Registry, SeededEntropy};
use airc_net::PeerId;
use airc_net::iroh::Transport;
use airc_net::iroh::testing::Relay;
use airc_net::{Config, PeerAddr, Relays};
use airc_node::{MemberAdmission, Node, OwnerResolution};
use airc_proto::owner::{OwnerChange, OwnerId, OwnerRecord, OwnerRecordId};
use airc_proto::{
    Body, ChannelId, Content, HistoryAccess, IdemKey, MsgId, Observer, Role, TransportKind,
};
use cucumber::{StatsWriter as _, World as _, given, then, when};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

const WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(50);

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

/// A node, its endpoint, and the task that moves datagrams between them.
struct Peer {
    node: Arc<Mutex<Node>>,
    transport: Arc<Transport>,
    identity: PublicKey,
    kem: KemPublicKey,
    peers: Arc<Mutex<Vec<PeerId>>>,
    driver: JoinHandle<()>,
}

impl Peer {
    async fn start(name: &str, relay: &Relay) -> Self {
        let transport = Arc::new(
            timeout(
                WAIT,
                Transport::bind(Config {
                    relays: Relays::Custom(vec![relay.url.clone()]),
                    direct: false,
                    insecure_relay_certificates: true,
                    loopback: true,
                    ..Config::default()
                }),
            )
            .await
            .expect("bind the loopback endpoint")
            .unwrap(),
        );
        timeout(WAIT, transport.online())
            .await
            .expect("endpoint reaches the relay");
        assert!(
            transport.addr().direct.is_empty(),
            "{name} has a direct address"
        );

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

        let driver = tokio::spawn({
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
                            let time = now();
                            let mut node = node.lock().unwrap();
                            node.tick(time);
                            for peer in peers.lock().unwrap().iter() {
                                node.sync(peer, time).unwrap();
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
            driver,
        }
    }

    fn node(&self) -> MutexGuard<'_, Node> {
        self.node.lock().unwrap()
    }

    /// Records where `other` is and syncs with it from now on.
    fn knows(&self, addr: &PeerAddr) {
        self.transport.add_peer(addr).unwrap();
        self.peers.lock().unwrap().push(addr.peer.clone());
    }

    fn chats(&self, channel: &ChannelId) -> airc_node::Result<Vec<(MsgId, String)>> {
        let entries = self.node().read(&self.identity, channel, 0, usize::MAX)?;
        let mut chats: Vec<_> = entries
            .into_iter()
            .filter_map(|item| match item.body {
                Body::Chat { content, .. } => Some((item.id, content.text)),
                _ => None,
            })
            .collect();
        chats.sort_unstable();
        Ok(chats)
    }

    async fn sees(&self, channel: &ChannelId, mut expected: Vec<(MsgId, String)>) {
        expected.sort_unstable();
        let deadline = Instant::now() + WAIT;
        loop {
            let actual = self.chats(channel);
            if actual.as_ref().is_ok_and(|chats| chats == &expected) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected:?} in {channel:?}, read {actual:?}"
            );
            sleep(POLL).await;
        }
    }

    async fn close(&mut self) {
        timeout(WAIT, async {
            self.transport.close().await;
            (&mut self.driver).await.expect("relay peer driver exits");
        })
        .await
        .expect("close the relay peer");
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

struct Recovery {
    owner: OwnerId,
    enrollment: OwnerRecord,
    original: PublicKey,
    replacement: PublicKey,
}

#[derive(cucumber::World, Default)]
struct RelayScenario {
    peers: BTreeMap<String, Peer>,
    relay: Option<Relay>,
    channel: Option<ChannelId>,
    direct: Option<ChannelId>,
    messages: BTreeMap<String, MsgId>,
    recovery: Option<Recovery>,
    next_idem: u8,
}

impl fmt::Debug for RelayScenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelayScenario")
            .field("participants", &self.peers.keys())
            .finish_non_exhaustive()
    }
}

impl RelayScenario {
    fn peer(&self, name: &str) -> &Peer {
        self.peers
            .get(name)
            .unwrap_or_else(|| panic!("{name} must use the relay first"))
    }

    fn channel(&self) -> &ChannelId {
        self.channel.as_ref().expect("create a channel first")
    }

    fn direct(&self) -> &ChannelId {
        self.direct.as_ref().expect("send a direct message first")
    }

    fn message(&self, text: &str) -> (MsgId, String) {
        let id = self
            .messages
            .get(text)
            .unwrap_or_else(|| panic!("send {text:?} first"));
        (id.clone(), text.to_owned())
    }

    fn fresh(&mut self) -> IdemKey {
        self.next_idem = self.next_idem.checked_add(1).expect("retry key count");
        IdemKey([self.next_idem; 16])
    }
}

#[given(regex = r"^(\w+) uses the relay$")]
async fn use_relay(s: &mut RelayScenario, name: String) {
    assert!(
        !s.peers.contains_key(&name),
        "{name} already uses the relay"
    );
    if s.relay.is_none() {
        s.relay = Some(
            timeout(WAIT, Relay::spawn())
                .await
                .expect("start the relay"),
        );
    }
    let peer = Peer::start(&name, s.relay.as_ref().unwrap()).await;
    s.peers.insert(name, peer);
}

#[given(regex = r"^(\w+) knows the relay address for (\w+)$")]
fn knows_address(s: &mut RelayScenario, contact: String, provider: String) {
    s.peer(&contact).knows(&s.peer(&provider).transport.addr());
}

#[given(regex = r"^(\w+) creates a channel with (\w+) as an observer$")]
fn create_channel(s: &mut RelayScenario, creator: String, observer: String) {
    assert!(s.channel.is_none(), "channel already created");
    let retry = s.fresh();
    let creator = s.peer(&creator);
    let observer = s.peer(&observer);
    let observer = Observer {
        identity: observer.identity.clone(),
        kem_key: observer.kem.clone(),
    };
    let id = creator
        .node()
        .create_channel(
            &creator.identity,
            "Relay channel",
            &[observer],
            retry,
            now(),
        )
        .unwrap();
    s.channel = Some(id);
}

#[given(regex = r#"^(\w+) sends "([^"]+)" in the channel$"#)]
#[when(regex = r#"^(\w+) sends "([^"]+)" in the channel$"#)]
fn send(s: &mut RelayScenario, sender: String, text: String) {
    let retry = s.fresh();
    let sender = s.peer(&sender);
    let id = sender
        .node()
        .send(
            &sender.identity,
            s.channel(),
            Content::text(&text),
            None,
            retry,
            now(),
        )
        .unwrap();
    assert!(s.messages.insert(text, id).is_none(), "duplicate message");
}

#[given(regex = r"^(\w+) admits (\w+) as a writer with access to new messages$")]
fn admit(s: &mut RelayScenario, creator: String, writer: String) {
    let retry = s.fresh();
    let creator = s.peer(&creator);
    let writer = s.peer(&writer);
    creator
        .node()
        .grant(
            &creator.identity,
            s.channel(),
            MemberAdmission {
                subject: &writer.identity,
                kem_key: &writer.kem,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::FromGrant,
            },
            retry,
            now(),
        )
        .unwrap();
}

#[when(regex = r"^(\w+) follows the channel$")]
fn follow(s: &mut RelayScenario, actor: String) {
    s.peer(&actor).node().join(s.channel());
}

#[then(regex = r"^(\w+) reads these messages:$")]
async fn read_channel(
    s: &mut RelayScenario,
    reader: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let table = step.table.as_ref().expect("include a message table");
    let (header, rows) = table.rows.split_first().expect("include a table header");
    assert_eq!(header.as_slice(), ["Message"]);
    assert!(!rows.is_empty(), "include at least one message");
    let expected = rows
        .iter()
        .map(|row| {
            let [text] = row.as_slice() else {
                panic!("expected one message, got {row:?}");
            };
            s.message(text)
        })
        .collect();
    s.peer(&reader).sees(s.channel(), expected).await;
}

#[when(regex = r#"^(\w+) sends "([^"]+)" directly to (\w+)$"#)]
fn send_direct(s: &mut RelayScenario, sender: String, text: String, recipient: String) {
    let retry = s.fresh();
    let sender = s.peer(&sender);
    let recipient = s.peer(&recipient);
    let (channel, id) = sender
        .node()
        .dm(
            &sender.identity,
            &recipient.identity,
            Some(&recipient.kem),
            Content::text(&text),
            retry,
            now(),
        )
        .unwrap();
    let expected =
        ChannelId::direct(&sender.identity, &recipient.identity, &Registry::default()).unwrap();
    assert_eq!(channel, expected);
    assert!(
        s.direct.replace(channel).is_none(),
        "direct channel already open"
    );
    assert!(s.messages.insert(text, id).is_none(), "duplicate message");
}

#[then(regex = r#"^(\w+) reads "([^"]+)" in the direct channel$"#)]
async fn read_direct(s: &mut RelayScenario, reader: String, text: String) {
    s.peer(&reader)
        .sees(s.direct(), vec![s.message(&text)])
        .await;
}

#[then(regex = r"^the replica for (\w+) has no copy of the direct channel$")]
fn no_direct_copy(s: &mut RelayScenario, actor: String) {
    let node = s.peer(&actor).node();
    assert!(!node.channels().any(|id| id == s.direct()));
}

#[given(regex = r"^(\w+) holds a recovered owner key$")]
fn recovered_owner(s: &mut RelayScenario, provider: String) {
    // Send the signed version 1 history through the current transport.
    let owner = OwnerId(OwnerRecordId(Digest::new(
        Classic::ID,
        include_bytes!("fixtures/owner-v1/enrollment.digest").to_vec(),
    )));
    let enrollment =
        OwnerRecord::from_bytes(include_bytes!("fixtures/owner-v1/enrollment.postcard")).unwrap();
    let recovery =
        OwnerRecord::from_bytes(include_bytes!("fixtures/owner-v1/recovery.postcard")).unwrap();
    let OwnerChange::Enroll { keys, .. } = enrollment.change().unwrap() else {
        panic!("expected a version 1 enrollment");
    };

    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let mut seed = SeededEntropy::new(&[4; 32]);
    let (secret, replacement) = suite.sig_keygen(&mut seed).unwrap();
    let (kem, _) = suite.kem_keygen(&mut seed).unwrap();
    {
        let mut node = s.peer(&provider).node();
        assert_eq!(
            node.add_identity(secret, kem, &[], now()).unwrap(),
            replacement
        );
        assert!(
            node.pin_owner(owner.clone(), &[enrollment.clone(), recovery])
                .unwrap()
        );
    }
    assert!(
        s.recovery
            .replace(Recovery {
                owner,
                enrollment,
                original: keys.signing,
                replacement,
            })
            .is_none()
    );
}

#[given(regex = r"^(\w+) pins the original enrollment of that owner$")]
fn pin_enrollment(s: &mut RelayScenario, contact: String) {
    let recovery = s.recovery.as_ref().expect("load a recovered owner first");
    assert!(
        s.peer(&contact)
            .node()
            .pin_owner(
                recovery.owner.clone(),
                std::slice::from_ref(&recovery.enrollment),
            )
            .unwrap()
    );
}

#[given(regex = r"^(\w+) shares the owner key history with (\w+)$")]
fn share_history(s: &mut RelayScenario, provider: String, contact: String) {
    let recovery = s.recovery.as_ref().expect("load a recovered owner first");
    s.peer(&provider)
        .node()
        .share_owner_with(s.peer(&contact).transport.peer_id(), recovery.owner.clone())
        .unwrap();
}

fn owner_key(peer: &Peer, owner: &OwnerId) -> Option<PublicKey> {
    match peer.node().owner_contact(owner) {
        OwnerResolution::Active(history) => Some(history.keys().signing.clone()),
        _ => None,
    }
}

#[then(regex = r"^(\w+) sees the original owner key$")]
fn sees_original(s: &mut RelayScenario, contact: String) {
    let recovery = s.recovery.as_ref().expect("load a recovered owner first");
    let actual = owner_key(s.peer(&contact), &recovery.owner);
    assert_eq!(actual.as_ref(), Some(&recovery.original));
}

#[when(regex = r"^(\w+) watches the owner at the endpoint for (\w+)$")]
fn watch_history(s: &mut RelayScenario, contact: String, provider: String) {
    let recovery = s.recovery.as_ref().expect("load a recovered owner first");
    let contact = s.peer(&contact);
    let address = s.peer(&provider).transport.addr();
    contact
        .node()
        .watch_owner_at(address.peer.clone(), recovery.owner.clone())
        .unwrap();
    contact.knows(&address);
}

#[then(regex = r"^(\w+) learns the recovered owner key$")]
async fn sees_recovery(s: &mut RelayScenario, contact: String) {
    let recovery = s.recovery.as_ref().expect("load a recovered owner first");
    let peer = s.peer(&contact);
    let deadline = Instant::now() + WAIT;
    loop {
        let actual = owner_key(peer, &recovery.owner);
        if actual.as_ref() == Some(&recovery.replacement) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{contact} resolved {actual:?}, expected {:?}",
            recovery.replacement
        );
        sleep(POLL).await;
    }
}

#[then(regex = r"^the replicas for (\w+) and (\w+) have no channels$")]
fn no_channels(s: &mut RelayScenario, first: String, second: String) {
    for name in [first, second] {
        let node = s.peer(&name).node();
        assert!(node.channels().next().is_none(), "{name} has a channel");
        assert!(
            node.checkpoint().unwrap().rows.is_empty(),
            "{name} has a journal row"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn scenarios() {
    let selected = std::env::var_os("AIRC_NODE_RELAY_SCENARIO")
        .map(|tag| tag.into_string().expect("relay scenario tag must be UTF-8"));
    let result = RelayScenario::cucumber()
        .with_default_cli()
        .max_concurrent_scenarios(1)
        .fail_on_skipped()
        .after(|_, _, _, _, world| {
            Box::pin(async move {
                if let Some(world) = world {
                    for peer in world.peers.values_mut() {
                        peer.close().await;
                    }
                }
            })
        })
        .filter_run(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/relay"),
            move |feature, rule, scenario| {
                selected.as_ref().is_none_or(|tag| {
                    scenario.tags.contains(tag)
                        || rule.is_some_and(|rule| rule.tags.contains(tag))
                        || feature.tags.contains(tag)
                })
            },
        )
        .await;
    assert!(
        !result.execution_has_failed() && result.passed_steps() > 0,
        "no matching scenario or failed relay steps"
    );
}
