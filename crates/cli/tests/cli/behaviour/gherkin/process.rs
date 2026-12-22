//! Shared process steps: run `airc`, check streams and status, remember fields.

use super::Scenario;
use crate::common::{Party, WAIT, parse_answer};
use cucumber::{given, then, when};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Parties, remembered tokens, and the last command of a process scenario.
#[derive(Default)]
pub(super) struct State {
    pub(super) parties: BTreeMap<String, Party>,
    remembered: BTreeMap<String, String>,
    last: Option<CommandRun>,
}

struct CommandRun {
    actor: String,
    args: Vec<String>,
    stdout: String,
    stderr: String,
    exit: i32,
    value: Value,
}

impl State {
    pub(super) fn stop(&mut self) {
        for party in self.parties.values_mut() {
            if party.daemon_running() {
                party.stop();
            }
        }
    }

    fn party(&self, name: &str) -> &Party {
        self.parties
            .get(name)
            .unwrap_or_else(|| panic!("unknown participant {name}"))
    }

    fn resolve(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let end = after
                .find('}')
                .unwrap_or_else(|| panic!("unclosed remembered name in {text:?}"));
            let name = &after[..end];
            let value = self
                .remembered
                .get(name)
                .unwrap_or_else(|| panic!("no remembered value {name}"));
            out.push_str(value);
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }

    fn last(&self) -> &CommandRun {
        self.last.as_ref().expect("run a command first")
    }

    fn remember(&mut self, name: String, value: String) {
        assert!(
            self.remembered.insert(name.clone(), value).is_none(),
            "remembered name {name} is already used"
        );
    }
}

/// Splits a command line on whitespace, keeping a double-quoted span as one
/// argument. A remembered `{name}` is replaced after the split.
fn split_command(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    assert!(!quoted, "unclosed quote in {line:?}");
    if !current.is_empty() {
        args.push(current);
    }
    args
}

fn json_answer(party: &Party, args: &[String]) -> CommandRun {
    let mut all = vec!["--json".to_owned()];
    all.extend(args.iter().cloned());
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    let output = party.run(&refs);
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    let (value, exit) = parse_answer(&output);
    CommandRun {
        actor: String::new(),
        args: args.to_vec(),
        stdout,
        stderr,
        exit,
        value,
    }
}

#[given(regex = r"^(\w+) starts a daemon$")]
fn start_one(s: &mut Scenario, name: String) {
    assert!(
        s.process.parties.is_empty(),
        "start daemons once per scenario"
    );
    let mut party = Party::new(&name);
    party.start();
    s.process.parties.insert(name, party);
}

#[given(regex = r"^(\w+) and (\w+) start daemons$")]
fn start_two(s: &mut Scenario, first: String, second: String) {
    assert_ne!(first, second);
    assert!(
        s.process.parties.is_empty(),
        "start daemons once per scenario"
    );
    for name in [first, second] {
        let mut party = Party::new(&name);
        party.start();
        s.process.parties.insert(name, party);
    }
}

#[when(regex = r"^(\w+) runs (.+)$")]
fn run_command(s: &mut Scenario, actor: String, line: String) {
    let resolved = s.process.resolve(&line);
    let args = split_command(&resolved);
    assert!(!args.is_empty(), "a command has at least one argument");
    let mut run = json_answer(s.process.party(&actor), &args);
    run.actor = actor;
    s.process.last = Some(run);
}

/// Exit status 0, `ok: true`, one JSON line, and empty standard error.
#[then("the command succeeds")]
fn command_succeeds(s: &mut Scenario) {
    let last = s.process.last();
    assert_eq!(
        last.stdout.lines().count(),
        1,
        "{} {:?}: one JSON line, got {:?}",
        last.actor,
        last.args,
        last.stdout
    );
    assert!(
        last.stderr.is_empty(),
        "{} {:?}: stderr is empty, got {:?}",
        last.actor,
        last.args,
        last.stderr
    );
    assert_eq!(
        (last.exit, &last.value["ok"]),
        (0, &Value::Bool(true)),
        "{} {:?}: {last_value}",
        last.actor,
        last.args,
        last_value = last.value
    );
}

/// The error code, the exit status, a message, and the `retryable` flag.
#[then(regex = r#"^the command fails with "([^"]+)" and exit status ([0-9]+)$"#)]
fn command_fails(s: &mut Scenario, code: String, status: i32) {
    let last = s.process.last();
    assert_eq!(
        last.stdout.lines().count(),
        1,
        "{} {:?}: one JSON line, got {:?}",
        last.actor,
        last.args,
        last.stdout
    );
    assert!(
        last.stderr.is_empty(),
        "{} {:?}: stderr is empty, got {:?}",
        last.actor,
        last.args,
        last.stderr
    );
    assert_eq!(
        last.value["ok"],
        Value::Bool(false),
        "{} {:?}: {value}",
        last.actor,
        last.args,
        value = last.value
    );
    assert_eq!(
        last.value["error"]["code"].as_str(),
        Some(code.as_str()),
        "{} {:?}: {value}",
        last.actor,
        last.args,
        value = last.value
    );
    assert_eq!(
        last.exit,
        status,
        "{} {:?}: {value}",
        last.actor,
        last.args,
        value = last.value
    );
    assert!(
        last.value["error"]["message"].is_string(),
        "{} {:?}: error message: {value}",
        last.actor,
        last.args,
        value = last.value
    );
    assert!(
        last.value["error"]["retryable"].is_boolean(),
        "{} {:?}: retryable flag: {value}",
        last.actor,
        last.args,
        value = last.value
    );
}

