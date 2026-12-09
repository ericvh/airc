//! Edits, retractions, moderation notices, and the channel policy.

use airc_api::text::short;
use serde_json::Value;

use crate::common::{pair, text};

/// The entry `id` in the `items` of a read result, if listed.
fn entry<'a>(read: &'a Value, id: &str) -> Option<&'a Value> {
    read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
}

/// How edits, a retraction, or a moderation notice revised `id` in a read
/// result, if they did: the returned entry, which carries `edited`,
/// `retraction`, or `notice`, else the change listed for an earlier entry.
fn change<'a>(read: &'a Value, id: &str) -> Option<&'a Value> {
    let revised = |value: &Value| {
        ["edited", "retraction", "notice"]
            .iter()
            .any(|field| !value[field].is_null())
    };
    entry(read, id).filter(|item| revised(item)).or_else(|| {
        read["changes"]
            .as_array()?
            .iter()
            .find(|change| change["message"] == id)
    })
}

#[test]
fn an_author_edits_a_message_and_readers_see_the_latest_revision() {
    let (mut alice, mut bob, channel) = pair(("edit-alice", "edit-bob"));
    let message = text(&bob.json(&["message", "send", &channel, "helo"]), "id");
    let read = ["message", "read", &channel, "--after", "0"];
    alice.until(&read, |value| entry(value, &message).is_some());

    let edit = [
        "message",
        "edit",
        &channel,
        &message,
        "hello",
        "--idem",
        "00000000000000000000000000000071",
    ];
    let written = bob.json(&edit);
    // A retry with the same key writes once.
    assert_eq!(bob.json(&edit), written);
    let revision = text(&written, "id");
    let (out, stderr, status) = bob.plain(&edit, None);
    assert_eq!(
        (out, stderr, status),
        (format!("Edited with {revision}\n"), String::new(), 0)
    );
    let (out, _, _) = bob.plain(
        &[
            "--plain",
            "message",
            "edit",
            &channel,
            &message,
            "hello",
            "--idem",
            "00000000000000000000000000000071",
        ],
        None,
    );
    assert_eq!(out, format!("{revision}\n"));

    let seen = alice.until(&read, |value| {
        entry(value, &message).is_some_and(|item| item["text"] == "hello")
    });
    let listed = change(&seen, &message).unwrap();
    // A returned entry carries its own revision: `changes` lists only
    // earlier entries.
    assert!(seen["changes"].is_null(), "{seen}");
    assert_eq!(listed["edited"]["revision"], revision);
    assert_eq!(listed["edited"]["edits"], 1);
    // The edit itself is no entry of the stream.
    assert!(entry(&seen, &revision).is_none());
    let (out, _, status) = alice.plain(&read, None);
    assert_eq!(status, 0);
    let line = out.lines().find(|line| line.contains("hello")).unwrap();
    assert!(line.ends_with("hello (edited)"), "{line}");

    let revisions = alice.json(&["message", "revisions", &channel, &message]);
    let texts: Vec<&str> = revisions["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["helo", "hello"]);
    let (out, _, _) = alice.plain(
        &["--plain", "message", "revisions", &channel, &message],
        None,
    );
    assert_eq!(out.lines().count(), 2);
    assert!(out.lines().last().unwrap().ends_with("\thello"));

    assert_eq!(
        alice.error(&["message", "edit", &channel, &message, "not mine"]),
        ("not_editable".to_owned(), 1)
    );
    assert_eq!(
        alice.error(&["message", "revisions", &channel, &revision]),
        ("not_found".to_owned(), 1)
    );

    // The policy: shown, then set by the admin, refused to a writer.
    let (out, _, _) = alice.plain(&["channel", "policy", &channel], None);
    assert_eq!(out, "Edits allowed, operator retraction denied\n");
    assert_eq!(
        bob.error(&["channel", "policy", &channel, "--edits", "off"]),
        ("rejected".to_owned(), 1)
    );
    let set_policy = [
        "channel",
        "policy",
        &channel,
        "--edits",
        "off",
        "--idem",
        "00000000000000000000000000000073",
    ];
    let set = alice.json(&set_policy);
    assert_eq!(alice.json(&set_policy), set);
    let policy = text(&set, "id");
    let (out, _, _) = alice.plain(&set_policy, None);
    assert_eq!(out, format!("Set with {policy}\n"));
    let read = alice.json(&["channel", "policy", &channel]);
    assert_eq!(read["edits"], false);
    assert_eq!(read["operator_retraction"], false);
    let (out, _, _) = alice.plain(&["--plain", "channel", "policy", &channel], None);
    assert_eq!(out, "no\tno\n");
    bob.until(&["channel", "policy", &channel], |value| {
        value["edits"] == false
    });
    assert_eq!(
        bob.error(&["message", "edit", &channel, &message, "again"]),
        ("not_editable".to_owned(), 1)
    );
    assert!(policy.starts_with("msg:"));
    alice.stop();
    bob.stop();
}

#[test]
fn a_moderation_notice_reaches_the_authors_direct_channel() {
    let (mut alice, mut bob, channel) = pair(("notice-alice", "notice-bob"));
    let spam = text(&bob.json(&["message", "send", &channel, "buy now"]), "id");
    let read = ["message", "read", &channel, "--after", "0"];
    alice.until(&read, |value| entry(value, &spam).is_some());
    assert_eq!(
        bob.error(&["message", "retract", &channel, "msg:00"]),
        ("invalid_argument".to_owned(), 1)
    );

    let retract = [
        "message",
        "retract",
        &channel,
        &spam,
        "--reason",
        "spam",
        "--reason-text",
        "advertising",
        "--idem",
        "00000000000000000000000000000072",
    ];
    let retracted = alice.json(&retract);
    assert_eq!(alice.json(&retract)["id"], retracted["id"]);
    assert_eq!(retracted["kind"], "moderation");
    let bob_identity = text(&bob.json(&["identity", "show"]), "identity");
    assert_eq!(retracted["notice"]["recipient"], bob_identity);
    let notice = text(&retracted["notice"], "sent");
    let (out, _, _) = alice.plain(&retract, None);
    assert_eq!(
        out,
        format!(
            "Retracted with {}; told {} with {notice}\n",
            text(&retracted, "id"),
            short(&bob_identity)
        )
    );
    assert_eq!(
        alice.error(&["message", "retract", &channel, &spam]),
        ("not_retractable".to_owned(), 1)
    );

    // The author's replica keeps the position without the content.
    let gone = bob.until(&read, |value| {
        change(value, &spam).is_some_and(|change| !change["retraction"].is_null())
    });
    assert_eq!(entry(&gone, &spam).unwrap()["kind"], "retracted");
    assert_eq!(entry(&gone, &spam).unwrap()["text"], "");
    // The reason was not made public.
    assert!(change(&gone, &spam).unwrap()["retraction"]["reason"].is_null());

    let alice_identity = text(&alice.json(&["identity", "show"]), "identity");
    let direct = text(
        &bob.json(&["channel", "direct", &alice_identity]),
        "channel",
    );
    let notified = bob.until(&["message", "read", &direct, "--after", "0"], |value| {
        entry(value, &notice).is_some()
    });
    let listed = change(&notified, &notice).unwrap();
    assert_eq!(listed["notice"]["channel"], channel);
    assert_eq!(listed["notice"]["message"], spam);
    assert_eq!(listed["notice"]["reason"]["code"], "spam");
    assert_eq!(listed["notice"]["reason"]["text"], "advertising");
    assert_eq!(
        entry(&notified, &notice).unwrap()["kind"],
        "moderation_notice"
    );
    assert_eq!(
        entry(&notified, &notice).unwrap()["text"],
        format!("reports retracting {spam} in {channel}: spam: advertising")
    );
    // A writer has no authority over the admin's messages.
    let admins = text(&alice.json(&["message", "send", &channel, "rules"]), "id");
    bob.until(&read, |value| entry(value, &admins).is_some());
    assert_eq!(
        bob.error(&["message", "retract", &channel, &admins]),
        ("not_retractable".to_owned(), 1)
    );
    alice.stop();
    bob.stop();
}

#[test]
fn a_hidden_retraction_of_a_thread_head_shows_a_placeholder() {
    let (mut alice, mut bob, channel) = pair(("hidden-alice", "hidden-bob"));
    let lone = text(&bob.json(&["message", "send", &channel, "lone"]), "id");
    let head = text(&bob.json(&["message", "send", &channel, "head"]), "id");
    let read = ["message", "read", &channel, "--after", "0"];
    alice.until(&read, |value| entry(value, &head).is_some());
    let reply = text(
        &alice.json(&["message", "send", &channel, "--reply-to", &head, "answer"]),
        "id",
    );
    bob.until(&read, |value| entry(value, &reply).is_some());
    for target in [&lone, &head] {
        alice.json(&[
            "message",
            "retract",
            &channel,
            target,
            "--hidden",
            "--reason",
            "off-topic",
            "--public",
        ]);
    }
    let after = bob.until(&read, |value| {
        change(value, &head).is_some() && entry(value, &lone).is_none()
    });
    let retraction = &change(&after, &head).unwrap()["retraction"];
    assert_eq!(retraction["visibility"], "hidden");
    assert_eq!(retraction["kind"], "moderation");
    assert_eq!(retraction["reason"]["code"], "off-topic");
    let alice_identity = text(&alice.json(&["identity", "show"]), "identity");
    assert_eq!(retraction["by"], alice_identity);

    let (out, stderr, status) = bob.plain(&read, None);
    assert_eq!((stderr.as_str(), status), ("", 0));
    assert!(
        out.lines().any(|line| line.ends_with(&format!(
            "[retracted by {}] (off-topic)",
            short(&alice_identity)
        ))),
        "{out}"
    );
    assert!(!out.contains("lone") && !out.contains("head"));
    // The thread keeps its head.
    let thread = bob.json(&["message", "thread", &channel, &reply]);
    assert_eq!(thread["root"]["id"], head);
    assert_eq!(thread["replies"][0]["id"], reply);
    alice.stop();
    bob.stop();
}

#[test]
fn a_reader_with_a_cursor_learns_of_later_edits_and_retractions() {
    let (mut alice, mut bob, channel) = pair(("cursor-alice", "cursor-bob"));
    let message = text(&bob.json(&["message", "send", &channel, "first"]), "id");
    let ack = ["message", "read", &channel, "--ack"];
    alice.until(&ack, |value| entry(value, &message).is_some());
    let read = ["message", "read", &channel];
    assert!(change(&alice.json(&read), &message).is_none());

    bob.json(&["message", "edit", &channel, &message, "first, fixed"]);
    let edited = alice.until(&read, |value| change(value, &message).is_some());
    assert_eq!(edited["items"], serde_json::json!([]));
    let listed = change(&edited, &message).unwrap();
    assert!(!listed["edited"].is_null());
    assert!(edited["next"].as_u64().unwrap() > edited["cursor"].as_u64().unwrap());
    alice.json(&["message", "read", &channel, "--ack"]);

    alice.json(&["message", "retract", &channel, &message, "--reason", "spam"]);
    // A waiting read returns as soon as the retraction is held.
    let started = std::time::Instant::now();
    let waited = bob.until(&["message", "read", &channel, "--wait", "20"], |value| {
        change(value, &message).is_some_and(|change| !change["retraction"].is_null())
    });
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    assert_eq!(
        change(&waited, &message).unwrap()["retraction"]["kind"],
        "moderation"
    );
    alice.stop();
    bob.stop();
}
