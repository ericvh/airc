//! Transport behaviour on the public [`Transport`] API, a loopback relay,
//! and `test-utils`.

mod common;

use std::collections::BTreeMap;
use std::fmt;

use airc_net::PeerId;
use airc_net::iroh::testing::Relay;
use airc_net::iroh::{Error, MAX_DATAGRAM_BYTES, Transport};
use airc_net::{Config, Datagram, Relays};
use common::{WAIT, local};
use cucumber::arguments::names;
use cucumber::{World, given, then, when};

/// How an endpoint in a scenario is bound.
#[derive(Clone, Copy)]
enum PathKind {
    Relay,
    Direct,
}

/// The state of one scenario: a loopback relay when a scenario uses one,
/// the endpoints, and the last send and the datagrams it produced.
#[derive(World)]
#[world(init = Self::new)]
struct Paths {
    relay: Option<Relay>,
    endpoints: BTreeMap<String, Transport>,
    path: Option<PathKind>,
    sent: Vec<Vec<u8>>,
    received: Vec<Datagram>,
    last_send: Option<Result<(), Error>>,
}

impl fmt::Debug for Paths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paths")
            .field("endpoints", &self.endpoints.keys())
            .field("sent", &self.sent.len())
            .field("received", &self.received.len())
            .field("last_send", &self.last_send)
            .finish_non_exhaustive()
    }
}

impl Paths {
    fn new() -> Self {
        Self {
            relay: None,
            endpoints: BTreeMap::new(),
            path: None,
            sent: Vec::new(),
            received: Vec::new(),
            last_send: None,
        }
    }

    fn endpoint(&self, name: &str) -> &Transport {
        self.endpoints
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not bound"))
    }

    async fn bind(&mut self, name: &str, path: PathKind) {
        assert!(
            !self.endpoints.contains_key(name),
            "{name} is already bound"
        );
        if let Some(bound) = self.path {
            assert!(
                matches!(
                    (bound, path),
                    (PathKind::Relay, PathKind::Relay) | (PathKind::Direct, PathKind::Direct)
                ),
                "{name} must use the same path as the endpoints already bound"
            );
        }
        self.path = Some(path);
        let (relays, direct, require_hybrid) = match path {
            PathKind::Relay => {
                if self.relay.is_none() {
                    self.relay = Some(
                        tokio::time::timeout(WAIT, Relay::spawn())
                            .await
                            .expect("start the relay"),
                    );
                }
                let url = self.relay.as_ref().expect("relay").url.clone();
                (Relays::Custom(vec![url]), false, true)
            }
            PathKind::Direct => (Relays::Disabled, true, false),
        };
        let transport = Transport::bind(Config {
            relays,
            direct,
            require_hybrid,
            insecure_relay_certificates: true,
            loopback: true,
            ..Config::default()
        })
        .await
        .unwrap();
        tokio::time::timeout(WAIT, transport.online())
            .await
            .expect("endpoint comes online");
        self.endpoints.insert(name.to_owned(), transport);
    }

    async fn send_bytes(&mut self, from: &str, to: &str, bytes: &[u8]) {
        let peer = self.endpoint(to).peer_id();
        let result = self.endpoint(from).send(&peer, bytes).await;
        if result.is_ok() {
            self.sent.push(bytes.to_vec());
        }
        self.last_send = Some(result);
    }

    fn expect_send_ok(&self) {
        self.last_send
            .as_ref()
            .expect("send")
            .as_ref()
            .unwrap_or_else(|error| panic!("send failed: {error}"));
    }

    async fn recv_one(&mut self, name: &str) -> Datagram {
        let datagram = tokio::time::timeout(WAIT, self.endpoint(name).recv())
            .await
            .expect("a datagram arrives until the deadline")
            .expect("transport is open");
        assert_eq!(datagram.to, self.endpoint(name).peer_id());
        datagram
    }
}

fn hybrid_group(transport: &Transport, peer: &PeerId) -> Option<String> {
    transport
        .peer_connection(peer)
        .expect("open peer QUIC")
        .key_exchange
}

#[given(regex = r"^(.+) uses? the relay$")]
async fn use_relay(world: &mut Paths, endpoints: String) {
    for name in names(&endpoints) {
        world.bind(name, PathKind::Relay).await;
    }
}

#[given(regex = r"^(.+) uses? a direct path$")]
async fn use_direct(world: &mut Paths, endpoints: String) {
    for name in names(&endpoints) {
        world.bind(name, PathKind::Direct).await;
    }
}

#[given(regex = r"^(\w+) knows (\w+)'s relay address$")]
fn knows_relay_address(world: &mut Paths, contact: String, provider: String) {
    assert!(
        matches!(world.path, Some(PathKind::Relay)),
        "a relay address needs the relay"
    );
    let address = local(world.endpoint(&provider));
    assert!(!address.relays.is_empty(), "{provider} names no relay");
    world.endpoint(&contact).add_peer(&address).unwrap();
}

#[given(regex = r"^(\w+) knows (\w+)'s address$")]
fn knows_address(world: &mut Paths, contact: String, provider: String) {
    let address = local(world.endpoint(&provider));
    world.endpoint(&contact).add_peer(&address).unwrap();
}

