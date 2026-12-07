//! Forwarding a message to another channel.

use serde_json::Value;

mod common;
use common::*;

#[test]
fn a_forward_names_its_original_without_copying_it() {
    let (alice, bob, work) = pair(("forward-a", "forward-b"));
    let secret = text(&alice.json(&["channel", "create", "secret"]), "channel");
    let plan = text(&alice.json(&["message", "send", &secret, "the plan"]), "id");
    let key = "0123456789abcdef0123456789abcdef";

    // Text, plain, and JSON forms, and a retry with the same key.
    let (out, err, status) = alice.plain(
        &[
            "message",
            "forward",
            &work,
            &secret,
            &plan,
            "for review",
            "--idem",
            key,
        ],
        None,
    );
    assert_eq!((err.as_str(), status), ("", 0));
    let id = out
        .strip_prefix("Forwarded ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap()
        .to_owned();
    assert_eq!(
        alice.plain(
            &[
                "--plain",
                "message",
                "forward",
                &work,
                &secret,
                &plan,
                "for review",
                "--idem",
                key,
            ],
            None,
        ),
        (format!("{id}\n"), String::new(), 0)
    );
    assert_eq!(
        text(
            &alice.json(&[
                "message",
                "forward",
                &work,
                &secret,
                &plan,
                "for review",
                "--idem",
                key,
            ]),
            "id"
        ),
        id
    );

    // Bob reads the reference and the comment; the original's text is not
    // in it, and Bob cannot read it.
    let page = bob.until(&["message", "history", &work], |page| {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id.as_str())
    });
    let forward = items(&page, "items")
        .into_iter()
        .find(|item| item["id"] == id.as_str())
        .unwrap();
    assert_eq!(
        (&forward["kind"], &forward["text"], &forward["forwarded"]),
        (
            &"forward".into(),
            &"for review".into(),
            &serde_json::json!({ "channel": secret, "message": plan })
        )
    );
    assert!(!page.to_string().contains("the plan"));
    let (history, _, _) = bob.plain(&["message", "history", &work], None);
    assert!(
        history.contains(&format!("[forward of {plan} in {secret}] for review")),
        "{history}"
    );
    assert_eq!(
        bob.error(&["message", "fetch", &secret, &plan]).0,
        "unknown_channel"
    );

    // Only a readable message with content is forwarded.
    assert_eq!(
        bob.error(&["message", "forward", &work, &secret, &plan]),
        ("unknown_channel".into(), 1)
    );
    let created = items(&alice.json(&["message", "history", &secret]), "items")[0]["id"].clone();
    let Value::String(created) = created else {
        unreachable!()
    };
    assert_eq!(
        alice.error(&["message", "forward", &work, &secret, &created]),
        ("not_found".into(), 1)
    );
}
