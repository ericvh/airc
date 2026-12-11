//! Socket and journal observations for configured owner histories.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use airc_api::{api::Request, client, text};
use airc_crypto::{Registry, SeededEntropy};
use airc_daemon::{
    Options, run,
    state::{Journal, Keys, Saved},
};
use airc_net::{Config, PeerAddr, Relays, iroh::Transport};
use airc_node::{Node, OwnerResolution};
use airc_proto::owner::{OwnerExchange, OwnerId, OwnerRecord};
use airc_state::Paths;
use cucumber::{World, arguments::rows, gherkin::Step, given, then, when};
use tokio::time;

use super::{DEADLINE, Daemon, configure, directory, enroll, history_records, options};

struct Site {
    paths: Paths,
    daemon: Option<Daemon>,
    address: Option<String>,
}

#[derive(Clone, Copy)]
enum Actor {
    Provider,
    Watcher,
}

impl FromStr for Actor {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "provider" => Ok(Self::Provider),
            "watcher" => Ok(Self::Watcher),
            _ => Err("name the provider or watcher"),
        }
    }
}

impl Site {
    fn new(paths: Paths) -> Self {
        Self {
            paths,
            daemon: None,
            address: None,
        }
    }

    async fn start(&mut self) {
        assert!(self.daemon.is_none(), "the daemon is stopped");
        let daemon = Daemon::start(&self.paths).await;
        self.address = Some(daemon.status().await.addr);
        self.daemon = Some(daemon);
    }

    async fn stop(&mut self) {
        self.daemon.take().unwrap().stop().await;
    }

    fn running(&self) -> &Daemon {
        self.daemon.as_ref().unwrap()
    }

    fn address(&self) -> &String {
        self.address.as_ref().unwrap()
    }

    fn endpoint_only(&self) -> String {
        let mut address = text::parse_peer_addr(self.address()).unwrap();
        address.direct.clear();
        address.relays.clear();
        text::peer_addr(&address)
    }
}

#[derive(World)]
#[world(init = Self::new)]
struct History {
    provider: Site,
    watcher: Site,
    history: Option<(OwnerId, [OwnerRecord; 2])>,
    file_check: Option<Result<(), airc_state::Error>>,
    startup_refusal: Option<airc_daemon::Error>,
    private_route: Option<PrivateRoute>,
    _directory: tempfile::TempDir,
}

struct PrivateRoute {
    contact: Transport,
    outsider: Transport,
    discovered: Option<Vec<PeerAddr>>,
}

impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("provider", &self.provider.paths.dir)
            .field("watcher", &self.watcher.paths.dir)
            .finish_non_exhaustive()
    }
}

impl History {
    fn new() -> Self {
        let root = directory();
        Self {
            provider: Site::new(Paths::at(root.path().join("provider"))),
            watcher: Site::new(Paths::at(root.path().join("watcher"))),
            history: None,
            file_check: None,
            startup_refusal: None,
            private_route: None,
            _directory: root,
        }
    }

    fn site(&self, actor: Actor) -> &Site {
        match actor {
            Actor::Provider => &self.provider,
            Actor::Watcher => &self.watcher,
        }
    }

    fn site_mut(&mut self, actor: Actor) -> &mut Site {
        match actor {
            Actor::Provider => &mut self.provider,
            Actor::Watcher => &mut self.watcher,
        }
    }

    fn owner_history(&self) -> &(OwnerId, [OwnerRecord; 2]) {
        self.history.as_ref().unwrap()
    }

    fn full_history(&self) -> Vec<Vec<u8>> {
        self.owner_history()
            .1
            .iter()
            .map(|record| record.to_bytes().unwrap())
            .collect()
    }

    fn committed_histories(&self) -> Vec<Vec<Vec<u8>>> {
        history_records(&self.watcher.paths, &self.owner_history().0)
    }
}

#[given("a provider and watcher with separate daemon identities")]
fn identities(s: &mut History) {
    Keys::create(&s.provider.paths, None).unwrap();
    Keys::create(&s.watcher.paths, None).unwrap();
    assert_ne!(
        Keys::public(&s.provider.paths).unwrap().identity,
        Keys::public(&s.watcher.paths).unwrap().identity,
    );
}

#[given("the provider has the owner's signed enrollment and recovery")]
fn owner_history(s: &mut History) {
    s.history = Some(enroll(&s.provider.paths));
}

