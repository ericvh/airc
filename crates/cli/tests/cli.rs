//! The `airc` binary, driven as a process: two daemons on the loopback
//! interface without a relay.

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const WAIT: Duration = Duration::from_secs(30);

/// A state directory and, while running, its daemon.
struct Party {
    dir: PathBuf,
    daemon: Option<Child>,
}

impl Party {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("airc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let party = Self { dir, daemon: None };
        let created = party.json(&["init"]);
        assert_eq!(party.error(&["init", "--protect"]).0, "invalid_argument");
        assert!(created["identity"].as_str().unwrap().starts_with("0001:"));
        party
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_airc"));
        command.arg("--state-dir").arg(&self.dir).args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).stdin(Stdio::null()).output().unwrap()
    }

    /// Runs with `--json` and returns the parsed stdout and the exit status.
    fn raw(&self, args: &[&str]) -> (Value, i32) {
        let mut all = vec!["--json"];
        all.extend(args);
        let output = self.run(&all);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.lines().count(), 1, "one JSON object: {stdout:?}");
        assert!(output.stderr.is_empty(), "stderr is empty in JSON mode");
        (
            serde_json::from_str(&stdout).unwrap(),
            output.status.code().unwrap(),
        )
    }

    /// The result of a command that must succeed.
    fn json(&self, args: &[&str]) -> Value {
        let (value, exit) = self.raw(args);
        assert_eq!(
            (exit, &value["ok"]),
            (0, &Value::Bool(true)),
            "{args:?}: {value}"
        );
        value["result"].clone()
    }

    /// The error of a command that must fail.
    fn error(&self, args: &[&str]) -> (String, i32) {
        let (value, exit) = self.raw(args);
        assert_eq!(value["ok"], false, "{args:?}: {value}");
        assert!(value["error"]["message"].is_string() && value["error"]["retryable"].is_boolean());
        (value["error"]["code"].as_str().unwrap().to_owned(), exit)
    }

    fn start(&mut self) {
        let child = self
            .command(&["daemon", "run", "--no-relay"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(child);
        let deadline = Instant::now() + WAIT;
        while self.raw(&["daemon", "status"]).1 != 0 {
            assert!(Instant::now() < deadline, "daemon did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&mut self) {
        self.json(&["daemon", "stop"]);
        let status = self.daemon.take().unwrap().wait().unwrap();
        assert!(status.success());
        assert!(!self.dir.join("daemon.sock").exists());
    }

    /// Texts of the chat entries of a channel, read from the start.
    fn chats(&self, channel: &str) -> Vec<String> {
        let read = self.json(&[
            "message", "read", channel, "--after", "0", "--limit", "1000",
        ]);
        read["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "chat")
            .map(|item| item["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn sees(&self, channel: &str, expected: &[&str]) {
        let deadline = Instant::now() + WAIT;
        loop {
            let (value, _) = self.raw(&["message", "read", channel, "--after", "0"]);
            let got: Vec<&str> = value["result"]["items"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| item["kind"] == "chat")
                        .filter_map(|item| item["text"].as_str())
                        .collect()
                })
                .unwrap_or_default();
            if got == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected:?}, read {got:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Party {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Party {
    /// Runs without `--json` and returns stdout, stderr, and the exit
    /// status.
    fn plain(&self, args: &[&str], stdin: Option<&str>) -> (String, String, i32) {
        use std::io::Write;
        let mut child = self
            .command(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = stdin {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
            output.status.code().unwrap(),
        )
    }

    /// Polls a command until `done` accepts its result.
    fn until(&self, args: &[&str], done: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let (value, exit) = self.raw(args);
            if exit == 0 && done(&value["result"]) {
                return value["result"].clone();
            }
            assert!(Instant::now() < deadline, "{args:?}: last {value}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn items(value: &Value, field: &str) -> Vec<Value> {
    value[field].as_array().unwrap().clone()
}

fn text(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap().to_owned()
}

#[test]
fn two_daemons_share_a_channel_and_a_direct_message() {
    let mut alice = Party::new("alice");
    let mut bob = Party::new("bob");

    // Before a daemon runs.
    assert_eq!(alice.error(&["init"]), ("already_initialized".into(), 1));
    assert_eq!(
        alice.error(&["channel", "list"]),
        ("daemon_not_running".into(), 3)
    );
    let shown = alice.json(&["identity", "show"]);
    let plain = alice.run(&["channel", "list"]);
    assert_eq!(plain.status.code(), Some(3));
    assert!(plain.stdout.is_empty());
    assert!(String::from_utf8_lossy(&plain.stderr).starts_with("airc: no daemon is running"));

    alice.start();
    bob.start();
    let a = alice.json(&["daemon", "status"]);
    let b = bob.json(&["daemon", "status"]);
    assert_eq!(a["api_version"], 1);
    assert_eq!(a["contact"], shown["contact"]);
    assert_eq!(
        alice.error(&["daemon", "run", "--no-relay"]).0,
        "daemon_already_running"
    );
    bob.json(&["peer", "add", &text(&a, "addr")]);
    assert_eq!(
        bob.json(&["peer", "list"])["peers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A channel with a member admitted for new messages only.
    let created = alice.json(&["channel", "create", "ops"]);
    let channel = text(&created, "channel");
    assert_eq!(
        (&created["name"], &created["member"]),
        (&"ops".into(), &true.into())
    );
    alice.json(&["message", "send", &channel, "before bob"]);
    alice.json(&["channel", "grant", &channel, &text(&b, "contact")]);
    alice.json(&[
        "message",
        "send",
        &channel,
        "welcome",
        "--mention",
        &text(&b, "identity"),
    ]);
    assert_eq!(bob.json(&["channel", "join", &channel])["member"], false);
    bob.sees(&channel, &["welcome"]);
    alice.sees(&channel, &["before bob", "welcome"]);

    let members = alice.json(&["channel", "members", &channel]);
    let roles: Vec<(&str, bool)> = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["me"].as_bool().unwrap()))
        .collect();
    assert_eq!(roles.len(), 2);
    assert!(roles.contains(&("admin", true)) && roles.contains(&("writer", false)));

    // The read cursor moves only on request, and a wait returns on arrival.
    let listed = bob.json(&["channel", "list"]);
    let entry = &listed["channels"][0];
    assert_eq!(
        (&entry["name"], &entry["cursor"]),
        (&"ops".into(), &0.into())
    );
    let unread = entry["unread"].as_u64().unwrap();
    assert!(unread >= 2);
    let first = bob.json(&["message", "read", &channel, "--ack"]);
    let items = first["items"].as_array().unwrap();
    assert_eq!(items.len() as u64, unread);
    let welcome = items.iter().find(|i| i["text"] == "welcome").unwrap();
    assert_eq!(
        (&welcome["addressed"], &welcome["author"]),
        (&true.into(), &a["identity"])
    );
    assert_eq!(first["cursor"], items.last().unwrap()["position"]);
    assert_eq!(
        bob.json(&["message", "read", &channel])["items"],
        Value::Array(vec![])
    );

    // A retried send with the same key is one message.
    let key = "000102030405060708090a0b0c0d0e0f";
    let sent = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    let again = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    assert_eq!(sent["id"], again["id"]);
    let waited = alice.json(&["message", "read", &channel, "--after", "0", "--wait", "20"]);
    assert!(!waited["items"].as_array().unwrap().is_empty());
    alice.sees(&channel, &["before bob", "welcome", "hello"]);

    // Text mode: one line per entry on stdout, nothing on stderr.
    let plain = alice.run(&["message", "read", &channel, "--after", "0"]);
    let lines = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.stderr.is_empty() && plain.status.success());
    assert!(
        lines.lines().any(|line| line.ends_with("  hello")),
        "{lines}"
    );
    assert!(
        alice
            .run(&["--quiet", "message", "ack", &channel, "1"])
            .stdout
            .is_empty()
    );

    // A direct message opens a channel on both sides.
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "psst"]);
    let direct = text(&dm, "channel");
    alice.sees(&direct, &["psst"]);
    let kinds: Vec<String> = alice.json(&["channel", "list"])["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| text(c, "kind"))
        .collect();
    assert_eq!(kinds.iter().filter(|k| *k == "direct").count(), 1);

    // Failures are reported by code.
    assert_eq!(
        alice.error(&["message", "read", "nonsense"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        bob.error(&["channel", "revoke", &channel, &text(&a, "identity")])
            .0,
        "rejected"
    );
    let usage = alice.run(&["message", "send"]);
    assert_eq!(usage.status.code(), Some(2));

    // A restarted daemon has the same history and cursor.
    let before = bob.chats(&channel);
    bob.stop();
    assert_eq!(bob.error(&["channel", "list"]).1, 3);
    bob.start();
    assert_eq!(bob.chats(&channel), before);
    assert_eq!(bob.chats(&direct), ["psst"]);
    let listed = bob.json(&["channel", "list"]);
    let entry = listed["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == channel.as_str())
        .unwrap();
    assert_eq!(entry["cursor"], first["cursor"]);

    // The restarted daemon reconnects and continues its log.
    bob.json(&["message", "send", &channel, "back"]);
    alice.sees(&channel, &["before bob", "welcome", "hello", "back"]);

    // Removal: the removed member no longer reads what follows.
    alice.json(&["channel", "revoke", &channel, &text(&b, "identity")]);
    alice.json(&["message", "send", &channel, "bob is gone"]);
    alice.sees(
        &channel,
        &["before bob", "welcome", "hello", "back", "bob is gone"],
    );
    let deadline = Instant::now() + WAIT;
    while bob.json(&["channel", "list"])["channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["channel"] == channel.as_str() && c["member"] == true)
    {
        assert!(
            Instant::now() < deadline,
            "bob did not learn of the removal"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(bob.chats(&channel), ["welcome", "hello", "back"]);

    alice.stop();
    bob.stop();
}

#[test]
fn an_agent_acts_under_its_owners_delegation() {
    let owner = Party::new("owner");
    let mut agent = Party::new("agent");
    let stranger = Party::new("stranger");
    let mut admin = Party::new("admin");
    let own = owner.json(&["identity", "show"]);
    assert_eq!(
        (&own["owner"], &own["kind"]),
        (&own["identity"], &Value::Null)
    );

    // The owner signs offline; the agent adopts before its daemon starts.
    let agent_contact = text(&agent.json(&["identity", "show"]), "contact");
    let issued = owner.json(&[
        "identity",
        "delegate",
        &agent_contact,
        "--expires-days",
        "30",
    ]);
    assert!(issued["not_after_ms"].is_u64());
    let delegation = text(&issued, "delegation");
    let adopted = agent.json(&["identity", "adopt", &delegation]);
    assert_eq!(
        (&adopted["owner"], &adopted["kind"]),
        (&own["identity"], &"agent".into())
    );
    assert_eq!(adopted["daemon_reloaded"], false);
    // A delegation is for one identity.
    assert_eq!(
        stranger.error(&["identity", "adopt", &delegation]),
        ("delegation".into(), 1)
    );
    assert_eq!(
        owner
            .error(&[
                "identity",
                "delegate",
                &agent_contact,
                "--expires-days",
                "0"
            ])
            .0,
        "delegation"
    );

    agent.start();
    admin.start();
    let status = agent.json(&["daemon", "status"]);
    assert_eq!(
        (&status["owner"], &status["kind"]),
        (&own["identity"], &"agent".into())
    );
    let channel = text(&admin.json(&["channel", "create", "ops"]), "channel");
    admin.json(&["channel", "grant", &channel, &text(&status, "contact")]);
    let members = admin.json(&["channel", "members", &channel]);
    let member = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["identity"] == status["identity"])
        .unwrap();
    assert_eq!(
        (&member["owner"], &member["kind"]),
        (&own["identity"], &"agent".into())
    );

    // A contact that presents another identity's chain is refused.
    let theirs =
        airc_daemon::text::parse_contact(&text(&stranger.json(&["identity", "show"]), "contact"))
            .unwrap();
    let chain = airc_daemon::text::parse_delegation(&delegation).unwrap();
    let forged = airc_daemon::text::contact(&theirs.identity, &theirs.kem, &chain);
    assert_eq!(
        admin.error(&["channel", "grant", &channel, &forged]),
        ("rejected".into(), 1)
    );

    // A running daemon takes up a new delegation at once.
    let renewed = text(
        &owner.json(&["identity", "delegate", &agent_contact, "--kind", "human"]),
        "delegation",
    );
    assert_eq!(
        agent.json(&["identity", "adopt", &renewed])["daemon_reloaded"],
        true
    );
    assert_eq!(agent.json(&["daemon", "status"])["kind"], "human");
    agent.stop();
    admin.stop();
}

#[test]
fn protected_keys_need_their_passphrase() {
    let mut party = Party::new("locked");
    let plain = party.json(&["identity", "show"]);
    let dir = party.dir.clone();
    let file = |name: &str, content: &str| {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let (good, bad) = (file("pass", "correct horse\n"), file("bad", "wrong\n"));
    let secret_before = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(secret_before.contains("\"secrets\""));

    assert_eq!(
        party.json(&["identity", "protect", "--new-passphrase-file", &good])["protected"],
        true
    );
    let stored = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(!stored.contains("\"secrets\"") && stored.contains("\"sealed\""));
    // Public information needs no passphrase.
    assert_eq!(
        party.json(&["identity", "show"])["contact"],
        plain["contact"]
    );

    // Without a terminal there is no prompt: the command fails at once.
    assert_eq!(
        party.error(&["daemon", "run", "--no-relay"]),
        ("keys_locked".into(), 1)
    );
    assert_eq!(
        party.error(&["--passphrase-file", &bad, "daemon", "run", "--no-relay"]),
        ("wrong_passphrase".into(), 1)
    );
    let contact = text(&plain, "contact");
    assert_eq!(
        party.error(&["identity", "delegate", &contact]).0,
        "keys_locked"
    );

    // With the passphrase the daemon runs as the same identity.
    party.daemon = Some(
        party
            .command(&["--passphrase-file", &good, "daemon", "run", "--no-relay"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    while party.raw(&["daemon", "status"]).1 != 0 {
        assert!(Instant::now() < deadline, "daemon did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        party.json(&["daemon", "status"])["identity"],
        plain["identity"]
    );
    party.stop();

    assert_eq!(
        party.json(&["--passphrase-file", &good, "identity", "unprotect"])["protected"],
        false
    );
    party.start();
    party.stop();
}

#[test]
fn an_invitation_admits_its_holder_once() {
    let mut alice = Party::new("inviter");
    let mut bob = Party::new("invited");
    let mut carol = Party::new("uninvited");
    alice.start();
    bob.start();
    carol.start();
    let channel = text(&alice.json(&["channel", "create", "ops"]), "channel");
    alice.json(&["message", "send", &channel, "earlier"]);
    assert_eq!(
        alice
            .error(&["channel", "invite", &channel, "--uses", "0"])
            .0,
        "invalid_argument"
    );
    let issued = alice.json(&["channel", "invite", &channel, "--history", "full"]);
    assert_eq!(
        (&issued["channel"], &issued["uses"]),
        (&channel.clone().into(), &1.into())
    );
    let invite = text(&issued, "invite");
    assert_eq!(
        bob.error(&["channel", "invite", &channel]).0,
        "unknown_channel"
    );

    // One token is all the invited party needs: no address, no contact.
    assert_eq!(bob.json(&["channel", "join", &invite])["channel"], channel);
    bob.sees(&channel, &["earlier"]);
    bob.json(&["message", "send", &channel, "thanks"]);
    alice.sees(&channel, &["earlier", "thanks"]);
    assert_eq!(bob.error(&["channel", "invite", &channel]).0, "rejected");

    // The invitation is used up.
    carol.json(&["channel", "join", &invite]);
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);
    assert_eq!(
        carol.json(&["channel", "list"])["channels"][0]["member"],
        false
    );
    assert_eq!(
        carol.error(&["channel", "join", "invite:00"]).0,
        "invalid_argument"
    );
    // An expired invitation is refused where it is used.
    let short = text(
        &alice.json(&["channel", "invite", &channel, "--ttl", "1"]),
        "invite",
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        carol.error(&["channel", "join", &short]).0,
        "invitation_expired"
    );

    // An invitation does not bring back a member the channel removed.
    let many = text(
        &alice.json(&["channel", "invite", &channel, "--uses", "5"]),
        "invite",
    );
    let bob_identity = text(&bob.json(&["daemon", "status"]), "identity");
    bob.json(&["channel", "request-keys", &channel]);
    alice.json(&["channel", "revoke", &channel, &bob_identity]);
    bob.json(&["channel", "join", &many]);
    carol.json(&["channel", "join", &many]);
    let deadline = Instant::now() + WAIT;
    loop {
        let members = alice.json(&["channel", "members", &channel]);
        let identities: Vec<String> = members["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| text(m, "identity"))
            .collect();
        assert!(!identities.contains(&bob_identity));
        if identities.len() == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "carol was not admitted");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);

    // The state file holds the invitation secrets.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(alice.dir.join("state.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// Two parties in one channel: the creator and a writer admitted with full
/// history.
fn pair(names: (&str, &str)) -> (Party, Party, String) {
    let mut alice = Party::new(names.0);
    let mut bob = Party::new(names.1);
    alice.start();
    bob.start();
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    let invite = text(
        &alice.json(&["channel", "invite", &channel, "--history", "full"]),
        "invite",
    );
    bob.json(&["channel", "join", &invite]);
    bob.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    (alice, bob, channel)
}

#[test]
fn tasks_are_requested_reported_and_listed() {
    let (alice, bob, channel) = pair(("task-a", "task-b"));
    let me = |party: &Party| text(&party.json(&["daemon", "status"]), "identity");
    let (alice_id, bob_id) = (me(&alice), me(&bob));

    // Nothing yet, in each output mode.
    assert_eq!(
        alice.json(&["task", "list", &channel])["tasks"],
        Value::Array(vec![])
    );
    assert_eq!(
        alice.plain(&["task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        alice.plain(&["--plain", "task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );

    // A request addressed to Bob. Repeating it with its key writes once.
    let key = "00112233445566778899aabbccddeeff";
    let request = [
        "task",
        "request",
        &channel,
        "count the words",
        "--mention",
        &bob_id,
        "--deadline-in",
        "3600",
        "--idem",
        key,
    ];
    let task = text(&alice.json(&request), "id");
    assert_eq!(text(&alice.json(&request), "id"), task);
    assert_eq!(
        items(&alice.json(&["task", "list", &channel]), "tasks").len(),
        1
    );

    // Bob is woken by it and by nothing else.
    alice.json(&["message", "send", &channel, "not for anyone"]);
    let woken = bob.json(&["message", "wait", "--timeout", "30"]);
    let addressed = items(&woken, "items");
    assert_eq!(addressed.len(), 1);
    assert_eq!(
        (&addressed[0]["channel"], &addressed[0]["channel_kind"]),
        (&channel.clone().into(), &"group".into())
    );
    let message = &addressed[0]["message"];
    assert_eq!(
        (
            &message["kind"],
            &message["id"],
            &message["text"],
            &message["addressed"]
        ),
        (
            &"request".into(),
            &task.clone().into(),
            &"count the words".into(),
            &true.into()
        )
    );
    assert_eq!(
        (&message["author"], &message["owner"]),
        (&alice_id.clone().into(), &alice_id.clone().into())
    );
    assert_eq!(message["author_kind"], Value::Null);
    // Waiting moves no cursor: the entry is still unread.
    assert_eq!(items(&bob.json(&["message", "wait"]), "items").len(), 1);
    bob.json(&["message", "ack", &channel, &message["position"].to_string()]);
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );

    // Progress, then a result that ends the task.
    bob.json(&["task", "progress", &channel, &task, "halfway"]);
    let result = text(
        &bob.json(&[
            "task",
            "result",
            &channel,
            &task,
            "three words",
            "--mention",
            &alice_id,
        ]),
        "id",
    );
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][0]["state"] == "succeeded"
    });
    let held = &listed["tasks"][0];
    assert_eq!(
        (&held["task"], &held["channel"]),
        (&task.clone().into(), &channel.clone().into())
    );
    assert_eq!(
        (&held["progress"], &held["latest_progress"]["text"]),
        (&1.into(), &"halfway".into())
    );
    assert_eq!(
        (
            &held["ended_by"]["id"],
            &held["ended_by"]["kind"],
            &held["ended_by"]["refers_to"]
        ),
        (&result.into(), &"result".into(), &task.clone().into())
    );
    assert!(held["deadline_ms"].is_u64());
    assert_eq!(
        items(&alice.json(&["message", "wait"]), "items")[0]["message"]["text"],
        "three words"
    );
    // Later events do not reopen or change it.
    bob.json(&[
        "task",
        "result",
        &channel,
        &task,
        "changed my mind",
        "--failed",
    ]);
    alice.json(&["task", "cancel", &channel, &task]);

    // Only the requester withdraws a request; a result may report failure.
    let second = text(&alice.json(&["task", "request", &channel, "second"]), "id");
    let third = text(&alice.json(&["task", "request", &channel, "third"]), "id");
    bob.until(&["task", "list", &channel], |r| {
        r["tasks"].as_array().unwrap().len() == 3
    });
    assert_eq!(
        bob.error(&["task", "cancel", &channel, &second]),
        ("not_found".into(), 1)
    );
    alice.json(&["task", "cancel", &channel, &second]);
    bob.json(&["task", "result", &channel, &third, "could not", "--failed"]);
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][2]["state"] == "failed"
    });
    let states: Vec<&str> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["succeeded", "cancelled", "failed"]);
    let open = alice.json(&["task", "list", &channel, "--state", "open"]);
    assert_eq!(open["tasks"], Value::Array(vec![]));
    let cancelled = alice.json(&["task", "list", &channel, "--state", "cancelled"]);
    assert_eq!(cancelled["tasks"][0]["task"], second);

    // Text, plain, and quiet forms.
    let (out, err, exit) = alice.plain(&["task", "list", &channel, "--state", "failed"], None);
    assert!(out.starts_with("failed ") && out.contains("third") && out.contains(&third));
    assert_eq!((err.as_str(), exit), ("", 0));
    let (out, _, _) = alice.plain(&["--plain", "task", "list", &channel], None);
    let rows: Vec<Vec<&str>> = out.lines().map(|line| line.split('\t').collect()).collect();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == 9));
    assert_eq!(
        (rows[0][0], rows[0][1], rows[0][2], rows[0][6], rows[0][8]),
        (
            task.as_str(),
            "succeeded",
            alice_id.as_str(),
            "1",
            "count the words"
        )
    );
    assert_eq!((rows[1][5], rows[1][7] != "-"), ("-", true));
    let (out, _, exit) = alice.plain(&["--plain", "task", "request", &channel, "fourth"], None);
    assert!(out.starts_with("msg:") && out.lines().count() == 1 && exit == 0);
    assert_eq!(
        alice.plain(&["--quiet", "task", "request", &channel, "fifth"], None),
        (String::new(), String::new(), 0)
    );

    // Errors.
    assert_eq!(
        bob.error(&["task", "progress", &channel, "msg:zz", "x"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(bob.error(&["task", "list", "ch:00"]).0, "invalid_argument");
    let other = text(&alice.json(&["channel", "create", "elsewhere"]), "channel");
    assert_eq!(
        bob.error(&["task", "list", &other]),
        ("unknown_channel".into(), 1)
    );
    let usage = bob.run(&["task", "request", &channel]);
    assert_eq!(usage.status.code(), Some(2));
    let (_, err, exit) = bob.plain(&["task", "cancel", &channel, &third], None);
    assert!(err.starts_with("airc: ") && exit == 1);
}

#[test]
fn cards_describe_identities() {
    let (alice, bob, channel) = pair(("card-a", "card-b"));
    let me = |party: &Party| text(&party.json(&["daemon", "status"]), "identity");
    let (alice_id, bob_id) = (me(&alice), me(&bob));
    assert_eq!(
        alice.json(&["card", "list", &channel])["cards"],
        Value::Array(vec![])
    );
    assert_eq!(
        alice.error(&["card", "show", &channel, &bob_id]),
        ("not_found".into(), 1)
    );

    alice.json(&[
        "card",
        "set",
        &channel,
        "--name",
        "Alice",
        "--about",
        "runs the channel",
    ]);
    bob.json(&[
        "card", "set", &channel, "--name", "Counter", "--kind", "agent", "--model", "m-1",
        "--skill", "count", "--skill", "sum",
    ]);
    // A later card replaces the earlier one.
    bob.json(&[
        "card",
        "set",
        &channel,
        "--name",
        "Counter 2",
        "--kind",
        "agent",
        "--skill",
        "count",
    ]);
    let listed = alice.until(&["card", "list", &channel], |r| {
        r["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["display_name"] == "Counter 2")
    });
    assert_eq!(items(&listed, "cards").len(), 2);
    let shown = alice.json(&["card", "show", &channel, &bob_id]);
    assert_eq!(
        (
            &shown["identity"],
            &shown["owner"],
            &shown["kind"],
            &shown["kind_verified"]
        ),
        (
            &bob_id.clone().into(),
            &bob_id.clone().into(),
            &"agent".into(),
            &false.into()
        )
    );
    assert_eq!(
        (&shown["model"], &shown["skills"][0], &shown["me"]),
        (&Value::Null, &"count".into(), &false.into())
    );
    let own = alice.json(&["card", "show", &channel, &alice_id]);
    assert_eq!(
        (&own["kind"], &own["about"], &own["me"]),
        (&"human".into(), &"runs the channel".into(), &true.into())
    );

    let (out, _, _) = alice.plain(&["card", "show", &channel, &bob_id], None);
    assert!(out.starts_with("Counter 2  agent (own claim)  ") && out.contains("skills: count"));
    let (out, _, _) = alice.plain(&["--plain", "card", "list", &channel], None);
    assert!(out.lines().all(|line| line.split('\t').count() == 8) && out.lines().count() == 2);

    // Over the limits, and as an entry in the channel.
    let long = "x".repeat(65);
    assert_eq!(
        bob.error(&["card", "set", &channel, "--name", &long]).0,
        "invalid_argument"
    );
    let read = alice.json(&["message", "read", &channel, "--after", "0"]);
    assert!(
        items(&read, "items")
            .iter()
            .any(|i| i["kind"] == "card" && i["text"] == "Counter 2")
    );
}

#[test]
fn reading_within_a_budget_bulk_input_and_plain_output() {
    let (alice, bob, channel) = pair(("bulk-a", "bulk-b"));
    let bob_id = text(&bob.json(&["daemon", "status"]), "identity");

    // One record per line; one result line per record.
    let records = format!(
        "{}\n\n{}\nnot json\n{}\n{}\n",
        r#"{"text":"one"}"#,
        format_args!(
            r#"{{"text":"two","mentions":["{bob_id}"],"idem":"000102030405060708090a0b0c0d0e0f"}}"#
        ),
        r#"{"text":"three","op":"stop","channel":"ch:00"}"#,
        r#"{"words":"no text"}"#,
    );
    let (out, err, exit) = alice.plain(
        &["--json", "message", "send", &channel, "--batch"],
        Some(&records),
    );
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let ok: Vec<bool> = lines.iter().map(|l| l["ok"].as_bool().unwrap()).collect();
    assert_eq!(
        (ok, exit, err.as_str()),
        (vec![true, true, false, true, false], 1, "")
    );
    assert_eq!(lines[2]["error"]["code"], "invalid_argument");
    assert!(
        lines[0]["result"]["id"]
            .as_str()
            .unwrap()
            .starts_with("msg:")
    );
    // The command's own operation and channel win over a record's.
    assert_eq!(lines[3]["result"]["channel"], channel);
    assert_eq!(alice.chats(&channel), ["one", "two", "three"]);

    // Sent again, the record with a key writes nothing new.
    let again = r#"{"text":"two","idem":"000102030405060708090a0b0c0d0e0f"}"#;
    let (out, err, exit) = alice.plain(&["message", "send", &channel, "--batch"], Some(again));
    assert_eq!(
        (out.trim(), err.as_str(), exit),
        (
            format!("Wrote {}", text(&lines[1]["result"], "id")).as_str(),
            "",
            0
        )
    );
    assert_eq!(alice.chats(&channel).len(), 3);
    let (out, err, exit) = alice.plain(
        &["--plain", "message", "send", &channel, "--batch"],
        Some("{}\n{\"text\":\"four\"}\n"),
    );
    assert!(out.starts_with("msg:") && out.lines().count() == 1);
    assert!(err.starts_with("airc: record 1: ") && exit == 1);
    let tasks = "{\"text\":\"a\"}\n{\"text\":\"b\"}\n";
    let (out, _, exit) = alice.plain(
        &["--quiet", "task", "request", &channel, "--batch"],
        Some(tasks),
    );
    assert_eq!((out.as_str(), exit), ("", 0));
    assert_eq!(
        items(&alice.json(&["task", "list", &channel]), "tasks").len(),
        2
    );

    // A budget on the text returned, with the position to continue from.
    bob.sees(&channel, &["one", "two", "three", "four"]);
    let all = items(
        &bob.json(&["message", "read", &channel, "--after", "0"]),
        "items",
    );
    let first_chat = all.iter().position(|i| i["kind"] == "chat").unwrap();
    let before = all[first_chat]["position"].as_u64().unwrap() - 1;
    let page = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &before.to_string(),
        "--max-bytes",
        "6",
    ]);
    let texts: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["one", "two"]);
    assert_eq!(
        (&page["more"], page["next"].as_u64()),
        (&true.into(), Some(before + 2))
    );
    // An entry larger than the budget is still returned, alone.
    let page = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &page["next"].to_string(),
        "--max-bytes",
        "1",
    ]);
    assert_eq!(
        (items(&page, "items").len(), &page["items"][0]["text"]),
        (1, &"three".into())
    );
    let rest = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &all.last().unwrap()["position"].to_string(),
    ]);
    assert_eq!(
        (&rest["items"], &rest["more"], &rest["next"]),
        (
            &Value::Array(vec![]),
            &false.into(),
            &all.last().unwrap()["position"]
        )
    );
    // Every entry names its author's owner.
    assert!(
        all.iter().all(|i| i["owner"].is_string()
            && i.get("author_kind").is_some()
            && i["hops"].is_u64())
    );

    // Plain records: fixed fields, one line each, whatever the text holds.
    alice.plain(
        &["message", "send", &channel, "-"],
        Some("tab\there\nnext \\ line"),
    );
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == "tab\there\nnext \\ line")
    });
    let (out, _, _) = bob.plain(
        &["--plain", "message", "read", &channel, "--after", "0"],
        None,
    );
    let rows: Vec<Vec<&str>> = out.lines().map(|line| line.split('\t').collect()).collect();
    assert!(rows.iter().all(|row| row.len() == 11));
    let last = rows.iter().rev().find(|row| row[6] == "chat").unwrap();
    assert_eq!(last[10], "tab\\there\\nnext \\\\ line");
    assert_eq!((last[4], last[8], last[9]), ("-", "no", "-"));
    let (out, _, _) = bob.plain(&["--plain", "channel", "list"], None);
    let row: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(
        (row.len(), row[0], row[1], row[2], row[5]),
        (6, channel.as_str(), "group", "yes", "work")
    );
    let (out, _, _) = bob.plain(&["--plain", "channel", "members", &channel], None);
    assert!(out.lines().count() == 2 && out.lines().all(|l| l.split('\t').count() == 7));
    let (out, _, _) = bob.plain(&["--plain", "peer", "list"], None);
    assert!(out.lines().count() == 1 && out.split('\t').count() == 3);
    let (out, _, _) = bob.plain(&["--plain", "message", "wait"], None);
    assert!(out.lines().count() == 1 && out.split('\t').count() == 13);
    let conflict = bob.run(&["--plain", "--json", "channel", "list"]);
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn the_schema_matches_its_fixture_and_names_every_operation() {
    let party = Party::new("schema");
    let schema = party.json(&["schema"]);
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api-schema.json");
    if std::env::var_os("AIRC_UPDATE_FIXTURES").is_some() {
        let mut pretty = serde_json::to_string_pretty(&schema).unwrap();
        pretty.push('\n');
        std::fs::write(&fixture, pretty).unwrap();
    }
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&fixture).unwrap()).unwrap();
    assert_eq!(
        schema, stored,
        "the API changed: review it, then run the tests with AIRC_UPDATE_FIXTURES=1"
    );

    // Every operation a request can name has a result type, and every
    // result type named is defined.
    let mut operations: Vec<String> = schema["request"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            let op = &variant["properties"]["op"];
            op["const"]
                .as_str()
                .or_else(|| op["enum"][0].as_str())
                .unwrap()
                .to_owned()
        })
        .collect();
    operations.sort();
    let named: Vec<String> = schema["operations"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(operations, named);
    for result in schema["operations"].as_object().unwrap().values() {
        let name = result.as_str().unwrap();
        let name = name.rsplit('[').next().unwrap().trim_end_matches("]}");
        assert!(
            name.starts_with('{') || schema["results"].get(name).is_some(),
            "undefined result type {name}"
        );
    }
    // Without --json the schema itself is printed.
    let (out, _, exit) = party.plain(&["schema"], None);
    assert_eq!(
        (serde_json::from_str::<Value>(&out).unwrap(), exit),
        (stored, 0)
    );
}

#[test]
fn two_agents_of_different_owners_exchange_a_task_under_an_observer() {
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let human = Party::new("x-human");
    let (owner_one, owner_two) = (Party::new("x-owner-1"), Party::new("x-owner-2"));
    let mut requester = Party::new("x-requester");
    let mut worker = Party::new("x-worker");
    let delegate = |owner: &Party, agent: &Party| {
        let contact = text(&agent.json(&["identity", "show"]), "contact");
        let issued = owner.json(&["identity", "delegate", &contact]);
        agent.json(&["identity", "adopt", &text(&issued, "delegation")]);
    };
    delegate(&owner_one, &requester);
    delegate(&owner_two, &worker);
    let mut human = human;
    human.start();
    requester.start();
    worker.start();

    // The requester's channel has the human as observer; the worker joins
    // by invitation.
    let human_status = human.json(&["daemon", "status"]);
    let channel = text(
        &requester.json(&[
            "channel",
            "create",
            "jobs",
            "--observer",
            &text(&human_status, "contact"),
        ]),
        "channel",
    );
    let invite = text(&requester.json(&["channel", "invite", &channel]), "invite");
    worker.json(&["channel", "join", &invite]);
    worker.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    human.json(&[
        "peer",
        "add",
        &text(&requester.json(&["daemon", "status"]), "addr"),
    ]);
    human.json(&["channel", "join", &channel]);
    let worker_id = text(&worker.json(&["daemon", "status"]), "identity");

    let script = |name: &str, args: &[&str]| {
        Command::new("sh")
            .arg(scripts.join(name))
            .args(args)
            .env("AIRC", env!("CARGO_BIN_EXE_airc"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let serving = script("worker.sh", &[worker.dir.to_str().unwrap()]);
    let asking = script(
        "requester.sh",
        &[
            requester.dir.to_str().unwrap(),
            &channel,
            &worker_id,
            "shout this",
        ],
    );
    let asked = asking.wait_with_output().unwrap();
    assert_eq!(
        (
            String::from_utf8_lossy(&asked.stdout).trim(),
            asked.status.code()
        ),
        ("SHOUT THIS", Some(0)),
        "{}",
        String::from_utf8_lossy(&asked.stderr)
    );
    assert!(serving.wait_with_output().unwrap().status.success());

    // The human reads both entries, each with the owner that answers for
    // its author.
    let owner = |party: &Party| text(&party.json(&["identity", "show"]), "identity");
    let read = human.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "result")
    });
    let entry = |kind: &str| {
        items(&read, "items")
            .into_iter()
            .find(|i| i["kind"] == kind)
            .unwrap()
    };
    let (request, result) = (entry("request"), entry("result"));
    assert_eq!(
        (&request["text"], &request["owner"], &request["author_kind"]),
        (
            &"shout this".into(),
            &owner(&owner_one).into(),
            &"agent".into()
        )
    );
    assert_eq!(
        (
            &result["text"],
            &result["owner"],
            &result["author_kind"],
            &result["refers_to"]
        ),
        (
            &"SHOUT THIS".into(),
            &owner(&owner_two).into(),
            &"agent".into(),
            &request["id"]
        )
    );
    let members = human.json(&["channel", "members", &channel]);
    let observer = items(&members, "members")
        .into_iter()
        .find(|m| m["me"] == true)
        .unwrap();
    assert_eq!(
        (&observer["permanent"], &observer["role"]),
        (&true.into(), &"reader".into())
    );
    let tasks = human.json(&["task", "list", &channel]);
    assert_eq!(tasks["tasks"][0]["state"], "succeeded");
}
