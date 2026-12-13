//! Socket and journal observations for configured owner histories.

use std::fmt;
use std::time::Duration;

use airc_api::{
    api::{Request, op},
    client, text,
};
use airc_daemon::{
    run,
    state::{Journal, Keys, Saved},
};
use airc_net::{Config, PeerAddr, Relays, iroh::Transport};
use airc_node::OwnerResolution;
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

impl Site {
    fn new(paths: Paths) -> Self {
        Self {
            paths,
            daemon: None,
            address: None,
        }
    }

    async fn start(&mut self, discovery: bool) {
        assert!(self.daemon.is_none(), "the daemon is stopped");
        let mut config = options(&self.paths);
        config.share_known_peers = discovery;
        let daemon = Daemon::start_with(config).await;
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
        let provider = super::identity(&root, "provider");
        let watcher = super::identity(&root, "watcher");
        assert_ne!(
            Keys::public(&provider).unwrap().identity,
            Keys::public(&watcher).unwrap().identity
        );
        Self {
            provider: Site::new(provider),
            watcher: Site::new(watcher),
            history: None,
            file_check: None,
            startup_refusal: None,
            private_route: None,
            _directory: root,
        }
    }

    fn site(&self, actor: &str) -> &Site {
        match actor {
            "provider" => &self.provider,
            "watcher" => &self.watcher,
            _ => panic!("unknown contact peer {actor}"),
        }
    }

    fn site_mut(&mut self, actor: &str) -> &mut Site {
        match actor {
            "provider" => &mut self.provider,
            "watcher" => &mut self.watcher,
            _ => panic!("unknown contact peer {actor}"),
        }
    }

    fn owner_history(&self) -> &(OwnerId, [OwnerRecord; 2]) {
        self.history.as_ref().unwrap()
    }

    fn full_history(&self) -> Vec<Vec<u8>> {
        super::encoded(&self.owner_history().1)
    }

    fn committed_histories(&self) -> Vec<Vec<Vec<u8>>> {
        history_records(&self.watcher.paths, &self.owner_history().0)
    }
}

#[given("the provider has the owner's signed enrollment and recovery")]
fn owner_history(s: &mut History) {
    s.history = Some(enroll(&s.provider.paths));
}

#[given(regex = r"^the (provider|watcher) starts( with ordinary peer discovery enabled)?$")]
#[when(regex = r"^the (provider|watcher) starts( with ordinary peer discovery enabled)?$")]
async fn start(s: &mut History, actor: String, discovery: String) {
    s.site_mut(&actor).start(!discovery.is_empty()).await;
}

#[given(regex = r"^the (provider|watcher) stops$")]
#[when(regex = r"^the (provider|watcher) stops$")]
async fn stop(s: &mut History, actor: String) {
    s.site_mut(&actor).stop().await;
}

#[given(
    regex = r"^the (provider|watcher) configures owner contacts with (the full history|the enrollment|the journal pin) and (these routes|no routes)$"
)]
#[when(
    regex = r"^the (provider|watcher) configures owner contacts with (the full history|the enrollment|the journal pin) and (these routes|no routes)$"
)]
fn contact_routes(
    s: &mut History,
    actor: String,
    evidence: String,
    routes: String,
    #[step] step: &Step,
) {
    let (owner, records) = s.owner_history();
    let records = match evidence.as_str() {
        "the full history" => &records[..],
        "the enrollment" => &records[..1],
        "the journal pin" => &[],
        _ => unreachable!("the evidence matches the step"),
    };
    let paths = &s.site(&actor).paths;
    if routes == "no routes" {
        assert!(step.table.is_none());
        return configure(paths, owner, records, &[], &[]);
    }
    let mut watch = Vec::new();
    let mut share = Vec::new();
    for [route, peer, address] in rows(step, ["route", "peer", "address"]) {
        let token = match address.as_str() {
            "advertised" => s.site(peer).address().clone(),
            "endpoint only" => s.site(peer).endpoint_only(),
            "malformed" if peer.is_empty() => "not a peer token".into(),
            _ => panic!("unknown address form {address}"),
        };
        match route.as_str() {
            "watch" => watch.push(token),
            "share" => share.push(token),
            _ => panic!("unknown route direction {route}"),
        }
    }
    configure(paths, owner, records, &watch, &share);
}

