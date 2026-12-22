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
use airc_proto::{Envelope, Signed, TransportKind};
use airc_state::Paths;
use serde_json::Value;

use super::journal;
use crate::common::process::LineProcess;
use crate::common::*;

/// A mailbox process and its state directory.
pub(super) struct Mailbox {
    // End the process before cleaning up its state directory.
    process: Option<LineProcess>,
    state: tempfile::TempDir,
}

impl Mailbox {
    pub(super) fn new() -> Self {
        Self {
            process: None,
            state: tempfile::tempdir().unwrap(),
        }
    }

    pub(super) fn start(&mut self, channel: &str, peer: &str) -> String {
        text(&self.start_with(&[channel], peer, &[]), "addr")
    }

    /// Starts the mailbox for `channels`, dialing `peer`, with `options`
    /// added, and returns its ready result.
    pub(super) fn start_with(&mut self, channels: &[&str], peer: &str, options: &[&str]) -> Value {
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
        self.held_entry(addr, channel, id).is_some()
    }

    fn held_entry(&self, addr: &str, channel: &str, id: &str) -> Option<Signed<Envelope>> {
        self.replica(addr)?.export(
            &parse_channel(channel).unwrap(),
            &parse_message(id).unwrap(),
        )
    }

    fn replica(&self, addr: &str) -> Option<Node> {
        let paths = Paths::at(self.state.path());
        let peer = parse_peer_addr(addr).unwrap().peer;
        let (_journal, contents) = Journal::open(&paths).ok()?;
        let mut replica = Node::new_mailbox(
            Registry::default(),
            peer,
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        if let Some(rows) = contents.rows {
            replica.read_saved_rows(rows);
        }
        replica
            .restore_journal(contents.checkpoint.as_ref(), contents.records)
            .unwrap();
        Some(replica)
    }

    fn holds(&self, addr: &str, channel: &str, id: &str) {
        eventually(
            "mailbox did not store the entry",
            || self.holds_now(addr, channel, id),
            String::new,
        );
    }

    /// The mailbox state directory.
    pub(super) fn state_path(&self) -> &std::path::Path {
        self.state.path()
    }

    /// Whether the mailbox process is running.
    pub(super) fn running(&self) -> bool {
        self.process.is_some()
    }

    /// Waits until the mailbox holds the header and the body of `id`.
    pub(super) fn holds_header_and_body(&self, addr: &str, channel: &str, id: &str) {
        eventually(
            "mailbox did not store the header and body",
            || {
                self.held_entry(addr, channel, id).is_some_and(|entry| {
                    Envelope::open(&entry, &Registry::default())
                        .is_ok_and(|verified| verified.envelope.has_body())
                })
            },
            || match self.held_entry(addr, channel, id) {
                None => format!("absent entry {id}"),
                Some(entry) => match Envelope::open(&entry, &Registry::default()) {
                    Ok(verified) if verified.envelope.has_body() => {
                        format!("header and body of {id}")
                    }
                    Ok(_) => format!("header only of {id}"),
                    Err(error) => format!("unreadable entry {id}: {error}"),
                },
            },
        );
    }

    /// Whether the mailbox's database or its write-ahead log contains
    /// `bytes`, read from the files as they are.
    fn stores(&self, bytes: &[u8]) -> bool {
        journal::any_file(&Paths::at(self.state.path()), |file| {
            file.windows(bytes.len()).any(|window| window == bytes)
        })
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

    pub(super) fn stop(&mut self) -> String {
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
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let metrics = probe.local_addr().unwrap();
    let listen = metrics.to_string();
    drop(probe);
    let stalled = text(
        &mailbox.start_with(
            &[&first, &second],
            &dial,
            &["--max-storage", &ceiling, "--metrics-listen", &listen],
        ),
        "addr",
    );
    let shown = mailbox.status();
    assert_eq!(shown["max_storage_bytes"], size);
    assert!(shown["stalled_since_ms"].is_u64(), "{shown}");
    let scrape = scrape_metrics(metrics);
    assert!(scrape.contains("airc_mailbox_storage_stalled 1\n"));
    assert!(scrape.contains(&format!("airc_mailbox_storage_limit_bytes {size}\n")));
    assert!(!scrape.contains("airc_mailbox_last_commit_timestamp_seconds"));
    assert!(!scrape.contains(&first) && !scrape.contains(&second) && !scrape.contains(&stalled));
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
    let resumed = text(
        &mailbox.start_with(&[&first, &second], &dial, &["--metrics-listen", &listen]),
        "addr",
    );
    let scrape = scrape_metrics(metrics);
    assert!(scrape.contains("airc_mailbox_storage_stalled 0\n"));
    assert!(!scrape.contains("airc_mailbox_storage_stalled_since_timestamp_seconds"));
    let shown = mailbox.status();
    assert_eq!(shown["stalled_since_ms"], Value::Null);
    assert_eq!(
        shown["max_storage_bytes"],
        airc_mailbox::DEFAULT_MAX_STORAGE
    );
    bob.json(&["peer", "add", &resumed]);
    mailbox.holds(&address, &second, &waiting);
    assert!(scrape_metrics(metrics).contains("airc_mailbox_last_commit_timestamp_seconds"));
    alice.start();
    alice.json(&["peer", "add", &resumed]);
    mailbox.holds(&address, &first, &refused);
    alice.sees(&second, &["held", "waiting"]);
    mailbox.stop();
    alice.stop();
    bob.stop();
}

fn scrape_metrics(address: std::net::SocketAddr) -> String {
    use std::io::{Read as _, Write as _};
    let mut socket = std::net::TcpStream::connect_timeout(&address, WAIT).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket
        .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    response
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
    let ciphertext = journal::chat_ciphertext(&Paths::at(&bob.dir), &spam);
    mailbox.until_stores(&ciphertext, true);
    alice.json(&["message", "retract", &channel, &spam, "--reason", "spam"]);
    // The mailbox holds no key: it checks the admin's authority from the
    // membership, discards the body, and the checkpoint that follows
    // removes its bytes from the database.
    mailbox.until_stores(&ciphertext, false);
    mailbox.stop();
    alice.stop();
}

fn pin_members(admin: &Party, writer: &Party) {
    for (member, other) in [(admin, writer), (writer, admin)] {
        let proof = other.json(&["peer", "auth", "show"]);
        member.json(&[
            "peer",
            "pin",
            &text(&proof, "endpoint"),
            &text(&proof, "key"),
        ]);
    }
}

fn loopback_address(ready: &Value) -> String {
    let mut endpoint = parse_peer_addr(&text(ready, "addr")).unwrap();
    let port = endpoint
        .direct
        .iter()
        .find(|addr| addr.is_ipv4())
        .unwrap()
        .port();
    endpoint.direct = vec![std::net::SocketAddr::from(([127, 0, 0, 1], port))];
    airc_api::text::peer_addr(&endpoint)
}

#[test]
fn sponsored_mailbox_at_its_ceiling_delivers_deletion_after_restart() {
    let options = ["--no-relay", "--loopback", "--require-peer-auth"];
    let mut owner = Party::new("delete-owner");
    let mut writer = Party::new("delete-sponsor");
    let mut mailbox = Mailbox::new();
    owner.start_daemon(&options);
    writer.start_daemon(&options);
    pin_members(&owner, &writer);
    let group = text(&owner.json(&["channel", "create", "sponsored"]), "channel");
    invite_writer(&owner, &writer, &group);
    let held = text(
        &owner.json(&["message", "send", &group, "Before deletion"]),
        "id",
    );
    writer.sees(&group, &["Before deletion"]);
    let sponsor = text(&writer.json(&["daemon", "status"]), "addr");
    let ready = mailbox.start_with(&[], &sponsor, &[]);
    let endpoint = text(&ready, "endpoint");
    let addr = loopback_address(&ready);
    writer.json(&[
        "mailbox",
        "register",
        &group,
        &addr,
        &text(&ready, "peer_auth_key"),
    ]);
    mailbox.holds(&addr, &group, &held);
    owner.until(&["mailbox", "list"], |list| {
        let registration = &list["registrations"][0];
        registration["channel"] == group
            && registration["endpoint"] == endpoint
            && registration["active"] == true
            && registration["connected"] == true
    });
    writer.stop();
    mailbox.stop();

    let entry = mailbox.held_entry(&addr, &group, &held).unwrap();
    let opened = Envelope::open(&entry, &Registry::default()).unwrap();
    let ciphertext = &opened.envelope.body.sealed().unwrap().ciphertext;
    assert!(mailbox.stores(ciphertext));

    // The owner must retain the registered route through deletion and purge.
    let lifecycle = ["channel", "lifecycle", &group];
    let digest = delete_group_using(
        &mut owner,
        &group,
        &assert_cmd::cargo::cargo_bin("airc"),
        &options,
    );
    owner.until(&lifecycle, |s| s["purge"] == "complete");
    let full = mailbox.start_with(&[], &sponsor, &["--max-storage", "1"]);
    assert_eq!(full["endpoint"], endpoint);
    assert!(mailbox.status()["stalled_since_ms"].is_u64());
    owner.json(&["peer", "add", &loopback_address(&full)]);
    let mailbox_peer = serde_json::json!([endpoint]);
    let received = owner.until(&lifecycle, |s| s["proof_peers"] == mailbox_peer);
    assert_eq!(received["proof"], digest);
    assert!(received.get("deletion_claim_peers").is_none());
    mailbox.until_stores(ciphertext, false);
    owner.stop();
    mailbox.stop();
    let (deleted, pending) =
        Journal::inspect_history_purge(&Paths::at(mailbox.state.path())).unwrap();
    assert!(deleted.contains(&parse_channel(&group).unwrap()));
    assert!(!pending);
    assert!(!mailbox.stores(ciphertext));

    // Only the restarted mailbox can provide the decision.
    writer.start_daemon(&options);
    writer.sees(&group, &["Before deletion"]);
    assert_eq!(writer.json(&lifecycle)["state"], "open");
    let sponsor = text(&writer.json(&["daemon", "status"]), "addr");
    let restarted = mailbox.start_with(&[], &sponsor, &[]);
    assert_eq!(restarted["endpoint"], endpoint);
    assert_eq!(restarted["peer_auth_key"], ready["peer_auth_key"]);
    let applied = writer.until(&lifecycle, |s| {
        s["purge"] == "complete" && s["proof_peers"] == mailbox_peer
    });
    assert!(applied.get("deletion_claim_peers").is_none());
    assert_eq!(applied["state"], "deleted");
    assert_eq!(applied["proof"], digest);
    assert_eq!(
        writer.error(&["message", "read", &group]),
        ("deleted_channel".into(), 1)
    );
    mailbox.stop();
    writer.stop();
}

#[test]
fn writer_sponsored_mailbox_discovers_group_and_stores_history_before_admission() {
    sponsored_mailbox_delivery(None);
}

#[test]
#[ignore = "requires AIRC_TEST_RELAY pointing at a running iroh relay"]
fn writer_sponsored_mailbox_discovers_and_recovers_over_a_self_hosted_relay() {
    let relay = std::env::var("AIRC_TEST_RELAY").expect("give the relay URL");
    sponsored_mailbox_delivery(Some(&relay));
}

fn sponsored_mailbox_delivery(relay: Option<&str>) {
    let transport = relay.map_or_else(Vec::new, |url| {
        vec!["--relay", url, "--relay-only", "--require-hybrid"]
    });
    let mut member_options = if relay.is_some() {
        transport.clone()
    } else {
        vec!["--no-relay", "--loopback"]
    };
    member_options.push("--require-peer-auth");
    let suite = relay.map_or(Classic::ID, |_| Hybrid::ID);
    let mut admin = Party::new_with_suite("mailbox-admin", suite);
    let mut writer = Party::new_with_suite("mailbox-sponsor", suite);
    let mut mailbox = Mailbox::new();
    admin.start_daemon(&member_options);
    writer.start_daemon(&member_options);

    let admin_addr = text(&admin.json(&["daemon", "status"]), "addr");
    let writer_addr = text(&writer.json(&["daemon", "status"]), "addr");
    pin_members(&admin, &writer);
    let channel = text(&admin.json(&["channel", "create", "sponsored"]), "channel");
    let early = text(
        &admin.json(&["message", "send", &channel, "Before the sponsor joined"]),
        "id",
    );
    let contact = text(&writer.json(&["identity", "show"]), "contact");
    admin.json(&["channel", "grant", &channel, &contact, "--role", "writer"]);
    writer.json(&["peer", "add", &admin_addr]);
    writer.json(&["channel", "join", &channel]);
    let present = text(
        &admin.json(&["message", "send", &channel, "After the sponsor joined"]),
        "id",
    );
    writer.sees(&channel, &["After the sponsor joined"]);
    let ready = mailbox.start_with(&[], &writer_addr, &transport);
    let key = text(&ready, "peer_auth_key");
    let addr = if relay.is_none() {
        // A machine with several interfaces prints more addresses than a
        // registration carries.
        let mut endpoint = parse_peer_addr(&loopback_address(&ready)).unwrap();
        endpoint
            .direct
            .extend((1..=5).map(|host| std::net::SocketAddr::from(([192, 0, 2, host], 9))));
        airc_api::text::peer_addr(&endpoint)
    } else {
        text(&ready, "addr")
    };
    writer.json(&["mailbox", "register", &channel, &addr, &key]);
    mailbox.holds(&addr, &channel, &early);
    mailbox.holds(&addr, &channel, &present);
    writer.json(&["mailbox", "retry", &channel, &addr]);
    let reports = writer.until(&["mailbox", "list"], |value| {
        value["registrations"][0]["statistics"]["stale"] == false
    });
    let stats = &reports["registrations"][0]["statistics"];
    assert_eq!(stats["stalled"], false);
    assert!(stats["last_sync_ms"].is_u64());
    eventually(
        "admin discovers the writer's mailbox",
        || {
            admin.json(&["mailbox", "list"])["registrations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|registration| {
                    registration["active"] == true
                        && registration["connected"] == true
                        && registration["statistics"].is_null()
                })
        },
        String::new,
    );
    writer.stop();
    let offline = text(
        &admin.json(&["message", "send", &channel, "While the sponsor was offline"]),
        "id",
    );
    mailbox.holds(&addr, &channel, &offline);
    admin.stop();
    if relay.is_some() {
        mailbox.stop();
        let restarted = mailbox.start_with(&[], &writer_addr, &transport);
        assert_eq!(text(&restarted, "peer_auth_key"), key);
        assert_eq!(text(&restarted, "endpoint"), text(&ready, "endpoint"));
    }
    writer.start_daemon(&member_options);
    writer.sees(
        &channel,
        &["After the sponsor joined", "While the sponsor was offline"],
    );
    writer.until(&["mailbox", "list"], |value| {
        value["registrations"][0]["statistics"]["stale"] == false
    });
    mailbox.stop();
    writer.until(&["mailbox", "list"], |value| {
        value["registrations"][0]["statistics"]["stale"] == true
    });
    writer.json(&["mailbox", "withdraw", &channel, &addr]);
    let withdrawn = writer.json(&["mailbox", "list"]);
    assert_eq!(withdrawn["registrations"][0]["active"], false);
    assert!(withdrawn["registrations"][0]["statistics"].is_null());
    writer.stop();
}

#[test]
fn cross_channel_membership_revocation_previews_creator_seats_and_cascades() {
    let mut admin = Party::new("revoking-creator");
    let mut writer = Party::new("revoked-sponsor");
    admin.start();
    writer.start();
    let addr = text(&admin.json(&["daemon", "status"]), "addr");
    writer.json(&["peer", "add", &addr]);
    let contact = text(&writer.json(&["identity", "show"]), "contact");
    let identity = text(&writer.json(&["daemon", "status"]), "identity");
    let mut channels = Vec::new();
    for name in ["first", "second"] {
        let channel = text(&admin.json(&["channel", "create", name]), "channel");
        admin.json(&["channel", "grant", &channel, &contact, "--role", "writer"]);
        writer.json(&["channel", "join", &channel]);
        admin.json(&["message", "send", &channel, "Membership is synced"]);
        writer.sees(&channel, &["Membership is synced"]);
        channels.push(channel);
    }
    let mut mailbox = Mailbox::new();
    let ready = mailbox.start_with(&[&channels[0], &channels[1]], &addr, &[]);
    for channel in &channels {
        writer.json(&[
            "mailbox",
            "register",
            channel,
            &text(&ready, "addr"),
            &text(&ready, "peer_auth_key"),
        ]);
    }
    admin.json(&[
        "mailbox",
        "register",
        &channels[0],
        &text(&ready, "addr"),
        &text(&ready, "peer_auth_key"),
    ]);
    eventually(
        "all sponsorships appear",
        || {
            admin.json(&["mailbox", "list"])["registrations"]
                .as_array()
                .unwrap()
                .len()
                == 3
        },
        String::new,
    );
    let preview = admin.json(&["channel", "revoke-all", &identity]);
    assert_eq!(preview["targets"].as_array().unwrap().len(), 2);
    let applied = admin.json(&["channel", "revoke-all", &identity, "--apply"]);
    assert_eq!(
        applied["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|result| result["id"].is_string())
            .count(),
        2
    );
    let result = admin.json(&["mailbox", "list"]);
    let registrations = result["registrations"].as_array().unwrap();
    assert_eq!(registrations.len(), 3);
    assert!(registrations.iter().all(|registration| {
        registration["active"] == (registration["sponsor"] != identity.as_str())
    }));
    admin.json(&["mailbox", "remove", &channels[0], &text(&ready, "addr")]);
    admin.stop();
    admin.start();
    let result = admin.json(&["mailbox", "list"]);
    let registrations = result["registrations"].as_array().unwrap();
    assert_eq!(registrations.len(), 3);
    assert!(
        registrations
            .iter()
            .all(|registration| registration["active"] == false)
    );
    let retry = admin.json(&["channel", "revoke-all", &identity, "--apply"]);
    assert!(retry["results"].as_array().unwrap().is_empty());
    mailbox.stop();
    writer.stop();
    admin.stop();
}

#[test]
#[ignore = "requires AIRC_TEST_BEFORE_MAILBOX pointing to a pre-registration AiRC binary"]
fn earlier_daemon_syncs_ordinary_history_and_upgrades_its_journal() {
    let previous = std::path::PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_MAILBOX").expect("supply a pre-registration binary"),
    );
    let mut admin = Party::new("old-mailbox-admin");
    let mut writer = Party::new("new-mailbox-sponsor");
    admin.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    writer.start();
    let addr = text(&admin.json(&["daemon", "status"]), "addr");
    let channel = text(&admin.json(&["channel", "create", "mixed"]), "channel");
    let contact = text(&writer.json(&["identity", "show"]), "contact");
    admin.json(&["channel", "grant", &channel, &contact, "--role", "writer"]);
    writer.json(&["peer", "add", &addr]);
    writer.json(&["channel", "join", &channel]);
    admin.json(&["message", "send", &channel, "Previous build"]);
    writer.sees(&channel, &["Previous build"]);

    let mut mailbox = Mailbox::new();
    let ready = mailbox.start_with(&[&channel], &addr, &[]);
    let mailbox_addr = text(&ready, "addr");
    admin.json(&["mailbox", "allow", &channel, &mailbox_addr]);
    writer.json(&[
        "mailbox",
        "register",
        &channel,
        &mailbox_addr,
        &text(&ready, "peer_auth_key"),
    ]);
    let message = text(
        &writer.json(&["message", "send", &channel, "After registration"]),
        "id",
    );
    admin.sees(&channel, &["Previous build", "After registration"]);
    mailbox.holds(&mailbox_addr, &channel, &message);
    admin.stop();
    admin.start();
    admin.sees(&channel, &["Previous build", "After registration"]);
    mailbox.stop();
    writer.stop();
    admin.stop();
}

#[test]
#[ignore = "offline attachment recovery through a restarted keyless mailbox"]
fn benchmark_offline_attachment() {
    use airc_api::{
        api::{DaemonActivity, DaemonEventKind, Request, Written, op},
        attachment::Attachment,
    };
    let mut sender = Party::new("mail-send");
    let mut reader = Party::new("mail-read");
    let mut mailbox = Mailbox::new();
    sender.start();
    let dial = text(&sender.json(&["daemon", "status"]), "addr");
    let channel = text(&sender.json(&["channel", "create", "offline"]), "channel");
    let contact = text(&reader.json(&["identity", "show"]), "contact");
    sender.json(&["channel", "grant", &channel, &contact, "--history", "full"]);
    let address = mailbox.start(&channel, &dial);
    sender.json(&["mailbox", "allow", &channel, &address]);
    sender.json(&["peer", "add", &address]);
    let before: DaemonActivity = sender.call(&Request::DaemonActivity(op::DaemonActivity {
        after: None,
        participants: None,
    }));
    let input: Vec<_> = (0..airc_proto::limits::MAX_BLOB_BYTES)
        .map(|i| (i % 251) as u8)
        .collect();
    let start = Instant::now();
    let sent: Written = sender.call(
        &Attachment {
            channel: channel.clone(),
            text: "offline".into(),
            ..Default::default()
        }
        .request(&input),
    );
    let events: DaemonActivity = sender.call(&Request::DaemonActivity(op::DaemonActivity {
        after: Some(before.latest),
        participants: None,
    }));
    let ids: Vec<_> = events
        .events
        .iter()
        .filter_map(|row| match &row.event {
            DaemonEventKind::Recorded {
                message: Some(message),
                channel: Some(group),
                ..
            } if group == &channel => parse_message(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        ids.len(),
        input.len().div_ceil(airc_proto::limits::BLOB_CHUNK_BYTES) + 1
    );
    let group = parse_channel(&channel).unwrap();
    eventually(
        "mailbox did not retain all pieces",
        || {
            mailbox.replica(&address).is_some_and(|node| {
                ids.iter().all(|id| {
                    node.export(&group, id).is_some_and(|entry| {
                        Envelope::open(&entry, &Registry::default())
                            .unwrap()
                            .envelope
                            .has_body()
                    })
                })
            })
        },
        String::new,
    );
    let stored = start.elapsed();
    mailbox.stop();
    sender.stop();
    let restarted = mailbox.start(&channel, &dial);
    let catchup = Instant::now();
    reader.start();
    reader.json(&["peer", "add", &restarted]);
    reader.json(&["channel", "join", &channel]);
    let verified =
        super::attachment_profile::receive(&reader, &channel, &sent.id, &input, catchup, false);
    mailbox.stop();
    assert!(!mailbox.state.path().join("keys.json").exists());
    println!(
        "mailbox stored_us={} catchup_us={} storage_bytes={}",
        stored.as_micros(),
        verified.as_micros(),
        mailbox.status()["storage_bytes"]
    );
}
