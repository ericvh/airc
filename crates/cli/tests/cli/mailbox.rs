//! Offline delivery and local retention through the real CLI and iroh.

use std::process::{Command, Stdio};
use std::time::Instant;

use airc_api::text::{parse_channel, parse_message, parse_peer_addr};
use airc_crypto::{
    OsEntropy, Registry,
    suites::{Classic, Hybrid},
};
use airc_daemon::state::Journal;
use airc_node::Node;
use airc_proto::TransportKind;
use airc_state::Paths;
use serde_json::Value;

use crate::common::process::LineProcess;
use crate::common::*;

struct Mailbox {
    // End the process before cleaning up its state directory.
    process: Option<LineProcess>,
    state: tempfile::TempDir,
}

impl Mailbox {
    fn new() -> Self {
        Self {
            process: None,
            state: tempfile::tempdir().unwrap(),
        }
    }

    fn start(&mut self, channel: &str, peer: &str) -> String {
        text(&self.start_with(&[channel], peer, &[]), "addr")
    }

    /// Starts the mailbox for `channels`, dialing `peer`, with `options`
    /// added, and returns its ready result.
    fn start_with(&mut self, channels: &[&str], peer: &str, options: &[&str]) -> Value {
        assert!(self.process.is_none(), "mailbox already started");
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
        command
            .arg("--state-dir")
            .arg(self.state.path())
            .args(["--json", "mailbox", "run", "--peer", peer]);
        if !options.contains(&"--relay") {
            command.arg("--no-relay");
        }
        for channel in channels {
            command.args(["--channel", channel]);
        }
        command
            .args(options)
            .env_remove("AIRC_LOG")
            .stdin(Stdio::null());
        let mut process = LineProcess::spawn(command);
        let line = process
            .read_before(Instant::now() + WAIT)
            .expect("waiting for the mailbox address");
        let result: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(result["ok"], true, "{result}");
        self.process = Some(process);
        result["result"].clone()
    }

