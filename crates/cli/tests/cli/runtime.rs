use crate::common::{Party, command_output, pair};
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
fn daemon_check_reads_the_state_a_start_needs_and_changes_nothing() {
    let mut party = Party::new("check");
    // Before a first start there is no journal.
    assert_eq!(
        party.json(&["daemon", "check"]),
        json!({"journal_version": null, "reads_version": 19, "upgrade": false, "backup": null})
    );
    assert_eq!(
        party.plain(&["daemon", "check"], None),
        (
            "This build can start the daemon\nJournal: none yet\n".to_owned(),
            String::new(),
            0
        )
    );

    // While a daemon serves the directory, and after it stopped.
    party.start();
    let current = json!({
        "journal_version": 19, "reads_version": 19, "upgrade": false, "backup": null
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
        "This build can start the daemon\nJournal: format version 19\n"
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
