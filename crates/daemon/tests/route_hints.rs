//! Route hints of introduced contacts: which a daemon shares, when an
//! introducer allows them, and when a daemon dials through them (ADR
//! 0094); and when a daemon syncs with an introduced contact.

use airc_crypto::{KemPublicKey, OsEntropy, PublicKey, Registry, suites::Classic};
use airc_daemon::introduction::{
    IntroducedPeers, IntroductionRoutes, ROUTE_HINT_WAIT_MS, shared_route_hints,
};
use airc_net::{PeerAddr, PeerId, Relays};
use airc_proto::introduction::{Contact, delivery::Capability};
use airc_proto::{TransportBinding, TransportKind, limits::MAX_ROUTE_HINTS};
use cucumber::arguments::quoted;
use cucumber::{World, given, then, when};
use std::collections::BTreeMap;

const NOW: u64 = 1_000_000;
const ROUTE_MS: u64 = airc_node::introduction::ROUTE_MS;

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    relays: Relays,
    identities: BTreeMap<String, (PublicKey, KemPublicKey)>,
    routes: IntroductionRoutes,
    now: u64,
    /// When Alice started introducing Charlie and Bob, and the request
    /// version she fixed once she stopped waiting: `true` for version 2.
    start: Option<(u64, Option<bool>)>,
    hints: Vec<String>,
    claim: u64,
    /// Whether an address for the contact's endpoint is known apart from
    /// a hinted route.
    address: bool,
    introduced: IntroducedPeers,
    /// Whether the transport holds a hinted route for the endpoint.
    installed: bool,
    route: Option<PeerAddr>,
}

impl std::fmt::Debug for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenario")
            .field("relays", &self.relays)
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn new() -> Self {
        Self {
            relays: Relays::Public,
            identities: BTreeMap::new(),
            routes: IntroductionRoutes::default(),
            now: NOW,
            start: None,
            hints: Vec::new(),
            claim: NOW + ROUTE_MS,
            address: false,
            introduced: IntroducedPeers::default(),
            installed: false,
            route: None,
        }
    }

    fn identity(&mut self, name: &str) -> (PublicKey, KemPublicKey) {
        self.identities
            .entry(name.to_owned())
            .or_insert_with(|| {
                let suite = Registry::default();
                let suite = suite.get(Classic::ID).unwrap();
                let (_, public) = suite.sig_keygen(&mut OsEntropy).unwrap();
                let (_, kem) = suite.kem_keygen(&mut OsEntropy).unwrap();
                (public, kem)
            })
            .clone()
    }

    fn capability(&mut self, name: &str, endpoint: &str, version: &str) -> Capability {
        let (identity, kem) = self.identity(name);
        Capability {
            route: TransportBinding {
                identity,
                transport: TransportKind::Iroh,
                node_id: endpoint.as_bytes().to_vec(),
                not_after_ms: self.now + ROUTE_MS,
            },
            kem,
            route_hints: match version {
                "1" => false,
                "2" => true,
                other => panic!("a capability has version 1 or 2, not {other:?}"),
            },
        }
    }
}

/// `none`, or a quoted list.
fn list(value: &str) -> Vec<String> {
    if value == "none" {
        return Vec::new();
    }
    let items = quoted(value);
    assert!(!items.is_empty(), "write none for an empty list");
    items.into_iter().map(str::to_owned).collect()
}

/// `the public relays`, `no relays`, or `the relays` and a quoted list.
fn relays(value: &str) -> Relays {
    match value {
        "the public relays" => Relays::Public,
        "no relays" => Relays::Disabled,
        _ => Relays::Custom(list(
            value
                .strip_prefix("the relays ")
                .unwrap_or_else(|| panic!("name the relays: {value:?}")),
        )),
    }
}

#[given(regex = r"^the daemon uses (the public relays|no relays|the relays .+)$")]
fn uses(s: &mut Scenario, value: String) {
    s.relays = relays(&value);
}

fn numbered(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| format!("https://relay-{i}.example.org"))
        .collect()
}

#[given("the daemon uses one relay more than a contact can carry")]
fn too_many(s: &mut Scenario) {
    s.relays = Relays::Custom(numbered(MAX_ROUTE_HINTS + 1));
}

#[then(regex = r"^a consenting participant shares (none|.+)$")]
fn shares(s: &mut Scenario, value: String) {
    let expected = if value == "the first relays, as many as a contact can carry" {
        numbered(MAX_ROUTE_HINTS)
    } else {
        list(&value)
    };
    assert_eq!(shared_route_hints(&s.relays), expected);
}

fn advertise(s: &mut Scenario, name: &str, endpoint: &str, what: &str) {
    let versions: &[&str] = match what {
        "nothing" => &[],
        "capability 1" => &["1"],
        "capability 2" => &["2"],
        "capabilities 2 then 1" => &["2", "1"],
        "capabilities 1 then 2" => &["1", "2"],
        other => panic!("unknown advertisement {other:?}"),
    };
    for version in versions {
        let cap = s.capability(name, endpoint, version);
        s.routes.observe(cap, s.now);
    }
}

#[given(
    regex = r"^(Charlie|Bob) advertises (nothing|capability [12]|capabilities 2 then 1|capabilities 1 then 2)$"
)]
#[when(
    regex = r"^(Charlie|Bob) advertises (nothing|capability [12]|capabilities 2 then 1|capabilities 1 then 2)$"
)]
fn advertises(s: &mut Scenario, name: String, what: String) {
    s.identity(&name);
    advertise(s, &name, &name, &what);
    settle(s);
}

fn pair(s: &mut Scenario) -> [PublicKey; 2] {
    [s.identity("Charlie").0, s.identity("Bob").0]
}