#[when("the operator checks the watcher's owner contact file")]
fn offline_check(s: &mut History) {
    s.file_check = Some(airc_daemon::check_owner_contacts(&s.watcher.paths));
}

#[then(
    regex = r"^the offline check (accepts the owner contact file|reports an invalid address in the first owner entry)$"
)]
fn file_checked(s: &mut History, expected: String) {
    let result = s.file_check.take().unwrap();
    if expected == "accepts the owner contact file" {
        result.unwrap();
    } else {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, airc_state::Error::Settings { path, reason }
                if path == &s.watcher.paths.dir.join("owner-contacts.yaml")
                    && reason == "owner entry 1: invalid peer address token"),
            "{error}"
        );
    }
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
    let mut node = super::owner_replica(b"watcher journal probe");
    Journal::restore_owner_evidence(&s.watcher.paths, &mut node).unwrap();
    assert!(matches!(
        node.owner_contact(&s.owner_history().0),
        OwnerResolution::Unknown
    ));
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

#[then(
    regex = r"^the watcher's journal holds (the full owner history(?: in one record)?|the enrollment followed by the full owner history)$"
)]
fn committed_history(s: &mut History, expected: String) {
    let full = s.full_history();
    let actual = s.committed_histories();
    if expected == "the full owner history" {
        assert_eq!(actual.last(), Some(&full));
        return;
    }
    let records = if expected == "the full owner history in one record" {
        vec![full]
    } else {
        vec![full[..1].to_vec(), full]
    };
    assert_eq!(actual, records);
}

#[given("a watcher with an owner-only route to a contact")]
async fn private_contact(s: &mut History) {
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

/// An ordinary peer is served channel sync: the watcher's own round, or its
/// answer to the peer's request when it has run no round with it recently
/// (ADR 0086).
#[then("the contact receives channel sync from the watcher")]
async fn regular_sync_reply(s: &mut History) {
    let watcher = text::parse_peer_addr(s.watcher.address()).unwrap();
    let contact = &s.private_route.as_ref().unwrap().contact;
    time::timeout(DEADLINE, async {
        loop {
            let incoming = contact.recv().await.unwrap();
            if incoming.from == watcher.peer
                && matches!(
                    airc_proto::Wire::from_bytes(&incoming.bytes),
                    Ok(airc_proto::Wire::Sync { .. })
                )
            {
                break;
            }
        }
    })
    .await
    .expect("ordinary peer did not receive channel sync");
}

#[then(regex = r"^the watcher has observed (no )?channel sync from the contact$")]
async fn contact_sync_observed(s: &mut History, absence: String) {
    assert_eq!(
        observed_contact_sync(s).await.is_some(),
        absence.is_empty(),
        "channel sync from the contact"
    );
}

#[when(regex = r"^the watcher adds the (provider|contact) as an ordinary peer$")]
async fn add_regular_peer(s: &mut History, peer: String) {
    let addr = match peer.as_str() {
        "provider" => s.provider.address().clone(),
        "contact" => text::peer_addr(&s.private_route.as_ref().unwrap().contact.addr()),
        _ => unreachable!("the peer matches the step"),
    };
    client::call(&s.watcher.paths, &Request::PeerAdd(op::PeerAdd { addr }))
        .await
        .unwrap();
}

#[then(regex = r"^the watcher returns (no discovery addresses|only the ordinary peer's endpoint)$")]
fn discovery_addresses(s: &mut History, expected: String) {
    let peers = s.private_route.as_mut().unwrap().discovered.take().unwrap();
    if expected == "no discovery addresses" {
        assert!(peers.is_empty(), "{peers:?}");
        return;
    }

    let ordinary = text::parse_peer_addr(s.provider.address()).unwrap();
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

#[when("the contact and the unrelated peer stop")]
async fn stop_private_endpoints(s: &mut History) {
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
