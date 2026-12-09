//! Offline delivery and local retention through the real CLI and iroh.

use std::process::{Command, Stdio};
use std::time::Instant;

use airc_api::text::{parse_channel, parse_message, parse_peer_addr};
use airc_crypto::{OsEntropy, Registry};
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
        assert!(self.process.is_none(), "mailbox already started");
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
        command
            .arg("--state-dir")
            .arg(self.state.path())
            .args([
                "--json",
                "mailbox",
                "run",
                "--channel",
                channel,
                "--peer",
                peer,
                "--no-relay",
            ])
            .env_remove("AIRC_LOG")
            .stdin(Stdio::null());
        let mut process = LineProcess::spawn(command);
        let line = process
            .read_before(Instant::now() + WAIT)
            .expect("waiting for the mailbox address");
        let result: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(result["ok"], true, "{result}");
        self.process = Some(process);
        text(&result["result"], "addr")
    }

    fn holds(&self, addr: &str, channel: &str, id: &str) {
        let deadline = Instant::now() + WAIT;
        let paths = Paths::at(self.state.path());
        let channel = parse_channel(channel).unwrap();
        let id = parse_message(id).unwrap();
        let peer = parse_peer_addr(addr).unwrap().peer;
        loop {
            if let Ok((_journal, contents)) = Journal::open(&paths) {
                let mut replica = Node::new_mailbox(
                    Registry::default(),
                    peer.clone(),
                    TransportKind::Iroh,
                    Box::new(OsEntropy),
                );
                if let Some(state) = contents.checkpoint {
                    replica.restore_checkpoint(&state).unwrap();
                }
                for entry in contents.records {
                    replica.restore(entry).unwrap();
                }
                if replica.export(&channel, &id).is_some() {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "mailbox did not store the entry");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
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
