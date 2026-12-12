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

#[given(
    regex = r"^its (watch|share) list contains (a bare address|an address mapping with(?:out)? a pin|this route)$"
)]
fn address(s: &mut Configuration, list: String, form: String, #[step] step: &Step) {
    let addr = text::peer_addr(&s.endpoint);
    let route = match form.as_str() {
        "a bare address" => json!(addr),
        "an address mapping with a pin" => {
            json!({"addr": addr, "peer_auth": text::peer_auth_key(&s.pin)})
        }
        "an address mapping without a pin" => json!({"addr": addr}),
        _ => {
            let document = step.docstring.as_deref().expect("include one JSON route");
            serde_json::from_str(&document.replace("{{address}}", &addr)).unwrap()
        }
    };
    s.add_route(&list, route);
}

#[when(regex = r"^the daemon (reads|checks) the owner contact file$")]
fn read(s: &mut Configuration, operation: String) {
    s.result = Some(if operation == "reads" {
        Pairings::load(&s.paths).map(Some)
    } else {
        check_owner_contacts(&s.paths).map(|()| None)
    });
}

#[then(
    regex = r"^it reads (\d+) (watch|share) routes? for the configured owner with (no pin|only the mapped endpoint's pin)$"
)]
fn routes(s: &mut Configuration, expected: usize, list: String, pin: String) {
    let Some(Ok(Some(pairings))) = &s.result else {
        panic!("expected a loaded owner contact file")
    };
    let [owner] = pairings.owners.as_slice() else {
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
    let pins = pairings.peer_auth_pins();
    if pin == "no pin" {
        assert!(pins.is_empty());
    } else {
        assert_eq!(pins, [(s.endpoint.peer.clone(), s.pin.clone())]);
    }
}

#[then(regex = r#"^it reports a settings error (containing|equal to) "([^"]+)"$"#)]
fn settings_error(s: &mut Configuration, comparison: String, expected: String) {
    let error = s.refusal();
    let state::Error::Settings { path, reason } = error else {
        panic!("{error}")
    };
    assert_eq!(path, s.path());
    if comparison == "equal to" {
        assert_eq!(reason, expected);
    } else {
        assert!(
            reason.contains(&expected),
            "expected {expected:?} in {reason:?}"
        );
    }
}

#[then("the daemon reports the newer file version and the highest supported version")]
fn newer(s: &mut Configuration) {
    state::assert_newer(s.refusal(), s.path(), 3, VERSION);
}

#[then("the original file stays byte for byte unchanged")]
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
