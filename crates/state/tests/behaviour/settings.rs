//! Daemon settings, as they move between the file and a live configuration.

use std::fs;
use std::io;
use std::path::PathBuf;

use airc_net::Relays;
use airc_state::settings::{Daemon, RelayFlags, SettingsFile as _, Value, is_relay_url};
use airc_state::{Error, Paths};
use cucumber::arguments::rows;
use cucumber::gherkin::Step;
use cucumber::{World, given, then, when};

#[derive(Debug, World)]
#[world(init = Self::new)]
struct Settings {
    paths: Paths,
    values: Daemon,
    original: Option<String>,
    outcome: Option<Result<(), Error>>,
    _directory: tempfile::TempDir,
}

/// Use an independent baseline when comparing all the settings that read back.
fn defaults() -> Daemon {
    Daemon {
        version: 3,
        relays: Relays::Public,
        direct: true,
        share_known_peers: false,
        discover_lan: false,
        dns_discovery: None,
        advertise_name: false,
        peer_retry_max_secs: 60,
    }
}

impl Settings {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        Self {
            paths: Paths::at(directory.path().join("settings")),
            values: defaults(),
            original: None,
            outcome: None,
            _directory: directory,
        }
    }

    fn install(&mut self, document: String) {
        fs::create_dir_all(&self.paths.dir).unwrap();
        fs::write(self.paths.settings(), &document).unwrap();
        self.original = Some(document);
    }

    fn finish_previous_operation(&mut self) {
        if let Some(outcome) = self.outcome.take() {
            outcome.unwrap();
        }
    }

    fn assert_success(&self) {
        self.outcome
            .as_ref()
            .expect("the operation ran")
            .as_ref()
            .unwrap();
    }
}

fn list(value: &str) -> Vec<String> {
    serde_json::from_str(value).expect("a JSON list of strings")
}

fn setting(values: &mut Daemon, key: &str, value: &str) {
    match key {
        "relays" => {
            values.relays = match value {
                "public" => Relays::Public,
                "none" => Relays::Disabled,
                urls => Relays::Custom(list(urls)),
            };
        }
        "direct" => values.direct = value.parse().unwrap(),
        "share_known_peers" => values.share_known_peers = value.parse().unwrap(),
        "discover_lan" => values.discover_lan = value.parse().unwrap(),
        "dns_discovery" => {
            values.dns_discovery = (value != "null").then(|| value.to_owned());
        }
        "advertise_name" => values.advertise_name = value.parse().unwrap(),
        "peer_retry_max_secs" => values.peer_retry_max_secs = value.parse().unwrap(),
        _ => panic!("unknown daemon setting: {key}"),
    }
}

fn document_text(step: &Step) -> String {
    let text = step.docstring.as_ref().unwrap().trim_matches('\n');
    if text.is_empty() {
        String::new()
    } else {
        format!("{text}\n")
    }
}

#[given("the daemon settings file contains:")]
fn settings_document(s: &mut Settings, #[step] step: &Step) {
    s.install(document_text(step));
}

#[given("the settings file uses CRLF line endings")]
fn crlf(s: &mut Settings) {
    let document = s.original.as_ref().unwrap().replace('\n', "\r\n");
    s.install(document);
}

#[given("the operator sets these daemon settings:")]
#[when("the operator sets these daemon settings:")]
fn set_settings(s: &mut Settings, #[step] step: &Step) {
    for [key, value] in rows(step, ["option", "value"]) {
        setting(&mut s.values, key, value);
    }
}

#[when(regex = r"^the operator (reads|opens|saves) the daemon settings$")]
fn handle_settings(s: &mut Settings, action: String) {
    s.finish_previous_operation();
    s.outcome = Some(match action.as_str() {
        "reads" => Daemon::load(&s.paths).map(|values| s.values = values),
        "opens" => Daemon::open(&s.paths).map(|values| s.values = values),
        "saves" => s.values.save(&s.paths),
        _ => unreachable!("the action is constrained by the matcher"),
    });
}

#[when("the operator saves direct-only daemon settings")]
fn direct_only(s: &mut Settings) {
    s.finish_previous_operation();
    s.outcome = Some(Daemon::save_direct_only(&s.paths).map(|values| s.values = values));
}

#[then("the daemon settings have their default values")]
fn default_values(s: &mut Settings) {
    s.assert_success();
    assert_eq!(s.values, defaults());
}

#[then("the daemon settings are:")]
fn settings_values(s: &mut Settings, #[step] step: &Step) {
    s.assert_success();
    let mut expected = defaults();
    for [key, value] in rows(step, ["option", "value"]) {
        setting(&mut expected, key, value);
    }
    assert_eq!(s.values, expected);
}

