//! Bindings for `airc mailbox status`, the key files, and the status file.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use airc_api::text::peer_addr;
use airc_net::{PeerAddr, PeerId};
use cucumber::arguments::rows;
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use serde_json::Value;

use super::super::super::super::mailbox::Mailbox;
use super::{Delivery, Scenario};
use crate::common::{parse_answer, peer_entry, succeeded, text};

/// What the operator's commands returned, and the files the scenario changed.
#[derive(Default)]
pub(super) struct Observed {
    /// The first status that succeeded.
    reported: Option<Value>,
    /// The answer and exit status of the last command.
    last: Option<(Value, i32)>,
    /// The bytes that the scenario wrote to a file of the directory.
    planted: BTreeMap<PathBuf, Vec<u8>>,
}

impl Observed {
    fn reported(&self, field: &str) -> &str {
        self.reported.as_ref().expect("run mailbox status first")[field]
            .as_str()
            .unwrap()
    }
}

/// A route to an endpoint that does not run.
pub(super) fn absent_mailbox_address() -> String {
    let endpoint = text(&Mailbox::new().status(), "endpoint");
    let id = (0..endpoint.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&endpoint[at..at + 2], 16).unwrap())
        .collect::<Vec<_>>();
    peer_addr(&PeerAddr {
        peer: PeerId(id),
        relays: Vec::new(),
        direct: Vec::new(),
    })
}

impl Delivery {
    fn file(&self, name: &str) -> PathBuf {
        self.mailbox.state_path().join(match name {
            "endpoint key file" => "endpoint.key",
            "peer authentication key file" => "peer-auth.key",
            "status file" => "mailbox-status.json",
            _ => panic!("unknown mailbox file {name:?}"),
        })
    }

    fn plant(&mut self, name: &str, bytes: Vec<u8>) {
        let path = self.file(name);
        fs::write(&path, &bytes).unwrap();
        self.status.planted.insert(path, bytes);
    }

    fn mailbox_command(&mut self, args: &[&str]) {
        let output = self.mailbox.run(&[&["--json"], args].concat());
        self.status.last = Some(parse_answer(&output));
    }

    fn last_status(&self) -> Value {
        let last = self
            .status
            .last
            .clone()
            .expect("run a mailbox command first");
        succeeded(last, "mailbox status")
    }
}

#[given("an empty mailbox state directory")]
fn empty_directory(s: &mut Scenario) {
    assert!(s.mailbox.is_none());
    let delivery = Delivery::new();
    assert_eq!(
        fs::read_dir(delivery.mailbox.state_path()).unwrap().count(),
        0
    );
    s.mailbox = Some(delivery);
}

#[given("a mailbox state directory with its keys")]
fn directory_with_keys(s: &mut Scenario) {
    empty_directory(s);
    s.delivery().mailbox.status();
}

#[given(
    regex = r"^the (endpoint key file|peer authentication key file) has format version ([0-9]+)$"
)]
fn set_version(s: &mut Scenario, file: String, version: u8) {
    let delivery = s.delivery();
    let mut bytes = fs::read(delivery.file(&file)).unwrap();
    assert_ne!(bytes[0], version, "{file} already has this version");
    bytes[0] = version;
    delivery.plant(&file, bytes);
}

#[then(
    regex = r"^the (endpoint key file|peer authentication key file) has format version ([0-9]+)$"
)]
fn check_version(s: &mut Scenario, file: String, version: u8) {
    let bytes = fs::read(s.delivery().file(&file)).unwrap();
    assert_eq!(bytes[0], version, "format version of the {file}");
}

#[given(
    regex = r"^the key in the (endpoint key file|peer authentication key file) has ([0-9]+) bytes$"
)]
fn cut_key(s: &mut Scenario, file: String, length: usize) {
    let delivery = s.delivery();
    let mut bytes = fs::read(delivery.file(&file)).unwrap();
    // The version byte comes before the key.
    assert!(bytes.len() > length + 1, "{file} is already this short");
    bytes.truncate(length + 1);
    delivery.plant(&file, bytes);
}

#[given(regex = r"^the status file holds (.+)$")]
fn write_status(s: &mut Scenario, contents: String) {
    s.delivery().plant("status file", contents.into_bytes());
}

#[given("the operator runs mailbox status")]
#[when(regex = r"^the operator runs mailbox status(?: again)?$")]
fn run_status(s: &mut Scenario) {
    let delivery = s.mailbox.get_or_insert_with(Delivery::new);
    delivery.mailbox_command(&["mailbox", "status"]);
    let (value, exit) = delivery.status.last.as_ref().unwrap();
    if *exit == 0 {
        let result = value["result"].clone();
        delivery.status.reported.get_or_insert(result);
    }
}

