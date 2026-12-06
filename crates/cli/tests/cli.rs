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