#[then("the settings directory stays absent")]
fn no_settings_directory(s: &mut Settings) {
    assert_eq!(
        fs::symlink_metadata(&s.paths.dir).unwrap_err().kind(),
        io::ErrorKind::NotFound,
    );
}

#[then("the daemon reports these unusual relay addresses:")]
fn unusual_relays(s: &mut Settings, #[step] step: &Step) {
    s.assert_success();
    let expected: Vec<_> = rows(step, ["address"])
        .map(|[address]| address.as_str())
        .collect();
    assert_eq!(s.values.unusual_relays().collect::<Vec<_>>(), expected);
}

#[then(regex = r#"^the settings refusal (is|contains|starts with) "([^"]+)"$"#)]
fn settings_refusal(s: &mut Settings, predicate: String, expected: String) {
    let error = s.outcome.take().unwrap().unwrap_err();
    let Error::Settings { path, reason } = error else {
        panic!("expected a settings error, got {error:?}");
    };
    assert_eq!(path, s.paths.settings());
    let matches = match predicate.as_str() {
        "is" => reason == expected,
        "contains" => reason.contains(&expected),
        "starts with" => reason.starts_with(&expected),
        _ => unreachable!("the predicate is constrained by the matcher"),
    };
    assert!(matches, "expected {predicate} {expected:?}, got {reason:?}");
}

#[then("the saved settings document contains:")]
fn stored_settings(s: &mut Settings, #[step] step: &Step) {
    s.assert_success();
    let text = fs::read_to_string(s.paths.settings()).unwrap();
    let actual: Value = serde_yaml_ng::from_str(&text).unwrap();
    for [key, value] in rows(step, ["option", "value"]) {
        let expected: Value = serde_yaml_ng::from_str(value).unwrap();
        assert_eq!(actual.get(key), Some(&expected), "stored option {key}");
    }
}

#[then("the saved settings document starts with:")]
fn settings_prefix(s: &mut Settings, #[step] step: &Step) {
    s.assert_success();
    let text = fs::read_to_string(s.paths.settings()).unwrap();
    let prefix = document_text(step);
    assert!(
        text.starts_with(&prefix),
        "prefix {prefix:?}, file {text:?}"
    );
}

#[then("the settings document keeps its original bytes")]
fn unchanged_settings(s: &mut Settings) {
    assert_eq!(
        fs::read(s.paths.settings()).unwrap(),
        s.original.as_ref().unwrap().as_bytes(),
    );
}

#[then("the original settings document is the only file in the directory")]
fn only_original_settings(s: &mut Settings) {
    unchanged_settings(s);
    assert_eq!(fs::read_dir(&s.paths.dir).unwrap().count(), 1);
}

fn backup_path(s: &Settings, version: u32) -> PathBuf {
    let mut name = s.paths.settings().into_os_string();
    name.push(format!(".v{version}"));
    name.into()
}

#[then(expr = "the backup for version {int} contains the original settings document")]
fn settings_backup(s: &mut Settings, version: u32) {
    assert_eq!(
        fs::read(backup_path(s, version)).unwrap(),
        s.original.as_ref().unwrap().as_bytes(),
    );
}

#[then(expr = "there is no settings backup for version {int}")]
fn no_settings_backup(s: &mut Settings, version: u32) {
    assert_eq!(
        fs::symlink_metadata(backup_path(s, version))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound,
    );
}

#[then(expr = "the daemon refuses version {int} and reports that it supports version {int}")]
fn newer_version(s: &mut Settings, newer: u32, current: u32) {
    let error = s.outcome.take().unwrap().unwrap_err();
    assert!(
        matches!(error, Error::NewerVersion { ref path, found, supported }
            if *path == s.paths.settings() && found == newer && supported == current),
        "{error:?}"
    );
}

#[when("the operator applies these relay flags:")]
fn relay_flags(s: &mut Settings, #[step] step: &Step) {
    let mut flags = RelayFlags::default();
    for [name, value] in rows(step, ["flag", "value"]) {
        match name.as_str() {
            "relay" => flags.relay = list(value),
            "no_relay" => flags.no_relay = value.parse().unwrap(),
            "relay_only" => flags.relay_only = value.parse().unwrap(),
            _ => panic!("unknown relay flag: {name}"),
        }
    }
    s.values.apply_relay_flags(flags);
    s.outcome = Some(Ok(()));
}

#[then(regex = r#"^"([^"]+)" is (valid|invalid) as a relay URL$"#)]
fn relay_url(_: &mut Settings, url: String, validity: String) {
    assert_eq!(is_relay_url(&url), validity == "valid", "{url:?}");
}

#[test]
fn scenarios() {
    cucumber::Features::<Settings>::new("AIRC_STATE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/settings");
cucumber::step_usage_test!(Settings, FEATURES);
