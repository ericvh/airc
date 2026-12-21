use std::fs;

use super::journal;
use crate::common::{Party, command_output, daemon_tempdir, pair, text};
use serde_json::json;

#[test]
fn daemon_activity_links_commits_to_loopback_receipts_without_copying_chat() {
    let mut local = Party::new("trace-empty");
    local.start();
    let activity = ["daemon", "activity"];
    assert_eq!(local.json(&activity)["events"], json!([]));
    assert_eq!(
        local.plain(&activity, None),
        ("No recent activity.\n".into(), String::new(), 0)
    );
    let (alice, bob, channel) = pair(("trace-a", "trace-b"));
    let sent = bob.json(&[
        "message",
        "send",
        &channel,
        "only the reader should see this",
    ]);
    let page = alice.until(&activity, |page| {
        page["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"]["message"] == sent["id"])
    });
    assert!(!page.to_string().contains("only the reader"));
    let events = page["events"].as_array().unwrap();
    let entry = events
        .iter()
        .find(|e| e["event"]["message"] == sent["id"])
        .unwrap();
    assert_eq!(entry["event"]["kind"], "chat");
    let received = entry["event"]["received"].as_u64().unwrap();
    let packet = events.iter().find(|e| e["sequence"] == received).unwrap();
    assert_eq!(packet["event"]["type"], "received");
    assert_eq!(packet["event"]["frame"], "envelopes");
    let after = entry["sequence"].as_u64().unwrap();
    let tail = alice.json(&["daemon", "activity", "--after", &after.to_string()]);
    assert_eq!(tail["run"], page["run"]);
    assert!(
        tail["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["sequence"].as_u64().unwrap() > after)
    );
    let observed = alice.json(&["daemon", "activity", "--participants"]);
    let participant = observed["participants"]["observations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["sequence"] == after)
        .unwrap();
    assert_eq!(participant["category"], "chat");
    assert_eq!(participant["channel"], channel);
    assert!(!observed.to_string().contains("only the reader"));
    let sender = bob.json(&activity);
    assert!(sender["events"].as_array().unwrap().iter().any(|entry| {
        entry["event"]["type"] == "sending"
            && entry["event"]["carried"]
                .as_array()
                .is_some_and(|ids| ids.contains(&sent["id"]))
    }));
    alice.json(&[
        "ignore",
        "add",
        sent["id"].as_str().unwrap(),
        "--channel",
        &channel,
    ]);
    let filtered = alice.json(&["daemon", "activity", "--participants"]);
    assert!(
        !filtered["participants"]["observations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["sequence"] == after)
    );
    let (out, err, code) = alice.plain(&["--plain", "daemon", "activity"], None);
    assert_eq!((err, code), (String::new(), 0));
    assert!(out.contains(&format!(
        "recorded envelope {}",
        sent["id"].as_str().unwrap()
    )));
    assert!(
        bob.json(&activity)["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"]["success"] == true)
    );
}

#[test]
fn the_change_counter_moves_with_entries_and_read_cursors() {
    let (alice, bob, channel) = pair(("changes-a", "changes-b"));
    let counter = |party: &Party, args: &[&str]| {
        let mut all = vec!["daemon", "changes"];
        all.extend_from_slice(args);
        party.json(&all)["generation"].as_u64().unwrap()
    };
    let first = counter(&alice, &[]);
    assert!(first >= 1);
    let (out, _, code) = alice.plain(&["daemon", "changes"], None);
    assert_eq!((out, code), (format!("Change counter: {first}\n"), 0));
    let (out, _, _) = alice.plain(&["--plain", "daemon", "changes"], None);
    assert_eq!(out, format!("{first}\n"));

    // Nothing changes: the wait runs out and the counter is the same.
    let started = std::time::Instant::now();
    let after = first.to_string();
    assert_eq!(counter(&alice, &["--after", &after, "--wait", "1"]), first);
    assert!(started.elapsed() >= std::time::Duration::from_millis(900));

    // A stored entry moves it, and so does a read cursor.
    alice.json(&["message", "send", &channel, "hello"]);
    let sent = counter(&alice, &[]);
    assert!(sent > first, "{sent} after {first}");
    let position = alice.json(&["message", "read", &channel])["items"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["position"]
        .as_u64()
        .unwrap();
    alice.json(&["message", "ack", &channel, &position.to_string()]);
    assert!(counter(&alice, &[]) > sent);

    // A waiting call returns when a peer's entry arrives.
    let current = counter(&bob, &[]).to_string();
    let command = bob.command(&[
        "--plain", "daemon", "changes", "--after", &current, "--wait", "30",
    ]);
    let waiter = std::thread::spawn(move || {
        let output = command_output(command, None).unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    alice.json(&["message", "send", &channel, "wake up"]);
    let woke: u64 = waiter.join().unwrap().trim().parse().unwrap();
    assert_ne!(woke.to_string(), current);
}

#[test]
fn a_stream_wait_wakes_when_the_stream_is_marked_unread() {
    let mut party = Party::new("stream-cursor-wake");
    party.start();
    let channel = text(&party.json(&["channel", "create", "cursor"]), "channel");
    let message = text(
        &party.json(&["message", "send", &channel, "read again"]),
        "id",
    );
    party.json(&["message", "read", &channel, "--ack"]);
    let command = party.command(&["--json", "message", "read", &channel, "--wait", "10"]);
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        send.send(command_output(command, None).unwrap()).unwrap();
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(receive.try_recv().is_err());
    party.json(&["message", "unread", &channel, &message]);

    let output = receive
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    reader.join().unwrap();
    assert!(output.status.success(), "{output:?}");
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["result"]["items"][0]["id"], message);
}

#[test]
fn daemon_check_flags_unattributed_temporary_files_without_reading_or_copying_them() {
    let party = Party::new("check-temporary");
    let names = [".tmpA2bc00", ".tmpz9ZY12"];
    for name in names.into_iter().rev().chain([
        ".tmpab123",
        ".tmpab12345",
        ".tmpab_123",
        ".airc-daemon-abc123",
    ]) {
        fs::write(party.dir.join(name), b"private data").unwrap();
    }
    fs::create_dir(party.dir.join(".tmpdir123")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(party.dir.join(names[0]), party.dir.join(".tmplnk123")).unwrap();

    assert_eq!(
        party.json(&["daemon", "check"]),
        json!({"journal_version": null, "reads_version": airc_store::VERSION, "upgrade": false, "backup": null,
            "temporary_files": {"state": names}})
    );
    assert_eq!(
        party.plain(&["daemon", "check"], None),
        (
            "Local file formats checked\nJournal: none yet\nTemporary files in the state directory: .tmpA2bc00, .tmpz9ZY12\nThese files may still be in use. Stop writers and verify ownership before cleanup.\n".to_owned(),
            String::new(),
            0
        )
    );
    assert_eq!(
        party.plain(&["--plain", "daemon", "check"], None),
        ("ok\n".to_owned(), String::new(), 0)
    );
    let copy = tempfile::tempdir().unwrap();
    party.json(&["daemon", "backup", "--to", copy.path().to_str().unwrap()]);
    for name in names {
        assert_eq!(fs::read(party.dir.join(name)).unwrap(), b"private data");
        assert!(!copy.path().join(name).exists());
    }
}

#[test]
fn daemon_check_reads_the_state_a_start_needs_and_changes_nothing() {
    let mut party = Party::new("check");
    // Before a first start there is no journal.
    assert_eq!(
        party.json(&["daemon", "check"]),
        json!({"journal_version": null, "reads_version": airc_store::VERSION, "upgrade": false, "backup": null})
    );
    assert_eq!(
        party.plain(&["daemon", "check"], None),
        (
            "Local file formats checked\nJournal: none yet\n".to_owned(),
            String::new(),
            0
        )
    );

    // While a daemon serves the directory, and after it stopped.
    party.start();
    let current = json!({
        "journal_version": airc_store::VERSION, "reads_version": airc_store::VERSION, "upgrade": false, "backup": null
    });
    assert_eq!(party.json(&["daemon", "check"]), current);
    assert_eq!(
        party.plain(&["--plain", "daemon", "check"], None),
        ("ok\n".to_owned(), String::new(), 0)
    );
    party.stop();
    assert_eq!(party.json(&["daemon", "check"]), current);
    assert_eq!(
        party.plain(&["daemon", "check"], None).0,
        format!(
            "Local file formats checked\nJournal: format version {}\n",
            airc_store::VERSION
        )
    );
    let files = |party: &Party| {
        let mut names: Vec<_> = std::fs::read_dir(&party.dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = files(&party);
    party.json(&["daemon", "check"]);
    assert_eq!(files(&party), before);

    // Each thing a start would refuse is refused here.
    std::fs::write(party.dir.join("daemon.yaml"), "version: 9\n").unwrap();
    assert_eq!(
        party.error(&["daemon", "check"]),
        ("invalid_settings".to_owned(), 1)
    );
    std::fs::remove_file(party.dir.join("daemon.yaml")).unwrap();
    let contacts = party.dir.join("owner-contacts.yaml");
    fs::write(&contacts, "version: 99\n").unwrap();
    for command in [
        &["daemon", "check"][..],
        &["daemon", "run", "--no-relay"][..],
    ] {
        let (reply, status) = party.raw(command);
        assert_eq!(status, 1);
        assert_eq!(reply["error"]["code"], "invalid_settings");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains("owner-contacts.yaml") && message.contains("version 99"));
    }
    assert_eq!(fs::read_to_string(&contacts).unwrap(), "version: 99\n");
    fs::remove_file(contacts).unwrap();
    for name in ["state.json", "subs.json", "profile.json"] {
        let path = party.dir.join(name);
        let newer = br#"{"version":100,"future_shape":true}"#;
        fs::write(&path, newer).unwrap();
        let (reply, status) = party.raw(&["daemon", "check"]);
        assert_eq!(status, 1);
        assert_eq!(reply["error"]["code"], "state_directory");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains(name) && message.contains("version 100"));
        assert_eq!(fs::read(&path).unwrap(), newer);
        fs::remove_file(&path).unwrap();
    }
    let journal = party.dir.join("journal.db");
    let held = std::fs::read(&journal).unwrap();
    std::fs::write(
        &journal,
        b"not a database, and long enough to be read as one",
    )
    .unwrap();
    assert_eq!(
        party.error(&["daemon", "check"]),
        ("state_directory".to_owned(), 1)
    );
    std::fs::write(&journal, held).unwrap();
    assert_eq!(party.json(&["daemon", "check"]), current);

    let empty = Party::uninitialized("check-empty");
    assert_eq!(
        empty.error(&["daemon", "check"]),
        ("not_initialized".to_owned(), 1)
    );
}

#[test]
fn startup_upgrades_legacy_keys_and_saved_state_with_history_intact() {
    let mut party = Party::new("legacy-start");
    party.start();
    let channel = text(&party.json(&["channel", "create", "kept"]), "channel");
    party.json(&["message", "send", &channel, "before the upgrade"]);
    let acknowledged = party.json(&["message", "read", &channel, "--ack"]);
    let position = acknowledged["items"].as_array().unwrap().last().unwrap()["position"].clone();
    let history = party.json(&["message", "read", &channel, "--after", "0"]);
    let before = party.json(&["daemon", "status"]);
    party.stop();

    let keys_path = party.dir.join("keys.json");
    let saved_path = party.dir.join("state.json");
    let read_json = |path: &std::path::Path| -> serde_json::Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    };
    let keys = read_json(&keys_path);
    let legacy_keys = json!({
        "suite": keys["suite"],
        "identity": keys["secrets"]["identity"],
        "kem": keys["secrets"]["kem"],
        "endpoint": keys["secrets"]["endpoint"],
    });
    let mut legacy_saved = read_json(&saved_path);
    let saved_version = legacy_saved
        .as_object_mut()
        .unwrap()
        .remove("version")
        .unwrap()
        .as_u64()
        .unwrap();
    assert_eq!(legacy_saved["cursors"][&channel], position);
    let files = [
        (
            &keys_path,
            "keys.json.v1",
            3,
            serde_json::to_vec_pretty(&legacy_keys).unwrap(),
        ),
        (
            &saved_path,
            "state.json.v1",
            saved_version,
            serde_json::to_vec_pretty(&legacy_saved).unwrap(),
        ),
    ];
    for (path, backup, _, bytes) in &files {
        fs::write(path, bytes).unwrap();
        assert!(!party.dir.join(backup).exists());
    }

    party.json(&["daemon", "check"]);
    for (path, backup, _, bytes) in &files {
        assert_eq!(&fs::read(path).unwrap(), bytes);
        assert!(!party.dir.join(backup).exists());
    }

    for _ in 0..2 {
        party.start();
        let status = party.json(&["daemon", "status"]);
        for field in ["identity", "contact", "endpoint", "channels"] {
            assert_eq!(status[field], before[field], "{field}");
        }
        assert_eq!(
            party.json(&["message", "read", &channel, "--after", "0"]),
            history
        );
        assert_eq!(
            party.json(&["message", "read", &channel])["items"],
            json!([])
        );
        party.stop();
        for (path, backup, version, bytes) in &files {
            assert_eq!(read_json(path)["version"], *version);
            assert_eq!(&fs::read(party.dir.join(backup)).unwrap(), bytes);
        }
    }
}

#[test]
fn startup_gives_version_2_keys_a_peer_authentication_key_and_keeps_it() {
    let mut party = Party::new("keys-v2-start");
    let keys_path = party.dir.join("keys.json");
    let mut keys: serde_json::Value =
        serde_json::from_slice(&fs::read(&keys_path).unwrap()).unwrap();
    keys["version"] = json!(2);
    keys.as_object_mut().unwrap().remove("peer_auth");
    keys["secrets"].as_object_mut().unwrap().remove("peer_auth");
    let original = serde_json::to_vec_pretty(&keys).unwrap();
    fs::write(&keys_path, &original).unwrap();
    let identity = text(&party.json(&["identity", "show"]), "identity");
    assert_eq!(fs::read(&keys_path).unwrap(), original);

    party.start();
    let key = text(&party.json(&["peer", "auth", "show"]), "key");
    party.stop();
    let upgraded: serde_json::Value =
        serde_json::from_slice(&fs::read(&keys_path).unwrap()).unwrap();
    assert_eq!(upgraded["version"], 3);
    assert_eq!(format!("0003:{}", text(&upgraded, "peer_auth")), key);
    assert_eq!(fs::read(party.dir.join("keys.json.v2")).unwrap(), original);
    assert_eq!(
        text(&party.json(&["identity", "show"]), "identity"),
        identity
    );

    party.start();
    assert_eq!(text(&party.json(&["peer", "auth", "show"]), "key"), key);
    party.stop();

    // Protecting the keys removes the backup that holds them in clear.
    let passphrase = party.dir.join("passphrase");
    fs::write(&passphrase, "backup removal\n").unwrap();
    let backup = party.dir.join("keys.json.v2");
    let protected = party.json(&[
        "identity",
        "protect",
        "--new-passphrase-file",
        passphrase.to_str().unwrap(),
    ]);
    assert_eq!(
        protected,
        json!({ "protected": true, "removed_backups": [backup] })
    );
    assert!(!backup.exists());
}

#[test]
fn a_newer_saved_state_is_refused_before_the_journal_is_created() {
    let party = Party::new("newer-state-start");
    let path = party.dir.join("state.json");
    let newer = br#"{"version":100,"future_shape":true}"#;
    fs::write(&path, newer).unwrap();

    let (reply, status) = party.raw(&["daemon", "run", "--no-relay", "--loopback"]);
    assert_eq!(status, 1);
    assert_eq!(reply["error"]["code"], "daemon_failed");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains("state.json") && message.contains("version 100"));
    assert_eq!(fs::read(&path).unwrap(), newer);
    assert!(!party.dir.join("journal.db").exists());
}

#[test]
fn a_backup_of_a_running_daemon_restores_entries_reminders_and_history_keys() {
    let (mut alice, mut bob, channel) = pair(("backup-admin", "backup-member"));
    alice.json(&["message", "send", &channel, "Kept in the archive"]);
    let mut carol = Party::new("backup-source");
    carol.start();
    let recipient = text(&carol.json(&["daemon", "status"]), "contact");
    let scratch = tempfile::tempdir().unwrap();
    let path = |name: &str| scratch.path().join(name).to_str().unwrap().to_owned();
    let archive = path("archive");
    alice.json(&[
        "channel",
        "history",
        "export",
        &channel,
        "--to",
        &archive,
        "--recipient",
        &recipient,
    ]);
    carol.json(&["channel", "history", "import", "--from", &archive]);
    assert_eq!(carol.chats(&channel), ["Kept in the archive"]);
    let own = text(&carol.json(&["channel", "create", "notes"]), "channel");
    let last = text(
        &carol.json(&["message", "send", &own, "Written just before the backup"]),
        "id",
    );
    let saved = carol.json(&["message", "save", &own, &last, "--remind-in", "3600"]);
    let remind_ms = saved["remind_ms"].as_u64().unwrap();

    // The daemon keeps running: the journal copy holds every committed
    // write, including those still in the write-ahead log.
    let root = daemon_tempdir("airc-backup-restored-", "state");
    let to = root.path().join("state");
    let to_text = to.to_str().unwrap().to_owned();
    let made = carol.json(&["daemon", "backup", "--to", &to_text]);
    assert_eq!(made["dir"], to_text.as_str());
    assert_eq!(made["journal_version"], airc_store::VERSION);
    let files: Vec<String> = made["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(files.first().map(String::as_str), Some("keys.json"));
    assert_eq!(files.last().map(String::as_str), Some("journal.db"));
    assert!(files.iter().any(|file| file == "state.json"), "{files:?}");
    assert!(files.iter().any(|file| file == "signing.json"), "{files:?}");
    assert_eq!(
        files
            .iter()
            .filter(|file| file.starts_with("history/"))
            .count(),
        1,
        "{files:?}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&to), 0o700);
        for file in &files {
            assert_eq!(mode(&to.join(file)), 0o600, "{file}");
        }
    }

    // A directory that holds anything is not written to; each output form.
    assert_eq!(
        carol.error(&["daemon", "backup", "--to", &to_text]),
        ("invalid_argument".to_owned(), 1)
    );
    let second = path("second");
    assert_eq!(
        carol.plain(&["daemon", "backup", "--to", &second], None),
        (
            format!(
                "Backed up {} to {second}\nFiles:   {}\nJournal: format version {}\n",
                carol.dir.display(),
                files.len(),
                airc_store::VERSION
            ),
            String::new(),
            0
        )
    );
    let third = path("third");
    assert_eq!(
        carol.plain(&["--plain", "daemon", "backup", "--to", &third], None),
        (format!("{third}\n"), String::new(), 0)
    );
    let empty = Party::uninitialized("backup-empty");
    assert_eq!(
        empty.error(&["daemon", "backup", "--to", &path("none")]),
        ("not_initialized".to_owned(), 1)
    );

    // Restored with every original peer offline: the last entry, the
    // reminder, and the imported history keys.
    carol.stop();
    alice.stop();
    bob.stop();
    let mut restored = Party::at(root, to);
    restored.start();
    // The journal copy is a new file: the restored daemon starts held
    // (ADR 0037) and reads as before.
    let hold = restored.json(&["daemon", "status"])["signing_hold"].clone();
    assert_eq!(hold["reason"], "moved");
    assert_eq!(
        restored.error(&["message", "send", &own, "After the restore"]),
        ("signing_held".to_owned(), 1)
    );
    assert_eq!(restored.chats(&own), ["Written just before the backup"]);
    let later = restored.json(&["message", "later"]);
    assert_eq!(
        (
            &later["items"][0]["message"],
            &later["items"][0]["remind_ms"]
        ),
        (&last.into(), &remind_ms.into())
    );
    assert_eq!(restored.chats(&channel), ["Kept in the archive"]);
}

struct Deletion {
    owner: Party,
    group: String,
    live: String,
    message: String,
    proof: std::path::PathBuf,
}

fn prepared_deletion() -> Deletion {
    let mut owner = Party::new("delete");
    owner.start();
    let group = text(&owner.json(&["channel", "create", "Retiring"]), "channel");
    let live = text(&owner.json(&["channel", "create", "Keeping"]), "channel");
    let save = |channel: &str, body: &str| {
        let id = text(&owner.json(&["message", "send", channel, body]), "id");
        owner.json(&["message", "save", channel, &id]);
        id
    };
    let message = save(&group, "Before deletion");
    save(&live, "Unrelated");
    let proof = crate::common::approve_deletion(&mut owner, &group);
    let desktop = json!({
        "version": airc_state::settings::desktop::VERSION,
        "countdowns": [
            {"at_ms": 60000, "channel": group, "text": "Retiring countdown"},
            {"at_ms": 60001, "channel": live, "text": "Keeping countdown"}
        ]
    });
    fs::write(owner.dir.join("gui.yaml"), desktop.to_string()).unwrap();
    Deletion {
        owner,
        group,
        live,
        message,
        proof,
    }
}

#[test]
fn backup_racing_deletion_cannot_copy_a_partly_purged_group() {
    use crate::common::{submit_deletion, succeeded};
    use std::sync::Barrier;

    let Deletion {
        mut owner,
        group,
        live,
        proof,
        ..
    } = prepared_deletion();
    owner.start();
    let lock = airc_state::upgrade::lock(&owner.dir.join("gui.yaml.lock")).unwrap();

    // A desktop writer alone permits backup. After deletion the same
    // writer holds purge pending until both commands have returned.
    let before = Party::uninitialized("backup-before");
    owner.json(&["daemon", "backup", "--to", before.dir.to_str().unwrap()]);
    assert_snapshot(&before, &group, &live, false);

    let mut racing = Party::uninitialized("backup-racing");
    let backup = ["daemon", "backup", "--to", racing.dir.to_str().unwrap()];
    let start = Barrier::new(2);
    let (answer, digest) = std::thread::scope(|scope| {
        let copy = scope.spawn(|| {
            start.wait();
            owner.raw(&backup)
        });
        start.wait();
        let digest = submit_deletion(&owner, &group, &proof);
        (copy.join().unwrap(), digest)
    });
    let lifecycle = ["channel", "lifecycle", &group];
    assert_eq!(owner.json(&lifecycle)["purge"], "pending");
    let mut restored = Party::uninitialized("backup-retry");
    let retry = ["daemon", "backup", "--to", restored.dir.to_str().unwrap()];
    assert_purge_refusal(owner.raw(&retry), &restored);
    owner.stop();
    assert_purge_refusal(owner.raw(&retry), &restored);

    if answer.1 == 0 {
        assert_eq!(
            succeeded(answer, backup)["dir"],
            racing.dir.to_str().unwrap()
        );
        assert_snapshot(&racing, &group, &live, false);
        racing.start();
        assert_eq!(racing.json(&lifecycle)["state"], "open");
        assert_eq!(racing.chats(&group), ["Before deletion"]);
        assert_eq!(racing.chats(&live), ["Unrelated"]);
        racing.stop();
    } else {
        assert_purge_refusal(answer, &racing);
    }

    drop(lock);
    owner.start();
    owner.until(&lifecycle, |s| s["purge"] == "complete");
    owner.json(&retry);
    owner.stop();
    assert_snapshot(&restored, &group, &live, true);
    restored.start();
    let status = restored.json(&lifecycle);
    assert_eq!(status["state"], "deleted");
    assert_eq!(status["proof"], digest);
    assert_eq!(status["purge"], "complete");
    assert_eq!(
        restored.error(&["message", "read", &group]),
        ("deleted_channel".into(), 1)
    );
    assert_eq!(restored.chats(&live), ["Unrelated"]);
}

fn assert_purge_refusal((value, exit): (serde_json::Value, i32), destination: &Party) {
    assert_eq!(exit, 1, "{value}");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["code"], "history_purge_pending");
    assert_eq!(value["error"]["retryable"], true);
    assert!(!destination.dir.try_exists().unwrap());
}

// Check the journal, saved messages and desktop settings before startup
// can repair an inconsistent copy.
fn assert_snapshot(copy: &Party, group: &str, live: &str, deleted: bool) {
    let paths = airc_state::Paths::at(&copy.dir);
    let (tombstones, pending) = airc_daemon::state::Journal::inspect_history_purge(&paths).unwrap();
    assert!(!pending);
    assert_eq!(
        tombstones.contains(&airc_api::text::parse_channel(group).unwrap()),
        deleted
    );
    assert_managed_files(&paths, group, live, deleted);
}

fn assert_managed_files(paths: &airc_state::Paths, group: &str, live: &str, deleted: bool) {
    let saved = airc_daemon::state::Saved::load(paths).unwrap();
    assert_eq!(saved.later.len(), 1);
    let messages = saved.later.values().next().unwrap();
    assert_eq!(
        messages.get(group).map(|items| items.len()),
        (!deleted).then_some(1)
    );
    assert_eq!(messages[live].len(), 1);
    let desktop = fs::read_to_string(paths.gui_settings()).unwrap();
    assert_eq!(desktop.contains("Retiring countdown"), !deleted);
    assert!(desktop.contains("Keeping countdown"));
}

#[test]
fn deletion_interrupted_before_receipt_commit_keeps_the_group_open() {
    interrupt_deletion("lifecycle_receipt_committing", false);
}

#[test]
fn deletion_interrupted_after_receipt_commit_resumes_without_a_marker() {
    interrupt_deletion("lifecycle_receipt_committed", true);
}

#[test]
fn deletion_interrupted_after_checkpoint_resumes_before_compaction() {
    interrupt_deletion("history_purge_checkpointed", true);
}

fn interrupt_deletion(event: &str, committed: bool) {
    use crate::cases::crash;
    use airc_api::text::{hex, parse_channel};
    use airc_crypto::Registry;
    use airc_daemon::state::Journal;
    use airc_proto::lifecycle::LifecycleProofRef;

    let Deletion {
        mut owner,
        group,
        live,
        message,
        proof,
    } = prepared_deletion();
    let paths = airc_state::Paths::at(&owner.dir);
    let id = parse_channel(&group).unwrap();
    let reference =
        LifecycleProofRef::new(id.clone(), &fs::read(&proof).unwrap(), &Registry::default())
            .unwrap();
    let digest = hex(&reference.digest.bytes);
    let ciphertext = journal::chat_ciphertext(&paths, &message);
    assert_snapshot(&owner, &group, &live, false);
    crash::start(&mut owner, event, None);
    assert_eq!(
        owner.error(&[
            "channel",
            "delete",
            &group,
            "--proof",
            proof.to_str().unwrap(),
            "--confirm",
            &group
        ]),
        ("connection_failed".into(), 1)
    );
    assert_eq!(owner.daemon_exit().code(), Some(crash::STOPPED));

    // Inspect the stopped journal before daemon startup can finish the sweep.
    assert!(contains_chat(&paths, &ciphertext));
    let (deleted, pending) = Journal::inspect_history_purge(&paths).unwrap();
    assert_eq!(deleted.contains(&id), committed);
    assert_eq!(pending, committed);
    if committed {
        let copy = Party::uninitialized("interrupted-backup");
        let backup = ["daemon", "backup", "--to", copy.dir.to_str().unwrap()];
        assert_purge_refusal(owner.raw(&backup), &copy);
    }

    let lifecycle = ["channel", "lifecycle", &group];
    let read = ["message", "read", &group];
    let lock = airc_state::upgrade::lock(&owner.dir.join("gui.yaml.lock")).unwrap();
    owner.start();
    if committed {
        let status = owner.json(&lifecycle);
        assert_eq!(status["state"], "deleted");
        assert_eq!(status["proof"], digest);
        assert_eq!(status["purge"], "pending");
        assert_eq!(owner.error(&read), ("deleted_channel".into(), 1));
    } else {
        assert_eq!(owner.json(&lifecycle)["state"], "open");
        assert_eq!(owner.chats(&group), ["Before deletion"]);
        assert_managed_files(&paths, &group, &live, false);
    }
    assert_eq!(owner.chats(&live), ["Unrelated"]);
    drop(lock);
    if !committed {
        assert_eq!(
            crate::common::submit_deletion(&owner, &group, &proof),
            digest
        );
    }
    let status = owner.until(&lifecycle, |s| s["purge"] == "complete");
    assert_eq!(status["proof"], digest);
    assert_managed_files(&paths, &group, &live, true);
    assert!(!contains_chat(&paths, &ciphertext));
    assert_eq!(owner.error(&read), ("deleted_channel".into(), 1));
    owner.stop();
    assert_snapshot(&owner, &group, &live, true);
    owner.start();
    let reopened = owner.json(&lifecycle);
    assert_eq!(reopened["proof"], digest);
    assert_eq!(reopened["purge"], "complete");
    assert_eq!(owner.error(&read), ("deleted_channel".into(), 1));
    assert_eq!(owner.chats(&live), ["Unrelated"]);
}

fn contains_chat(paths: &airc_state::Paths, ciphertext: &[u8]) -> bool {
    assert!(ciphertext.len() >= 16);
    journal::any_file(paths, |file| {
        ciphertext
            .windows(16)
            .any(|part| file.windows(16).any(|window| window == part))
    })
}

#[cfg(unix)]
mod daemonize {
    use crate::common::{Party, WAIT, eventually};
    use airc_api::api::Request;
    use serde_json::json;

    const RUN: &[&str] = &[
        "daemon",
        "run",
        "--daemonize",
        "--no-relay",
        "--loopback",
        "--no-input",
    ];

    struct Detached(Party);

    impl Drop for Detached {
        fn drop(&mut self) {
            let _ = self.0.call_result(&Request::Stop);
        }
    }

    fn stop(party: &Party) {
        party.json(&["daemon", "stop"]);
        let socket = party.dir.join("daemon.sock");
        eventually(
            "waiting for detached daemon shutdown",
            || !socket.exists(),
            || format!("{} still exists", socket.display()),
        );
    }

    #[test]
    fn releases_pipes_and_is_ready_when_launcher_exits() {
        let detached = Detached(Party::new("background"));
        let party = &detached.0;
        // A surviving child holding either pipe open would hang a caller
        // that captures the launcher's output, even after a successful exit.
        let output = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut launch = tokio::process::Command::from(party.command(RUN));
                launch.kill_on_drop(true).stdin(std::process::Stdio::null());
                tokio::time::timeout(WAIT, launch.output())
                    .await
                    .expect("launcher did not release its pipes")
                    .unwrap()
            });
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(output.stdout, b"Daemon started\n");
        assert!(party.json(&["daemon", "status"])["contact"].is_string());
        let activity = ["daemon", "activity"];
        let run = party.json(&activity)["run"].clone();
        assert!(!run.is_null());
        assert_eq!(party.error(RUN), ("daemon_already_running".into(), 1));
        assert_eq!(party.json(&activity)["run"], run);
        stop(party);
    }

    #[test]
    fn reports_startup_errors_and_honors_output_modes() {
        let missing = Detached(Party::uninitialized("missing"));
        assert_eq!(missing.0.error(RUN), ("not_initialized".into(), 1));
        let detached = Detached(Party::new("json"));
        assert_eq!(detached.0.json(RUN), json!({}));
        stop(&detached.0);
        for (flag, expected) in [("--quiet", ""), ("--plain", "Daemon started\n")] {
            let detached = Detached(Party::new("output"));
            let args = [&[flag][..], RUN].concat();
            assert_eq!(
                detached.0.plain(&args, None),
                (expected.into(), String::new(), 0)
            );
            stop(&detached.0);
        }
    }
}
