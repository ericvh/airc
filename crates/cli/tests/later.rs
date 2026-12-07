//! Messages saved for later, and their reminders.

use std::time::{Duration, Instant};

use serde_json::Value;

mod common;
use common::*;

#[test]
fn saved_messages_are_listed_and_their_reminders_wake_a_waiting_client() {
    let mut alice = Party::new("later");
    alice.start();
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    let first = text(&alice.json(&["message", "send", &channel, "first"]), "id");
    let second = text(&alice.json(&["message", "send", &channel, "second"]), "id");

    // Nothing saved: an empty list in every form.
    assert_eq!(
        alice.json(&["message", "later"]),
        serde_json::json!({ "items": [], "more": false })
    );
    assert_eq!(
        alice.plain(&["--plain", "message", "later"], None),
        (String::new(), String::new(), 0)
    );

    // Saved without a reminder.
    let saved = alice.json(&["message", "save", &channel, &first]);
    assert_eq!(
        (&saved["message"], &saved["saved"], &saved["remind_ms"]),
        (&first.clone().into(), &true.into(), &Value::Null)
    );
    let saved_ms = saved["saved_ms"].as_u64().unwrap();
    assert_eq!(
        alice.plain(&["message", "save", &channel, &first], None),
        (format!("Saved {first} for later\n"), String::new(), 0)
    );
    // Saving again keeps the time it was first saved.
    assert_eq!(
        alice.json(&["message", "save", &channel, &first])["saved_ms"],
        saved_ms
    );
    let listed = alice.json(&["message", "later"]);
    let item = &listed["items"][0];
    assert_eq!(
        (
            &item["channel"],
            &item["message"],
            &item["due"],
            &item["entry"]["text"]
        ),
        (
            &channel.clone().into(),
            &first.clone().into(),
            &false.into(),
            &"first".into()
        )
    );
    assert_eq!(
        alice.plain(&["--plain", "message", "later"], None).0,
        format!("{channel}\t{first}\t{saved_ms}\t-\tno\tfirst\n")
    );

    // A reminder one second away wakes a waiting client, and keeps it
    // awake until it is changed.
    let reminded = alice.json(&["message", "save", &channel, &second, "--remind-in", "1"]);
    let remind_ms = reminded["remind_ms"].as_u64().unwrap();
    assert_eq!(
        alice
            .plain(&["--plain", "message", "save", &channel, &first], None)
            .0,
        format!("{first}\tyes\t-\n")
    );
    let started = Instant::now();
    let woken = alice.json(&["message", "wait", "--timeout", "30"]);
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(woken["items"], Value::Array(vec![]));
    assert_eq!(
        (
            &woken["reminders"][0]["message"],
            &woken["reminders"][0]["due"]
        ),
        (&second.clone().into(), &true.into())
    );
    let (text_out, _, status) = alice.plain(&["message", "wait"], None);
    assert_eq!(status, 0);
    assert!(
        text_out.starts_with(&format!("{channel}  reminder  ")) && text_out.contains("second"),
        "{text_out}"
    );
    // The due reminder comes first.
    let listed = alice.json(&["message", "later"]);
    assert_eq!(
        items(&listed, "items")
            .iter()
            .map(|item| (item["message"].clone(), item["remind_ms"].clone()))
            .collect::<Vec<_>>(),
        [
            (second.clone().into(), remind_ms.into()),
            (first.clone().into(), Value::Null)
        ]
    );
    assert_eq!(
        alice.json(&["message", "later", "--limit", "1"])["more"],
        true
    );

    // Taken off the list, it wakes nobody.
    assert_eq!(
        alice.plain(&["message", "save", &channel, &second, "--remove"], None),
        (format!("Removed {second} from later\n"), String::new(), 0)
    );
    assert_eq!(
        alice.json(&["message", "wait"]),
        serde_json::json!({ "items": [] })
    );
    // Removing what is not saved changes nothing.
    assert_eq!(
        alice.json(&["message", "save", &channel, &second, "--remove"])["saved"],
        false
    );
    assert_eq!(items(&alice.json(&["message", "later"]), "items").len(), 1);

    // Errors.
    let last = if first.ends_with('0') { '1' } else { '0' };
    let unknown = format!("{}{last}", &first[..first.len() - 1]);
    assert_eq!(
        alice.error(&["message", "save", &channel, &unknown]),
        ("not_found".into(), 1)
    );
    assert_eq!(
        alice.error(&["message", "later", "--limit", "0"]),
        ("invalid_argument".into(), 1)
    );
}