#[given(regex = r"^the (provider|watcher) starts$")]
#[when(regex = r"^the (provider|watcher) starts$")]
async fn start(s: &mut History, actor: Actor) {
    s.site_mut(actor).start().await;
}

#[given("the watcher announces its endpoint before the pairing is installed")]
async fn get_watcher_endpoint(s: &mut History) {
    s.watcher.start().await;
    s.watcher.stop().await;
}

#[given(
    regex = r"^the (provider|watcher) configures owner contacts with (the full history|the enrollment|the journal pin):$"
)]
#[when(
    regex = r"^the (provider|watcher) configures owner contacts with (the full history|the enrollment|the journal pin):$"
)]
fn contact_routes(s: &mut History, actor: Actor, evidence: String, #[step] step: &Step) {
    let (owner, records) = s.owner_history();
    let records = match evidence.as_str() {
        "the full history" => &records[..],
        "the enrollment" => &records[..1],
        "the journal pin" => &[],
        _ => unreachable!("the evidence matches the step"),
    };
    let mut watch = Vec::new();
    let mut share = Vec::new();
    for [route, peer, address] in rows(step, ["route", "peer", "address"]) {
        let peer = s.site(peer.parse().unwrap());
        let token = match address.as_str() {
            "advertised" => peer.address().clone(),
            "endpoint only" => peer.endpoint_only(),
            _ => panic!("unknown address form {address}"),
        };
        match route.as_str() {
            "watch" => watch.push(token),
            "share" => share.push(token),
            _ => panic!("unknown route direction {route}"),
        }
    }
    configure(&s.site(actor).paths, owner, records, &watch, &share);
}

#[when("the operator checks the watcher's owner contact file")]
fn offline_check(s: &mut History) {
    s.file_check = Some(airc_daemon::check_owner_contacts(&s.watcher.paths));
}

#[given("the watcher is configured with that history and a malformed watch address")]
fn invalid_watch(s: &mut History) {
    let (owner, records) = s.owner_history();
    configure(
        &s.watcher.paths,
        owner,
        records,
        &["not a peer token".into()],
        &[],
    );
}

#[then("the offline check reports an invalid address in the first owner entry")]
fn invalid_watch_check(s: &mut History) {
    let error = s.file_check.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, airc_state::Error::Settings { path, reason }
            if path == &s.watcher.paths.dir.join("owner-contacts.yaml")
                && reason == "owner entry 1: invalid peer address token"),
        "{error}"
    );
}

#[then("the owner contact file passes the offline check")]
fn checked(s: &mut History) {
    s.file_check.take().unwrap().unwrap();
}

#[when("the operator attempts to start the watcher")]
async fn attempt_start(s: &mut History) {
    s.startup_refusal = Some(
        time::timeout(
            DEADLINE,
            run(options(&s.watcher.paths), || {
                panic!("invalid pairing was served")
            }),
        )
        .await
        .unwrap()
        .unwrap_err(),
    );
}

#[then("the watcher refuses to serve because it holds no local owner signing key")]
fn refused_share(s: &mut History) {
    let error = s.startup_refusal.take().unwrap();
    assert!(
        matches!(&error, airc_daemon::Error::OwnerContacts(airc_state::Error::Settings { path, reason })
            if path == &s.watcher.paths.dir.join("owner-contacts.yaml")
                && reason.contains("owner has no local signing key")),
        "{error}"
    );
}

#[then("its journal has no pin for that owner")]
fn no_partial_pin(s: &mut History) {
    assert!(s.committed_histories().is_empty());
    let mut node = Node::new(
        Registry::default(),
        airc_net::PeerId(Vec::new()),
        airc_proto::TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"watcher journal probe")),
    );
    Journal::restore_owner_evidence(&s.watcher.paths, &mut node).unwrap();
    assert!(matches!(
        node.owner_contact(&s.owner_history().0),
        OwnerResolution::Unknown
    ));
}

#[when("the watcher keeps the signed history and removes the share route")]
fn without_share(s: &mut History) {
    let (owner, records) = s.owner_history();
    configure(&s.watcher.paths, owner, records, &[], &[]);
}

#[then("the watcher's journal holds the full owner history")]
fn history_after_start(s: &mut History) {
    assert_eq!(s.committed_histories().last(), Some(&s.full_history()));
}