#[then(regex = r#"^(\w+) remembers the result field "([^"]+)" as "([^"]+)"$"#)]
fn remember_field(s: &mut Scenario, actor: String, field: String, name: String) {
    let last = s.process.last();
    assert_eq!(last.actor, actor, "remember a field of the last actor");
    assert_eq!(
        (last.exit, &last.value["ok"]),
        (0, &Value::Bool(true)),
        "{} {:?}: {value}",
        last.actor,
        last.args,
        value = last.value
    );
    let value = last.value["result"][&field]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "{} result has no string field {field}: {}",
                actor, last.value
            )
        })
        .to_owned();
    s.process.remember(name, value);
}

/// The result field as text: a string as it is, another value as JSON.
#[then(regex = r#"^the result field "([^"]+)" is "([^"]+)"$"#)]
fn result_field(s: &mut Scenario, field: String, expected: String) {
    let expected = s.process.resolve(&expected);
    let last = s.process.last();
    let value = &last.value["result"][&field];
    let actual = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    assert_eq!(
        actual, expected,
        "{} {:?}: result field {field}",
        last.actor, last.args
    );
}

#[then(regex = r#"^(\w+) remembers the time of the entry (\S+) in (\S+) as "([^"]+)"$"#)]
fn remember_time(s: &mut Scenario, actor: String, entry: String, channel: String, name: String) {
    let entry = s.process.resolve(&entry);
    let channel = channel_token(&s.process, &channel);
    let read = s.process.party(&actor).json(&["message", "read", &channel]);
    let time = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == entry.as_str())
        .unwrap_or_else(|| panic!("{actor} does not read {entry}: {read}"))["timestamp_ms"]
        .as_u64()
        .unwrap();
    s.process.remember(name, time.to_string());
}

fn channel_token(state: &State, channel: &str) -> String {
    state.resolve(channel)
}

fn history_texts(party: &Party, channel: &str) -> Vec<String> {
    let result = party.json(&[
        "message", "read", channel, "--after", "0", "--limit", "1000",
    ]);
    result["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["text"].as_str().map(str::to_owned))
        .collect()
}

fn is_member(party: &Party, channel: &str) -> bool {
    party.json(&["channel", "list"])["channels"]
        .as_array()
        .is_some_and(|channels| {
            channels
                .iter()
                .any(|row| row["channel"] == channel && row["member"] == true)
        })
}

fn listed_as(party: &Party, channel: &str, identity: &str, role: &str) -> bool {
    party.json(&["channel", "members", channel])["members"]
        .as_array()
        .is_some_and(|members| {
            members
                .iter()
                .any(|member| member["identity"] == identity && member["role"] == role)
        })
}

fn wait_until(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn parse_limit(seconds: u64) -> Duration {
    let limit = Duration::from_secs(seconds);
    assert!(
        limit <= WAIT,
        "a wait names a limit of at most {} seconds",
        WAIT.as_secs()
    );
    limit
}

#[then(regex = r"^within ([0-9]+) seconds (\w+) is a member of (\S+)$")]
fn member_within(s: &mut Scenario, seconds: u64, actor: String, channel: String) {
    let channel = channel_token(&s.process, &channel);
    let party = s.process.party(&actor);
    wait_until(
        parse_limit(seconds),
        &format!("{actor} did not become a member of {channel}"),
        || is_member(party, &channel),
    );
}

#[then(regex = r#"^within ([0-9]+) seconds (\w+) reads "([^"]+)" in (\S+)$"#)]
fn reads_within(s: &mut Scenario, seconds: u64, actor: String, text: String, channel: String) {
    let channel = channel_token(&s.process, &channel);
    let party = s.process.party(&actor);
    wait_until(
        parse_limit(seconds),
        &format!("{actor} did not read {text:?} in {channel}"),
        || {
            history_texts(party, &channel)
                .iter()
                .any(|item| item == &text)
        },
    );
}

#[then(regex = r#"^(\w+) does not read "([^"]+)" in (\S+)$"#)]
fn does_not_read(s: &mut Scenario, actor: String, text: String, channel: String) {
    let channel = channel_token(&s.process, &channel);
    let texts = history_texts(s.process.party(&actor), &channel);
    assert!(
        !texts.iter().any(|item| item == &text),
        "{actor} reads {text:?} in {channel}: {texts:?}"
    );
}

#[then(regex = r"^within ([0-9]+) seconds (\w+) lists (\S+) as a (\w+) of (\S+)$")]
fn lists_role_within(
    s: &mut Scenario,
    seconds: u64,
    actor: String,
    identity: String,
    role: String,
    channel: String,
) {
    let identity = s.process.resolve(&identity);
    let channel = channel_token(&s.process, &channel);
    let party = s.process.party(&actor);
    wait_until(
        parse_limit(seconds),
        &format!("{actor} did not list {identity} as a {role} of {channel}"),
        || listed_as(party, &channel, &identity, &role),
    );
}