/// Runs the mailbox with a sponsor that does not answer. The binding expects
/// the command to end; a mailbox that starts exceeds the command's limit.
#[when("the operator starts the mailbox")]
fn start_directly(s: &mut Scenario) {
    let sponsor = absent_mailbox_address();
    s.delivery()
        .mailbox_command(&["mailbox", "run", "--no-relay", "--peer", &sponsor]);
}

#[then(regex = r"^the status reports a peer authentication key of suite ([0-9a-f]{4})$")]
fn key_suite(s: &mut Scenario, suite: String) {
    let key = text(&s.delivery().last_status(), "peer_auth_key");
    assert!(key.starts_with(&format!("{suite}:")), "{key}");
}

#[then("the status reports the same endpoint and peer authentication key")]
fn same_keys(s: &mut Scenario) {
    let delivery = s.delivery();
    let last = delivery.last_status();
    for field in ["endpoint", "peer_auth_key"] {
        assert_eq!(last[field], delivery.status.reported(field), "{field}");
    }
}

#[then("the status reports these values:")]
fn status_values(s: &mut Scenario, step: &Step) {
    let status = s.delivery().last_status();
    for [field, value] in rows(step, ["Field", "Value"]) {
        assert_eq!(
            status.get(field).map(Value::to_string).as_ref(),
            Some(value),
            "{field} in {status}"
        );
    }
}

/// `template` with the reported endpoint and key in place of their names.
fn fill(observed: &Observed, template: &str) -> String {
    template
        .replace("{endpoint}", observed.reported("endpoint"))
        .replace("{key}", observed.reported("peer_auth_key"))
}

#[then("the text output of mailbox status is:")]
fn text_output(s: &mut Scenario, step: &Step) {
    let delivery = s.delivery();
    let expected = step.docstring.as_deref().expect("include the output");
    let expected = fill(&delivery.status, expected.trim_start_matches('\n'));
    let actual = delivery.mailbox.status_output(&[]);
    assert_eq!(actual, format!("{}\n", expected.trim_end()));
}

#[then("the plain output of mailbox status has these fields:")]
fn plain_output(s: &mut Scenario, step: &Step) {
    let delivery = s.delivery();
    let expected: Vec<_> = rows(step, ["Value"])
        .map(|[value]| fill(&delivery.status, value))
        .collect();
    let actual = delivery.mailbox.status_output(&["--plain"]);
    assert_eq!(actual, format!("{}\n", expected.join("\t")));
}

/// Exit status 1 and `mailbox_failed`, which no retry can repair.
#[then(regex = r#"^the mailbox command fails with "([^"]+)"$"#)]
fn command_refused(s: &mut Scenario, message: String) {
    let last = s.delivery().status.last.as_ref();
    let (value, exit) = last.expect("run a mailbox command first");
    let error = &value["error"];
    assert_eq!(
        (
            *exit,
            &error["code"],
            &error["message"],
            &error["retryable"]
        ),
        (
            1,
            &Value::from("mailbox_failed"),
            &Value::from(message),
            &Value::from(false)
        ),
        "{value}"
    );
}

#[then(regex = r"^the (endpoint key file|peer authentication key file|status file) is unchanged$")]
fn unchanged(s: &mut Scenario, file: String) {
    let delivery = s.delivery();
    let path = delivery.file(&file);
    let planted = delivery.status.planted.get(&path);
    let planted = planted.unwrap_or_else(|| panic!("change the {file} first"));
    assert!(
        fs::read(&path).unwrap() == *planted,
        "the {file} has other bytes"
    );
}

#[given(regex = r"^(\w+) pins the reported mailbox key$")]
#[when(regex = r"^(\w+) pins the reported mailbox key$")]
fn pin(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    let observed = &delivery.status;
    delivery.party(&name).json(&[
        "peer",
        "pin",
        observed.reported("endpoint"),
        observed.reported("peer_auth_key"),
    ]);
}

/// Checks the ready result of the process and the status of its directory.
#[then("the running mailbox has the reported endpoint and key")]
fn running_keys(s: &mut Scenario) {
    let delivery = s.delivery();
    let status = delivery.mailbox.status();
    assert_eq!(status["running"], true, "{status}");
    for field in ["endpoint", "peer_auth_key"] {
        let reported = delivery.status.reported(field);
        assert_eq!(delivery.ready[field], reported, "{field} when ready");
        assert_eq!(status[field], reported, "{field} in the status");
    }
}

#[then(regex = r"^(\w+) lists the mailbox as authenticated with the reported key$")]
fn authenticated(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    let endpoint = delivery.status.reported("endpoint");
    let peer = peer_entry(delivery.party(&name), endpoint, |peer| {
        peer["peer_auth"] == "authenticated"
    });
    assert_eq!(
        peer["peer_auth_key"],
        delivery.status.reported("peer_auth_key"),
        "{name}'s peer entry"
    );
}