/// Fixes the request version of a started introduction once Alice stops
/// waiting, as the daemon does when its wait ends.
fn settle(s: &mut Scenario) {
    let [charlie, bob] = pair(s);
    if let Some((since, version @ None)) = &mut s.start
        && s.routes
            .route_hint_wait([&charlie, &bob], *since, s.now)
            .is_none()
    {
        *version = Some(s.routes.allow_route_hints([&charlie, &bob], s.now));
    }
}

#[when("Alice starts introducing Charlie and Bob")]
fn starts(s: &mut Scenario) {
    s.start = Some((s.now, None));
    settle(s);
}

#[when(regex = r"^the wait for route-hint support (has almost ended|ends)$")]
fn waited(s: &mut Scenario, how: String) {
    let (since, _) = s.start.expect("Alice started the introduction");
    s.now = since + ROUTE_HINT_WAIT_MS - u64::from(how == "has almost ended");
    settle(s);
}

/// Time passes after an advertisement: as long as the wait, or a
/// millisecond less.
#[given(regex = r"^a wait for route-hint support (has passed|has almost passed)$")]
fn passes(s: &mut Scenario, how: String) {
    s.now += ROUTE_HINT_WAIT_MS - u64::from(how == "has almost passed");
}

#[then(regex = r"^Alice waits for route-hint support( for a millisecond)?$")]
fn waits(s: &mut Scenario, millisecond: String) {
    let Some((since, None)) = s.start else {
        panic!("Alice fixed the version: {:?}", s.start);
    };
    if !millisecond.is_empty() {
        let [charlie, bob] = pair(s);
        assert_eq!(
            s.routes.route_hint_wait([&charlie, &bob], since, s.now),
            Some(s.now + 1)
        );
    }
}

#[when(
    "an earlier build at Charlie's endpoint renews his route with capability 1 until his capability 2 has ended"
)]
fn downgrade(s: &mut Scenario) {
    let ended = s.now + ROUTE_MS;
    s.now = ended - 1;
    advertise(s, "Charlie", "Charlie", "capability 1");
    advertise(s, "Bob", "Bob", "capabilities 2 then 1");
    s.now = ended;
    s.routes.expire(s.now);
    let charlie = s.identity("Charlie").0;
    assert!(s.routes.get(&charlie).is_some());
}

#[given("Charlie advertises capability 1 from another endpoint")]
#[when("Charlie advertises capability 1 from another endpoint")]
fn moved(s: &mut Scenario) {
    advertise(s, "Charlie", "Charlie's new endpoint", "capability 1");
}

/// The version Alice fixed for the introduction she started, or without
/// a start step, the version she allows for the pair now.
#[then(regex = r"^Alice issues requests of version (1|2) to Charlie and Bob$")]
fn requests(s: &mut Scenario, version: u8) {
    let fixed = match s.start {
        Some((_, fixed)) => fixed,
        None => {
            let [charlie, bob] = pair(s);
            Some(s.routes.allow_route_hints([&charlie, &bob], s.now))
        }
    };
    assert_eq!(fixed, Some(version == 2));
}

#[given(regex = r"^an introduced contact carries the route hints (.+)$")]
fn carries(s: &mut Scenario, value: String) {
    s.hints = list(&value);
}

#[given(regex = r"^its endpoint claim is (current|expired)$")]
fn claim(s: &mut Scenario, state: String) {
    s.claim = if state == "current" { s.now + 1 } else { s.now };
}

#[given(regex = r"^the daemon knows (no address|an address) for its endpoint$")]
fn known(s: &mut Scenario, value: String) {
    s.address = value == "an address";
}

/// The handoff of the contact, or the startup scan after a restart:
/// records the endpoint as a sync target and installs the route the hints
/// give, as the daemon installs it in the transport, which then knows an
/// address for the endpoint.
fn receive(s: &mut Scenario) {
    let (identity, kem) = s.identity("Bob");
    let contact = Contact {
        route: TransportBinding {
            identity,
            transport: TransportKind::Iroh,
            node_id: vec![7; 32],
            not_after_ms: s.claim,
        },
        kem_key: kem.clone(),
        exchange: kem,
    };
    let known = s.address || s.installed;
    s.route = s
        .introduced
        .receive(&contact, &s.hints, &s.relays, known, s.now);
    s.installed |= s.route.is_some();
}

#[when(regex = r"^the daemon receives the contact(?: again)?$")]
fn receives(s: &mut Scenario) {
    receive(s);
}

#[when("its endpoint claim ends")]
fn claim_ends(s: &mut Scenario) {
    s.now = s.claim;
}

#[when(regex = r"^the daemon restarts( after the endpoint claim ends)?$")]
fn restarts(s: &mut Scenario, ended: String) {
    if !ended.is_empty() {
        s.now = s.claim;
    }
    s.introduced = IntroducedPeers::default();
    s.installed = false;
    receive(s);
}

#[then(regex = r"^the daemon dials the contact through (no route|the relays .+)$")]
fn dials(s: &mut Scenario, value: String) {
    let expected = (value != "no route").then(|| PeerAddr {
        peer: PeerId(vec![7; 32]),
        relays: list(value.strip_prefix("the relays ").unwrap()),
        direct: Vec::new(),
    });
    assert_eq!(s.route, expected);
}

#[then(regex = r"^the contact is (a|not a) sync target$")]
fn target(s: &mut Scenario, value: String) {
    let targets: Vec<_> = s.introduced.targets(s.now).cloned().collect();
    let expected = match value.as_str() {
        "a" => vec![PeerId(vec![7; 32])],
        _ => Vec::new(),
    };
    assert_eq!(targets, expected);
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/route-hints");
cucumber::step_usage_test!(Scenario, FEATURES);
