use crate::common::{pair, text};

#[test]
fn activity_pages_and_marks_entries_seen_across_restart() {
    let (mut alice, bob, channel) = pair(("activity-a", "activity-b"));
    let identity = text(&alice.json(&["daemon", "status"]), "identity");
    for message in ["activity first", "activity second"] {
        bob.json(&["message", "send", &channel, message, "--mention", &identity]);
        alice.until(&["activity", "--kind", "mention"], |value| {
            value["items"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["target"]["preview"] == message))
        });
    }
    let first = alice.json(&["activity", "--unread", "--limit", "1"]);
    assert_eq!(first["unread"], 2);
    let cursor = &first["next"];
    assert!(!cursor.is_null());
    let (plain, _, code) = alice.plain(&["--plain", "activity", "--unread", "--limit", "1"], None);
    assert_eq!(code, 0);
    let cursor = plain.split('\t').next().unwrap();
    let second = alice.json(&["activity", "--unread", "--before", cursor]);
    let rows = second["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let event = rows[0]["cursor"]["event"].as_str().unwrap();
    assert_eq!(alice.json(&["activity", "read", event])["marked"], 1);
    assert_eq!(alice.json(&["activity", "read", event])["marked"], 0);
    assert_eq!(alice.json(&["message", "read", &channel])["cursor"], 0);

    alice.stop();
    alice.start();
    assert_eq!(alice.json(&["activity", "--unread"])["unread"], 1);
    assert_eq!(
        alice.json(&["activity", "read", "--through", cursor])["marked"],
        1
    );
    assert_eq!(alice.json(&["activity", "--unread"])["unread"], 0);
    assert!(
        alice.json(&["message", "mentions"])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}