    /// The standard output of `mailbox status` with the output `mode`
    /// options, which succeeds with no diagnostics.
    fn status_output(&self, mode: &[&str]) -> String {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
        command
            .arg("--state-dir")
            .arg(self.state.path())
            .args(mode)
            .args(["mailbox", "status"]);
        let output = command_output(command, None).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// `mailbox status` of the mailbox's state directory.
    fn status(&self) -> Value {
        let result: Value = serde_json::from_str(&self.status_output(&["--json"])).unwrap();
        result["result"].clone()
    }

    /// Whether the mailbox's journal holds `id` now.
    fn holds_now(&self, addr: &str, channel: &str, id: &str) -> bool {
        let paths = Paths::at(self.state.path());
        let channel = parse_channel(channel).unwrap();
        let id = parse_message(id).unwrap();
        let peer = parse_peer_addr(addr).unwrap().peer;
        let Ok((_journal, contents)) = Journal::open(&paths) else {
            return false;
        };
        let mut replica = Node::new_mailbox(
            Registry::default(),
            peer,
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        if let Some(state) = contents.checkpoint {
            replica.restore_checkpoint(&state).unwrap();
        }
        for entry in contents.records {
            replica.restore(entry).unwrap();
        }
        replica.export(&channel, &id).is_some()
    }

    fn holds(&self, addr: &str, channel: &str, id: &str) {
        eventually(
            "mailbox did not store the entry",
            || self.holds_now(addr, channel, id),
            String::new,
        );
    }

    /// Whether the mailbox's database or its write-ahead log contains
    /// `bytes`, read from the files as they are.
    fn stores(&self, bytes: &[u8]) -> bool {
        let path = self.state.path().join("journal.db");
        let mut held = std::fs::read(&path).unwrap_or_default();
        held.extend(std::fs::read(path.with_extension("db-wal")).unwrap_or_default());
        held.windows(bytes.len()).any(|window| window == bytes)
    }

    /// Waits until [`Mailbox::stores`] answers `expected` for `bytes`.
    fn until_stores(&self, bytes: &[u8], expected: bool) {
        eventually(
            &format!(
                "the mailbox database still {} the bytes",
                if expected { "lacks" } else { "holds" }
            ),
            || self.stores(bytes) == expected,
            String::new,
        );
    }

    fn stop(&mut self) -> String {
        let mut process = self.process.take().unwrap();
        #[cfg(unix)]
        {
            let mut signal = Command::new("/bin/kill");
            signal.args(["-TERM", &process.id().to_string()]);
            let output = command_output(signal, None).unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(process.wait().unwrap().success());
        }
        // The test observes the stored journal before each restart.
        #[cfg(not(unix))]
        process.kill().unwrap();
        process.stderr().unwrap()
    }
}

#[test]
fn mailbox_delivers_across_restarts_with_the_members_offline_in_turn() {
    let mut alice = Party::new("off-alice");
    let mut bob = Party::new("off-bob");
    let mut mailbox = Mailbox::new();
    alice.start();
    let dial = text(&alice.json(&["daemon", "status"]), "addr");
    let channel = text(&alice.json(&["channel", "create", "offline"]), "channel");
    let contact = text(&bob.json(&["identity", "show"]), "contact");
    alice.json(&["channel", "grant", &channel, &contact, "--history", "full"]);

    let address = mailbox.start(&channel, &dial);
    alice.json(&["mailbox", "allow", &channel, &address]);
    alice.json(&["peer", "add", &address]);
    let first = text(
        &alice.json(&["message", "send", &channel, "Alice was here"]),
        "id",
    );
    mailbox.holds(&address, &channel, &first);
    mailbox.stop();
    alice.stop();

    let restarted = mailbox.start(&channel, &dial);
    assert_eq!(
        parse_peer_addr(&restarted).unwrap().peer,
        parse_peer_addr(&address).unwrap().peer
    );
    bob.start();
    bob.json(&["peer", "add", &restarted]);
    bob.json(&["channel", "join", &channel]);
    bob.sees(&channel, &["Alice was here"]);
    let second = text(
        &bob.json(&["message", "send", &channel, "Bob was here"]),
        "id",
    );
    mailbox.holds(&restarted, &channel, &second);
    bob.stop();

    alice.start();
    alice.json(&["peer", "add", &restarted]);
    alice.sees(&channel, &["Alice was here", "Bob was here"]);
    assert!(!mailbox.state.path().join("keys.json").exists());
    mailbox.stop();
    alice.stop();
}

#[test]
fn mailbox_delivers_to_members_that_require_peer_authentication() {
    strict_mailbox_delivery(None);
}

#[test]
#[ignore = "requires AIRC_TEST_RELAY pointing at a running iroh relay"]
fn mailbox_delivers_hybrid_history_through_a_self_hosted_relay() {
    let relay = std::env::var("AIRC_TEST_RELAY").expect("give the relay URL");
    strict_mailbox_delivery(Some(&relay));
}

fn strict_mailbox_delivery(relay: Option<&str>) {
    let suite = if relay.is_some() {
        Hybrid::ID
    } else {
        Classic::ID
    };
    let transport = relay.map_or_else(Vec::new, |url| {
        vec!["--relay", url, "--relay-only", "--require-hybrid"]
    });
    let mut members = if relay.is_some() {
        transport.clone()
    } else {
        vec!["--no-relay", "--loopback"]
    };
    members.push("--require-peer-auth");
    let mut alice = Party::new_with_suite("strict-mail-alice", suite);
    let mut bob = Party::new_with_suite("strict-mail-bob", suite);
    let mut mailbox = Mailbox::new();
    // The key exists, and can be pinned, before the mailbox first runs.
    let shown = mailbox.status();
    assert_eq!(shown["running"], false);
    let endpoint = text(&shown, "endpoint");
    let key = text(&shown, "peer_auth_key");
    assert!(key.starts_with("0003:"), "{key}");
    assert_eq!(
        mailbox.status_output(&[]),
        format!(
            "Endpoint {endpoint}\nPeer authentication key {key}\nNot running\nStorage 0 bytes\n"
        )
    );
    assert_eq!(
        mailbox.status_output(&["--plain"]),
        format!("{endpoint}\t{key}\tfalse\t0\t-\t-\n")
    );
    let pin = ["peer", "pin", endpoint.as_str(), key.as_str()];

    alice.start_daemon(&members);
    alice.json(&pin);
    let dial = text(&alice.json(&["daemon", "status"]), "addr");
    let channel = text(&alice.json(&["channel", "create", "strict"]), "channel");
    let contact = text(&bob.json(&["identity", "show"]), "contact");
    alice.json(&["channel", "grant", &channel, &contact, "--history", "full"]);
    let ready = mailbox.start_with(&[&channel], &dial, &transport);
    assert_eq!(ready["endpoint"], endpoint.as_str());
    assert_eq!(ready["peer_auth_key"], key.as_str());
    let address = text(&ready, "addr");
    alice.json(&["mailbox", "allow", &channel, &address]);
    alice.json(&["peer", "add", &address]);
    let first = text(
        &alice.json(&["message", "send", &channel, "Alice was here"]),
        "id",
    );
    mailbox.holds(&address, &channel, &first);
    let peer = peer_entry(&alice, &endpoint, |peer| {
        peer["peer_auth"] == "authenticated"
    });
    assert_eq!(peer["peer_auth_key"], key.as_str());
    if relay.is_some() {
        assert_eq!(peer["key_exchange"], "X25519MLKEM768");
    }
    mailbox.stop();
    alice.stop();

    // A restarted mailbox proves the same key; members never online
    // together exchange entries through it.
    let restarted = text(&mailbox.start_with(&[&channel], &dial, &transport), "addr");
    let shown = mailbox.status();
    assert_eq!(shown["running"], true);
    assert_eq!(shown["peer_auth_key"], key.as_str());
    bob.start_daemon(&members);
    bob.json(&pin);
    bob.json(&["peer", "add", &restarted]);
    bob.json(&["channel", "join", &channel]);
    bob.sees(&channel, &["Alice was here"]);
    let peer = peer_entry(&bob, &endpoint, |peer| peer["peer_auth"] == "authenticated");
    if relay.is_some() {
        assert_eq!(peer["key_exchange"], "X25519MLKEM768");
    }
    let second = text(
        &bob.json(&["message", "send", &channel, "Bob was here"]),
        "id",
    );
    mailbox.holds(&restarted, &channel, &second);
    bob.stop();

    alice.start_daemon(&members);
    alice.json(&["peer", "add", &restarted]);
    alice.sees(&channel, &["Alice was here", "Bob was here"]);
    mailbox.stop();
    alice.stop();
}

#[test]
fn a_mailbox_at_its_storage_ceiling_serves_held_entries_and_resumes_with_a_higher_one() {
    let mut alice = Party::new("ceiling-alice");
    let mut bob = Party::new("ceiling-bob");
    let mut mailbox = Mailbox::new();
    alice.start();
    let dial = text(&alice.json(&["daemon", "status"]), "addr");
    let first = text(&alice.json(&["channel", "create", "busy"]), "channel");
    let second = text(&alice.json(&["channel", "create", "quiet"]), "channel");
    let contact = text(&bob.json(&["identity", "show"]), "contact");
    alice.json(&["channel", "grant", &second, &contact, "--history", "full"]);
    let address = text(&mailbox.start_with(&[&first, &second], &dial, &[]), "addr");
    for channel in [&first, &second] {
        alice.json(&["mailbox", "allow", channel, &address]);
    }
    alice.json(&["peer", "add", &address]);
    let held = text(&alice.json(&["message", "send", &second, "held"]), "id");
    let busy = text(&alice.json(&["message", "send", &first, "busy"]), "id");
    mailbox.holds(&address, &second, &held);
    mailbox.holds(&address, &first, &busy);
    mailbox.stop();

    // A ceiling at the size the journal has now: the mailbox starts
    // stalled and reports it.
    let size = mailbox.status()["storage_bytes"].as_u64().unwrap();
    let ceiling = size.to_string();
    let stalled = text(
        &mailbox.start_with(&[&first, &second], &dial, &["--max-storage", &ceiling]),
        "addr",
    );
    let shown = mailbox.status();
    assert_eq!(shown["max_storage_bytes"], size);
    assert!(shown["stalled_since_ms"].is_u64(), "{shown}");
    alice.json(&["peer", "add", &stalled]);
    let refused = text(&alice.json(&["message", "send", &first, "refused"]), "id");
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert!(!mailbox.holds_now(&address, &first, &refused));
    // Control entries are still stored: a retraction, which can shrink
    // the journal, and an ACL operation, which can change the scope.
    let retraction = text(
        &alice.json(&["message", "retract", &first, &busy, "--reason", "spam"]),
        "id",
    );
    mailbox.holds(&address, &first, &retraction);
    let carol = Party::new("ceiling-carol");
    let carol_contact = text(&carol.json(&["identity", "show"]), "contact");
    let grant = text(
        &alice.json(&["channel", "grant", &second, &carol_contact]),
        "id",
    );
    mailbox.holds(&address, &second, &grant);
    assert!(!mailbox.holds_now(&address, &first, &refused));
    alice.stop();

    // The other group's held entry still reaches a member who was never
    // online with alice; its new entry waits as well.
    bob.start();
    bob.json(&["peer", "add", &stalled]);
    bob.json(&["channel", "join", &second]);
    bob.sees(&second, &["held"]);
    let waiting = text(&bob.json(&["message", "send", &second, "waiting"]), "id");
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert!(!mailbox.holds_now(&address, &second, &waiting));
    let stderr = mailbox.stop();
    assert!(
        stderr.contains("mailbox storage reached its ceiling"),
        "{stderr}"
    );

    // With the default ceiling the mailbox stores again, and the members
    // offer what it refused.
    let resumed = text(&mailbox.start_with(&[&first, &second], &dial, &[]), "addr");
    let shown = mailbox.status();
    assert_eq!(shown["stalled_since_ms"], Value::Null);
    assert_eq!(
        shown["max_storage_bytes"],
        airc_mailbox::DEFAULT_MAX_STORAGE
    );
    bob.json(&["peer", "add", &resumed]);
    mailbox.holds(&address, &second, &waiting);
    alice.start();
    alice.json(&["peer", "add", &resumed]);
    mailbox.holds(&address, &first, &refused);
    alice.sees(&second, &["held", "waiting"]);
    mailbox.stop();
    alice.stop();
    bob.stop();
}

#[cfg(unix)]
#[test]
fn mailbox_reports_busy_compaction_and_keeps_its_checkpoint() {
    let mut alice = Party::new("busy-mailbox");
    let mut mailbox = Mailbox::new();
    alice.start();
    let dial = text(&alice.json(&["daemon", "status"]), "addr");
    let channel = text(&alice.json(&["channel", "create", "stored"]), "channel");
    let addr = mailbox.start(&channel, &dial);
    alice.json(&["mailbox", "allow", &channel, &addr]);
    alice.json(&["peer", "add", &addr]);
    let id = text(&alice.json(&["message", "send", &channel, "stored"]), "id");
    mailbox.holds(&addr, &channel, &id);

    let paths = Paths::at(mailbox.state.path());
    let mut reader = rusqlite::Connection::open_with_flags(
        paths.journal(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let snapshot = reader.transaction().unwrap();
    let held_tail: bool = snapshot
        .query_row("SELECT EXISTS (SELECT 1 FROM records)", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(
        held_tail,
        "the read transaction pins an uncheckpointed tail"
    );

    let stderr = mailbox.stop();
    assert!(stderr.contains("database compaction failed"), "{stderr}");
    drop(snapshot);
    drop(reader);

    let (_, contents) = Journal::open(&paths).unwrap();
    assert!(contents.checkpoint.is_some());
    assert!(contents.records.is_empty());
    mailbox.holds(&addr, &channel, &id);
    alice.stop();
}

#[test]
fn retention_uses_the_grant_epoch_and_fetch_does_not_retain_old_content() {
    let mut alice = Party::new("history-a");
    let mut bob = Party::new("history-b");
    alice.start();
    bob.start();
    let channel = text(&alice.json(&["channel", "create", "history"]), "channel");
    let old = text(
        &alice.json(&["message", "send", &channel, "previous epoch"]),
        "id",
    );
    let contact = text(&bob.json(&["identity", "show"]), "contact");
    let grant = text(
        &alice.json(&["channel", "grant", &channel, &contact, "--history", "full"]),
        "id",
    );
    let entries = alice.json(&["message", "read", &channel]);
    let epoch = entries["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == grant)
        .unwrap()["timestamp_ms"]
        .as_u64()
        .unwrap();
    bob.json(&[
        "channel",
        "retain",
        &channel,
        "--since-ms",
        &epoch.to_string(),
    ]);
    let peer = text(&alice.json(&["daemon", "status"]), "addr");
    bob.json(&["peer", "add", &peer]);
    bob.json(&["channel", "join", &channel]);
    alice.json(&["message", "send", &channel, "current epoch"]);
    bob.sees(&channel, &["current epoch"]);
    let search = ["message", "fetch", &channel, &old];
    let found = bob.json(&search);
    assert_eq!(found["text"], "previous epoch");
    assert_eq!(found["position"], 0);
    assert_eq!(bob.chats(&channel), ["current epoch"]);
    bob.stop();
    bob.start();
    let policy = bob.json(&["channel", "retention", &channel]);
    assert_eq!(policy["since_ms"], epoch);
    assert_eq!(policy["epoch_ms"], epoch);
    assert_eq!(bob.chats(&channel), ["current epoch"]);
    assert_eq!(bob.json(&search)["id"], old);
    bob.stop();
    alice.stop();
}

#[test]
fn a_mailbox_discards_the_body_of_a_retracted_message() {
    let mut alice = Party::new("retract-alice");
    let mut bob = Party::new("retract-bob");
    let mut mailbox = Mailbox::new();
    alice.start();
    bob.start();
    let dial = text(&alice.json(&["daemon", "status"]), "addr");
    let channel = text(&alice.json(&["channel", "create", "moderated"]), "channel");
    invite_writer(&alice, &bob, &channel);
    let address = mailbox.start(&channel, &dial);
    alice.json(&["mailbox", "allow", &channel, &address]);
    alice.json(&["peer", "add", &address]);
    let spam = text(&bob.json(&["message", "send", &channel, "buy now"]), "id");
    alice.until(&["message", "read", &channel, "--after", "0"], |value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == spam)
    });
    bob.stop();
    // The ciphertext as Bob's stopped daemon journaled it.
    let id = parse_message(&spam).unwrap();
    let (_journal, contents) = Journal::open(&Paths::at(&bob.dir)).unwrap();
    let ciphertext = contents
        .records
        .iter()
        .filter_map(airc_node::Stored::envelope)
        .filter_map(|signed| airc_proto::Envelope::open(signed, &Registry::default()).ok())
        .find(|opened| opened.id == id)
        .and_then(|opened| {
            opened
                .envelope
                .body
                .sealed()
                .map(|sealed| sealed.ciphertext.clone())
        })
        .unwrap();
    mailbox.until_stores(&ciphertext, true);
    alice.json(&["message", "retract", &channel, &spam, "--reason", "spam"]);
    // The mailbox holds no key: it checks the admin's authority from the
    // membership, discards the body, and the checkpoint that follows
    // removes its bytes from the database.
    mailbox.until_stores(&ciphertext, false);
    mailbox.stop();
    alice.stop();
}