#[then("both daemons have no joined channels")]
async fn no_channels(s: &mut History) {
    assert_eq!(s.watcher.running().status().await.channels, 0);
    assert_eq!(s.provider.running().status().await.channels, 0);
}

#[then("the watcher's journal receives the full owner history")]
async fn receives_recovery(s: &mut History) {
    let expected = s.full_history();
    time::timeout(DEADLINE, async {
        while s.committed_histories().last() != Some(&expected) {
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("signed recovery did not reach the watcher");
}

#[when(regex = r"^the (provider|watcher) stops$")]
async fn stop(s: &mut History, actor: Actor) {
    s.site_mut(actor).stop().await;
}

#[when("the watcher saves the provider as an ordinary peer without route hints")]
fn saved_endpoint_only(s: &mut History) {
    let mut saved = Saved::load(&s.watcher.paths).unwrap();
    saved.peers.push(s.provider.endpoint_only());
    saved.store(&s.watcher.paths).unwrap();
}

#[then("the saved peer entry has the provider's endpoint and no route hints")]
fn stored_endpoint_only(s: &mut History) {
    let saved = Saved::load(&s.watcher.paths).unwrap();
    let [token] = saved.peers.as_slice() else {
        panic!("expected one saved peer");
    };
    let saved = text::parse_peer_addr(token).unwrap();
    let provider = text::parse_peer_addr(s.provider.address()).unwrap();
    assert_eq!(saved.peer, provider.peer);
    assert!(saved.direct.is_empty());
    assert!(saved.relays.is_empty());
}

#[then("the watcher's only listed peer has the provider's configured address")]
async fn configured_route(s: &mut History) {
    let peers = s.watcher.running().peers().await;
    let [peer] = peers.as_slice() else {
        panic!("expected one peer, got {peers:?}")
    };
    assert_eq!(peer.addr.as_ref(), Some(s.provider.address()));
}

#[then("the watcher reconnects to the provider with hybrid key exchange")]
async fn hybrid_reconnect(s: &mut History) {
    time::timeout(DEADLINE, async {
        loop {
            if s.watcher.running().peers().await.iter().any(|peer| {
                peer.addr.as_ref() == Some(s.provider.address())
                    && peer.connected
                    && peer.key_exchange.as_deref() == Some("X25519MLKEM768")
            }) {
                break;
            }
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("configured watcher did not reconnect with hybrid key exchange");
}

#[when("both daemons stop")]
async fn stop_both(s: &mut History) {
    s.watcher.stop().await;
    s.provider.stop().await;
}

#[then("the watcher's journal still holds the full owner history in one record")]
fn history_committed_once(s: &mut History) {
    assert_eq!(s.committed_histories(), [s.full_history()]);
}

#[then("the watcher's journal holds the enrollment followed by the full owner history")]
fn pin_and_recovery(s: &mut History) {
    let full = s.full_history();
    assert_eq!(s.committed_histories(), [full[..1].to_vec(), full]);
}

#[given("a watcher with an owner-only route to a contact")]
async fn private_contact(s: &mut History) {
    Keys::create(&s.watcher.paths, None).unwrap();
    let bind = || {
        Transport::bind(Config {
            relays: Relays::Disabled,
            direct: true,
            loopback: true,
            ..Config::default()
        })
    };
    let contact = bind().await.unwrap();
    let outsider = bind().await.unwrap();
    let (owner, records) = enroll(&s.watcher.paths);
    configure(
        &s.watcher.paths,
        &owner,
        &records[..1],
        &[text::peer_addr(&contact.addr())],
        &[],
    );
    s.history = Some((owner, records));
    s.private_route = Some(PrivateRoute {
        contact,
        outsider,
        discovered: None,
    });
}

#[given("the watcher starts with ordinary peer discovery enabled")]
async fn start_discoverable(s: &mut History) {
    let daemon = Daemon::start_with(Options {
        share_known_peers: true,
        ..options(&s.watcher.paths)
    })
    .await;
    s.watcher.address = Some(daemon.status().await.addr);
    s.watcher.daemon = Some(daemon);
}

#[when("an unrelated peer requests the watcher's discovery addresses")]
async fn discover(s: &mut History) {
    let watcher = text::parse_peer_addr(s.watcher.address()).unwrap();
    let route = s.private_route.as_mut().unwrap();
    route.discovered = Some(
        time::timeout(DEADLINE, route.outsider.discover(&watcher))
            .await
            .unwrap()
            .unwrap(),
    );
}

#[then("the watcher returns no discovery addresses")]
fn no_addresses(s: &mut History) {
    let discovered = s.private_route.as_mut().unwrap().discovered.take().unwrap();
    assert!(discovered.is_empty(), "{discovered:?}");
}

#[when("the contact sends a channel sync request to the watcher")]
async fn request_channel_sync(s: &mut History) {
    let watcher = text::parse_peer_addr(s.watcher.address()).unwrap();
    let contact = &s.private_route.as_ref().unwrap().contact;
    contact.add_peer(&watcher).unwrap();
    let sync = airc_proto::Wire::Sync {
        bindings: Vec::new(),
        summaries: Vec::new(),
        reply: false,
    };
    contact
        .send(&watcher.peer, &sync.to_bytes().unwrap())
        .await
        .unwrap();
}

#[then("the next two datagrams to the contact are owner history requests")]
async fn owner_only_datagrams(s: &mut History) {
    let contact = &s.private_route.as_ref().unwrap().contact;
    let owner = &s.owner_history().0;
    for _ in 0..2 {
        let incoming = time::timeout(DEADLINE, contact.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            OwnerExchange::from_bytes(&incoming.bytes),
            Ok(OwnerExchange::List { owner: found, .. }) if &found == owner
        ));
    }
}

async fn observed_contact_sync(s: &History) -> Option<u8> {
    let endpoint = text::peer(&s.private_route.as_ref().unwrap().contact.peer_id());
    s.watcher
        .running()
        .peers()
        .await
        .into_iter()
        .find(|peer| peer.peer == endpoint)
        .expect("the owner route is listed")
        .observed_sync
}

#[then("the watcher has observed no channel sync from the contact")]
async fn no_private_sync(s: &mut History) {
    assert_eq!(observed_contact_sync(s).await, None);
}

#[then("the contact receives a channel sync reply from the watcher")]
async fn regular_sync_reply(s: &mut History) {
    let watcher = text::parse_peer_addr(s.watcher.address()).unwrap();
    let contact = &s.private_route.as_ref().unwrap().contact;
    time::timeout(DEADLINE, async {
        loop {
            let incoming = contact.recv().await.unwrap();
            if incoming.from == watcher.peer
                && matches!(
                    airc_proto::Wire::from_bytes(&incoming.bytes),
                    Ok(airc_proto::Wire::Sync { reply: true, .. })
                )
            {
                break;
            }
        }
    })
    .await
    .expect("ordinary peer did not receive a channel sync reply");
}

#[then("the watcher has observed channel sync from the contact")]
async fn regular_sync_observed(s: &mut History) {
    assert!(observed_contact_sync(s).await.is_some());
}

#[when("the provider starts as an ordinary peer")]
async fn start_regular_peer(s: &mut History) {
    Keys::create(&s.provider.paths, None).unwrap();
    s.provider.start().await;
}

#[when(regex = r"^the watcher adds the (provider|contact) as an ordinary peer$")]
async fn add_regular_peer(s: &mut History, peer: String) {
    let addr = match peer.as_str() {
        "provider" => s.provider.address().clone(),
        "contact" => text::peer_addr(&s.private_route.as_ref().unwrap().contact.addr()),
        _ => unreachable!("the peer matches the step"),
    };
    client::call(&s.watcher.paths, &Request::PeerAdd { addr })
        .await
        .unwrap();
}

#[then("the watcher returns only the ordinary peer's endpoint")]
fn discoverable_peer(s: &mut History) {
    let ordinary = text::parse_peer_addr(s.provider.address()).unwrap();
    let peers = s.private_route.as_mut().unwrap().discovered.take().unwrap();
    let [found] = peers.as_slice() else {
        panic!("expected one advertised endpoint, got {peers:?}");
    };
    assert_eq!(found.peer, ordinary.peer);
    assert!(!found.direct.is_empty());
    assert!(
        found
            .direct
            .iter()
            .all(|hint| ordinary.direct.contains(hint))
    );
}

#[when("the watcher and all test peers stop")]
async fn stop_private_endpoints(s: &mut History) {
    s.watcher.stop().await;
    s.provider.stop().await;
    let route = s.private_route.take().unwrap();
    route.outsider.close().await;
    route.contact.close().await;
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<History>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/owner-contacts/history.feature"
);
cucumber::step_usage_test!(History, FEATURES);