#[given(regex = r"^(\w+) has no direct address$")]
#[then(regex = r"^(\w+) has no direct address$")]
fn no_direct_address(world: &mut Paths, name: String) {
    assert!(
        world.endpoint(&name).addr().direct.is_empty(),
        "{name} has a direct address"
    );
}

#[given(regex = r"^(\w+) names the relay$")]
#[then(regex = r"^(\w+) names the relay$")]
fn names_relay(world: &mut Paths, name: String) {
    assert_eq!(
        world.endpoint(&name).addr().relays.len(),
        1,
        "{name} does not name one relay"
    );
}

#[given(regex = r"^(\w+) has no relay address$")]
#[then(regex = r"^(\w+) has no relay address$")]
fn no_relay_address(world: &mut Paths, name: String) {
    assert!(
        world.endpoint(&name).addr().relays.is_empty(),
        "{name} has a relay address"
    );
}

#[when(regex = r#"^(\w+) sends "([^"]*)" to (\w+)$"#)]
async fn send_text(world: &mut Paths, from: String, text: String, to: String) {
    world.send_bytes(&from, &to, text.as_bytes()).await;
    world.expect_send_ok();
}

#[when(regex = r"^(\w+) sends several distinct datagrams to (\w+)$")]
async fn send_several(world: &mut Paths, from: String, to: String) {
    // Twenty payloads match the native direct-path test. Delivery is
    // unordered, so the receiver compares the set, not the order.
    for n in 0..20u8 {
        world.send_bytes(&from, &to, &[n]).await;
        world.expect_send_ok();
    }
}

#[when(regex = r"^(\w+) sends a datagram of the largest size to (\w+)$")]
async fn send_largest(world: &mut Paths, from: String, to: String) {
    let bytes = vec![7u8; MAX_DATAGRAM_BYTES];
    world.send_bytes(&from, &to, &bytes).await;
    world.expect_send_ok();
}

#[when(regex = r"^(\w+) sends a datagram of one byte more than the largest size to (\w+)$")]
async fn send_too_large(world: &mut Paths, from: String, to: String) {
    let bytes = vec![0u8; MAX_DATAGRAM_BYTES + 1];
    world.send_bytes(&from, &to, &bytes).await;
}

#[then(regex = r#"^(\w+) receives "([^"]*)" from (\w+) until the deadline$"#)]
async fn receive_text(world: &mut Paths, to: String, text: String, from: String) {
    let datagram = world.recv_one(&to).await;
    assert_eq!(datagram.from, world.endpoint(&from).peer_id());
    assert_eq!(datagram.bytes.as_ref(), text.as_bytes());
    world.received.push(datagram);
}

#[then(regex = r"^(\w+) receives those datagrams from (\w+) until the deadline$")]
async fn receive_those(world: &mut Paths, to: String, from: String) {
    let expected_from = world.endpoint(&from).peer_id();
    let mut got = Vec::new();
    for _ in 0..world.sent.len() {
        let datagram = world.recv_one(&to).await;
        assert_eq!(datagram.from, expected_from);
        got.push(datagram.bytes.to_vec());
        world.received.push(datagram);
    }
    let mut expected = world.sent.clone();
    got.sort();
    expected.sort();
    assert_eq!(got, expected);
}

#[then(regex = r"^(\w+) receives that datagram from (\w+) until the deadline$")]
async fn receive_that(world: &mut Paths, to: String, from: String) {
    let expected = world.sent.last().expect("a datagram was sent").clone();
    let datagram = world.recv_one(&to).await;
    assert_eq!(datagram.from, world.endpoint(&from).peer_id());
    assert_eq!(datagram.bytes.as_ref(), expected.as_slice());
    world.received.push(datagram);
}

#[then(regex = r"^(\w+) is connected to (\w+)$")]
fn connected(world: &mut Paths, local: String, remote: String) {
    assert_eq!(
        world.endpoint(&local).connected(),
        [world.endpoint(&remote).peer_id()]
    );
}

#[then(regex = r"^the connection of (\w+) and of (\w+) uses X25519MLKEM768$")]
fn hybrid(world: &mut Paths, left: String, right: String) {
    let left_id = world.endpoint(&left).peer_id();
    let right_id = world.endpoint(&right).peer_id();
    for (local, remote) in [(&left, &right_id), (&right, &left_id)] {
        assert_eq!(
            hybrid_group(world.endpoint(local), remote).as_deref(),
            Some("X25519MLKEM768")
        );
    }
}

#[then("the send is refused as too large")]
fn too_large(world: &mut Paths) {
    assert!(matches!(world.last_send, Some(Err(Error::TooLarge))));
}

#[tokio::test(flavor = "multi_thread")]
async fn scenarios() {
    cucumber::Features::<Paths>::new("AIRC_NET_SCENARIO", FEATURES)
        .after(|world, _| {
            Box::pin(async move {
                for endpoint in world.endpoints.values() {
                    tokio::time::timeout(WAIT, endpoint.close())
                        .await
                        .expect("close the endpoint");
                }
            })
        })
        .run()
        .await;
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Paths, FEATURES);
