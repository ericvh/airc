//! Format and route examples at the daemon's owner contact reader.

use std::{fmt, fs};

use airc_crypto::{Digest, SeededEntropy, Suite, SuiteId, suites::Hybrid};
use airc_proto::owner::OwnerRecordId;
use cucumber::{World, gherkin::Step, given, then, when};
use serde_json::{Value, json};

use super::*;

/// The Ed25519 base point, a valid transport endpoint key.
const ENDPOINT: &str = "5866666666666666666666666666666666666666666666666666666666666666";

#[derive(World)]
#[world(init = Self::new)]
struct Configuration {
    paths: state::Paths,
    owner: OwnerId,
    endpoint: PeerAddr,
    pin: PublicKey,
    original: Vec<u8>,
    result: Option<Result<Option<Pairings>, state::Error>>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Configuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Configuration")
            .field("path", &self.path())
            .finish_non_exhaustive()
    }
}

impl Configuration {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let (_, pin) = Hybrid
            .sig_keygen(&mut SeededEntropy::new(b"configured endpoint"))
            .unwrap();
        Self {
            paths: state::Paths::at(directory.path()),
            owner: OwnerId(OwnerRecordId(Digest::new(SuiteId(1), vec![1; 32]))),
            endpoint: PeerAddr {
                peer: PeerId(text::unhex(ENDPOINT).unwrap()),
                relays: Vec::new(),
                direct: vec!["127.0.0.1:4433".parse().unwrap()],
            },
            pin,
            original: Vec::new(),
            result: None,
            _directory: directory,
        }
    }

    fn path(&self) -> PathBuf {
        self.paths.dir.join("owner-contacts.yaml")
    }

    fn write(&mut self, bytes: &[u8]) {
        fs::write(self.path(), bytes).unwrap();
        self.original = bytes.to_vec();
    }

    fn add_route(&mut self, list: &str, route: Value) {
        let mut document: Value = serde_json::from_slice(&self.original).unwrap();
        document["owners"][0][list]
            .as_array_mut()
            .unwrap()
            .push(route);
        self.write(document.to_string().as_bytes());
    }

    fn pairings(&self) -> &Pairings {
        self.result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
    }

    fn refusal(&mut self) -> state::Error {
        self.result
            .take()
            .unwrap()
            .err()
            .expect("the owner contact file was refused")
    }
}

#[given(regex = r"^a version (\d+) owner contact file$")]
fn versioned(s: &mut Configuration, version: u32) {
    let document = json!({
        "version": version,
        "owners": [{"id": text::owner(&s.owner), "watch": [], "share": []}],
    });
    s.write(document.to_string().as_bytes());
}

#[given("owner-contacts.yaml contains")]
fn document(s: &mut Configuration, step: &Step) {
    s.write(
        step.docstring
            .as_deref()
            .expect("include the configuration")
            .as_bytes(),
    );
}

#[given(regex = r"^its (watch|share) list contains a bare address$")]
fn bare_address(s: &mut Configuration, list: String) {
    s.add_route(&list, json!(text::peer_addr(&s.endpoint)));
}

#[given(regex = r"^its (watch|share) list contains an address mapping (with|without) a pin$")]
fn address_mapping(s: &mut Configuration, list: String, pin: String) {
    let addr = text::peer_addr(&s.endpoint);
    let mut route = json!({"addr": addr});
    if pin == "with" {
        route["peer_auth"] = json!(text::peer_auth_key(&s.pin));
    }
    s.add_route(&list, route);
}

#[given(regex = r"^its (watch|share) list contains this route$")]
fn route_document(s: &mut Configuration, list: String, #[step] step: &Step) {
    let document = step.docstring.as_deref().expect("include one JSON route");
    let route =
        serde_json::from_str(&document.replace("{{address}}", &text::peer_addr(&s.endpoint)))
            .unwrap();
    s.add_route(&list, route);
}

#[when("the daemon reads the owner contact file")]
fn read(s: &mut Configuration) {
    s.result = Some(Pairings::load(&s.paths).map(Some));
}

#[when("the daemon checks the owner contact file")]
fn check(s: &mut Configuration) {
    s.result = Some(check_owner_contacts(&s.paths).map(|()| None));
}

#[then(regex = r"^it reads (\d+) (watch|share) routes? for the configured owner$")]
fn routes(s: &mut Configuration, expected: usize, list: String) {
    let [owner] = s.pairings().owners.as_slice() else {
        panic!("expected one configured owner");
    };
    assert_eq!(owner.id, s.owner);
    let (routes, unused) = match list.as_str() {
        "watch" => (&owner.watch, &owner.share),
        "share" => (&owner.share, &owner.watch),
        _ => unreachable!("route list matched the step"),
    };
    assert_eq!(routes.len(), expected);
    assert!(unused.is_empty());
    for route in routes {
        assert_eq!(route.addr, s.endpoint);
    }
}

#[then("the route supplies no peer authentication pin")]
fn no_pin(s: &mut Configuration) {
    assert!(s.pairings().peer_auth_pins().is_empty());
}

#[then("the daemon reads exactly the mapped endpoint's peer authentication pin")]
fn endpoint_pin(s: &mut Configuration) {
    assert_eq!(
        s.pairings().peer_auth_pins(),
        [(s.endpoint.peer.clone(), s.pin.clone())]
    );
}

#[then("it refuses the file because an address mapping requires version 2")]
fn old_mapping(s: &mut Configuration) {
    let error = s.refusal();
    assert!(
        matches!(&error, state::Error::Settings { path, reason }
            if path == &s.path() && reason == "owner entry 1: a route with 'addr' and 'peer_auth' needs 'version: 2'"),
        "{error}"
    );
}

#[then(regex = r#"^it reports a settings error containing "([^"]+)"$"#)]
fn settings_error(s: &mut Configuration, expected: String) {
    let error = s.refusal();
    assert!(
        matches!(&error, state::Error::Settings { path, reason }
            if path == &s.path() && reason.contains(&expected)),
        "{error}"
    );
}

#[then(regex = r"^it reports version (\d+) as newer than this build$")]
fn newer(s: &mut Configuration, version: u32) {
    let error = s.refusal();
    assert!(
        matches!(&error, state::Error::NewerVersion { path, found, supported }
            if path == &s.path() && *found == version && *supported == VERSION),
        "{error}"
    );
}

#[then("the owner contact file stays byte for byte unchanged")]
fn original(s: &mut Configuration) {
    assert_eq!(fs::read(s.path()).unwrap(), s.original);
}

#[test]
fn scenarios() {
    cucumber::Features::<Configuration>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/owner-contacts/configuration.feature"
);
cucumber::step_usage_test!(Configuration, FEATURES);
