use std::fs;

use crate::common::{Party, command_output, pair, text};
use serde_json::json;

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
fn daemon_check_reads_the_state_a_start_needs_and_changes_nothing() {
    let mut party = Party::new("check");
    // Before a first start there is no journal.
    assert_eq!(
        party.json(&["daemon", "check"]),
        json!({"journal_version": null, "reads_version": 28, "upgrade": false, "backup": null})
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
        "journal_version": 28, "reads_version": 28, "upgrade": false, "backup": null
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
        "Local file formats checked\nJournal: format version 28\n"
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
    legacy_saved.as_object_mut().unwrap().remove("version");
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
            5,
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
