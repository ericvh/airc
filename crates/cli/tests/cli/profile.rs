//! Profiles, statuses, and avatars.

use std::fs;

use serde_json::{Value, json};

use crate::common::*;

/// A PNG of `len` bytes: the signature, then zeros. The daemon checks the
/// signature only.
fn png(len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(len, 0);
    bytes
}

fn identity(party: &Party) -> String {
    text(&party.json(&["daemon", "status"]), "identity")
}

#[test]
fn a_profile_reaches_every_channel_and_channels_joined_later() {
    let (mut alice, bob, channel) = pair(("profile-a", "profile-b"));
    let alice_id = identity(&alice);

    // Nothing set: nothing to publish.
    let empty = alice.json(&["profile", "show"]);
    assert_eq!(
        (&empty["card"], &empty["status"], &empty["pending"]),
        (&Value::Null, &Value::Null, &json!(0))
    );
    let (out, _, code) = alice.plain(&["profile", "show"], None);
    assert_eq!(
        (out.as_str(), code),
        (
            "No card set\nNo status\nPublished in 1 channel, 0 pending\n",
            0
        )
    );

    let avatar = png(9_000);
    let file = alice.dir.join("me.png");
    fs::write(&file, &avatar).unwrap();
    let set = alice.json(&[
        "profile",
        "set",
        "--name",
        "Alice",
        "--about",
        "runs the channel",
        "--avatar",
        file.to_str().unwrap(),
    ]);
    assert_eq!(
        (
            &set["card"]["display_name"],
            &set["published"],
            &set["pending"]
        ),
        (&"Alice".into(), &json!(1), &json!(0))
    );

    // The peer reads the card and its avatar.
    let listed = bob.until(&["card", "list", &channel], |r| {
        r["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["display_name"] == "Alice")
    });
    let card = &items(&listed, "cards")[0];
    assert_eq!(
        (&card["avatar"]["format"], &card["avatar"]["bytes"]),
        (&"png".into(), &json!(avatar.len()))
    );
    let (out, _, _) = bob.plain(&["card", "show", &channel, &alice_id], None);
    assert!(out.contains("  avatar: png, 9000 bytes"), "{out}");
    let saved = bob.dir.join("alice.png");
    let save = [
        "card",
        "avatar",
        &channel,
        &alice_id,
        saved.to_str().unwrap(),
    ];
    let result = bob.json(&save);
    assert_eq!(result["token"], card["avatar"]["token"]);
    assert_eq!(fs::read(&saved).unwrap(), avatar);
    // An existing file is never replaced.
    assert_eq!(bob.error(&save), ("invalid_argument".into(), 1));
    let bob_id = identity(&bob);
    assert_eq!(
        alice
            .error(&["card", "avatar", &channel, &bob_id, "/nonexistent/x.png"])
            .0,
        "not_found"
    );

    // Setting the same card again writes nothing new.
    let before = alice.json(&["message", "read", &channel, "--after", "0"]);
    alice.json(&[
        "profile",
        "set",
        "--name",
        "Alice",
        "--about",
        "runs the channel",
        "--avatar",
        file.to_str().unwrap(),
    ]);
    assert_eq!(
        alice.json(&["message", "read", &channel, "--after", "0"])["items"],
        before["items"]
    );

    // A channel created later receives the card on a later tick, and the
    // profile survives a restart.
    let later = text(&alice.json(&["channel", "create", "later"]), "channel");
    alice.until(&["card", "list", &later], |r| {
        r["cards"][0]["display_name"] == "Alice"
    });
    alice.stop();
    alice.start();
    let shown = alice.json(&["profile", "show"]);
    assert_eq!(
        (
            &shown["card"]["display_name"],
            &shown["published"],
            &shown["pending"]
        ),
        (&"Alice".into(), &json!(2), &json!(0))
    );
    let (out, _, _) = alice.plain(&["--plain", "profile", "show"], None);
    assert_eq!(out, "Alice\t-\t-\t\truns the channel\tyes\t-\t\t-\t2\t0\n");
}

#[test]
fn statuses_are_set_cleared_and_expire_outside_the_timeline() {
    let (alice, bob, channel) = pair(("status-a", "status-b"));
    let alice_id = identity(&alice);
    assert_eq!(
        bob.json(&["status", "list", &channel])["statuses"],
        json!([])
    );

    let set = [
        "status",
        "set",
        &channel,
        "On holiday",
        "--emoji",
        "🌴",
        "--idem",
        "000000000000000000000000000000a1",
    ];
    let id = text(&alice.json(&set), "id");
    assert_eq!(text(&alice.json(&set), "id"), id);
    let listed = bob.until(&["status", "list", &channel], |r| {
        r["statuses"].as_array().unwrap().len() == 1
    });
    let status = &items(&listed, "statuses")[0];
    assert_eq!(
        (
            &status["identity"],
            &status["emoji"],
            &status["text"],
            &status["me"],
            status.get("until_ms")
        ),
        (
            &alice_id.clone().into(),
            &"🌴".into(),
            &"On holiday".into(),
            &false.into(),
            None
        )
    );
    let (out, _, _) = bob.plain(&["status", "list", &channel], None);
    assert_eq!(out, format!("{alice_id}  🌴 On holiday\n"));
    let (out, _, _) = bob.plain(&["--plain", "status", "list", &channel], None);
    let fields: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(
        (fields.len(), fields[2], fields[3], fields[4], fields[6]),
        (7, "🌴", "On holiday", "-", "no")
    );

    // Status entries stay out of the conversation.
    let read = bob.json(&["message", "read", &channel, "--after", "0"]);
    assert!(
        items(&read, "items")
            .iter()
            .all(|item| item["kind"] != "status")
    );

    alice.json(&["status", "clear", &channel]);
    bob.until(&["status", "list", &channel], |r| {
        r["statuses"].as_array().unwrap().is_empty()
    });

    // A status that expires is left out once its time has passed.
    alice.json(&["status", "set", &channel, "Briefly", "--expires-in", "1"]);
    bob.until(&["status", "list", &channel], |r| {
        r["statuses"][0]["text"] == "Briefly"
    });
    std::thread::sleep(std::time::Duration::from_millis(1_200));
    assert_eq!(
        bob.json(&["status", "list", &channel])["statuses"],
        json!([])
    );

    // The profile status reaches every channel; clearing it too.
    let state = alice.json(&["profile", "status", "Reviewing", "--emoji", "👀"]);
    assert_eq!(
        (&state["status"]["text"], &state["published"]),
        (&"Reviewing".into(), &json!(1))
    );
    bob.until(&["status", "list", &channel], |r| {
        r["statuses"][0]["text"] == "Reviewing"
    });
    let state = alice.json(&["profile", "clear-status"]);
    assert_eq!(state["status"], Value::Null);
    bob.until(&["status", "list", &channel], |r| {
        r["statuses"].as_array().unwrap().is_empty()
    });
}

#[test]
fn profile_and_status_arguments_are_checked() {
    let (alice, _bob, channel) = pair(("checks-a", "checks-b"));
    let large = alice.dir.join("large.png");
    fs::write(&large, png(16 * 1024 + 1)).unwrap();
    let text_file = alice.dir.join("notes.txt");
    fs::write(&text_file, "not an image").unwrap();
    for avatar in [&large, &text_file] {
        assert_eq!(
            alice.error(&[
                "profile",
                "set",
                "--name",
                "Alice",
                "--avatar",
                avatar.to_str().unwrap()
            ]),
            ("invalid_argument".into(), 1)
        );
        assert_eq!(
            alice
                .error(&[
                    "card",
                    "set",
                    &channel,
                    "--name",
                    "Alice",
                    "--avatar",
                    avatar.to_str().unwrap()
                ])
                .0,
            "invalid_argument"
        );
    }
    let long = "x".repeat(129);
    for args in [
        vec!["status", "set", &channel],
        vec!["status", "set", &channel, "busy", "--emoji", "no"],
        vec!["status", "set", &channel, &long],
        vec!["profile", "status"],
        vec!["profile", "set", "--name", ""],
    ] {
        assert_eq!(
            alice.error(&args),
            ("invalid_argument".into(), 1),
            "{args:?}"
        );
    }
    // An expiry without a status is refused before it reaches the daemon.
    assert_eq!(
        alice.error(&["status", "set", &channel, "--expires-in", "5"]),
        ("invalid_argument".into(), 1)
    );
    // Nothing was written or stored by the refused requests.
    assert_eq!(alice.json(&["profile", "show"])["card"], Value::Null);
}

#[test]
fn cards_describe_identities() {
    let (alice, bob, channel) = pair(("card-a", "card-b"));
    let me = |party: &Party| text(&party.json(&["daemon", "status"]), "identity");
    let (alice_id, bob_id) = (me(&alice), me(&bob));
    assert_eq!(
        alice.json(&["card", "list", &channel])["cards"],
        Value::Array(vec![])
    );
    assert_eq!(
        alice.error(&["card", "show", &channel, &bob_id]),
        ("not_found".into(), 1)
    );

    alice.json(&[
        "card",
        "set",
        &channel,
        "--name",
        "Alice",
        "--about",
        "runs the channel",
    ]);
    bob.json(&[
        "card", "set", &channel, "--name", "Counter", "--kind", "agent", "--model", "m-1",
        "--skill", "count", "--skill", "sum,all",
    ]);
    let (out, _, _) = bob.plain(&["--plain", "card", "show", &channel, &bob_id], None);
    assert_eq!(out.trim_end().split('\t').nth(6), Some("count,sum\\,all"));
    // A later card replaces the earlier one.
    bob.json(&[
        "card",
        "set",
        &channel,
        "--name",
        "Counter 2",
        "--kind",
        "agent",
        "--skill",
        "count",
    ]);
    let listed = alice.until(&["card", "list", &channel], |r| {
        r["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["display_name"] == "Counter 2")
    });
    assert_eq!(items(&listed, "cards").len(), 2);
    // A read marks each author's first card and names what a rename replaced.
    let read = alice.json(&["message", "read", &channel, "--after", "0"]);
    let cards: Vec<_> = items(&read, "items")
        .into_iter()
        .filter(|item| item["kind"] == "card")
        .map(|item| {
            (
                item["text"].clone(),
                item["first_card"].clone(),
                item["renamed_from"].clone(),
            )
        })
        .collect();
    assert_eq!(cards.len(), 3);
    for expected in [
        ("Alice".into(), true.into(), Value::Null),
        ("Counter".into(), true.into(), Value::Null),
        ("Counter 2".into(), Value::Null, "Counter".into()),
    ] {
        assert!(cards.contains(&expected), "{cards:?}");
    }
    let shown = alice.json(&["card", "show", &channel, &bob_id]);
    assert_eq!(
        (
            &shown["identity"],
            &shown["owner"],
            &shown["kind"],
            &shown["kind_verified"]
        ),
        (
            &bob_id.clone().into(),
            &bob_id.clone().into(),
            &"agent".into(),
            &false.into()
        )
    );
    assert_eq!(
        (&shown["model"], &shown["skills"][0], &shown["me"]),
        (&Value::Null, &"count".into(), &false.into())
    );
    let own = alice.json(&["card", "show", &channel, &alice_id]);
    assert_eq!(
        (&own["kind"], &own["about"], &own["me"]),
        (&"human".into(), &"runs the channel".into(), &true.into())
    );

    let (out, _, _) = alice.plain(&["card", "show", &channel, &bob_id], None);
    assert!(out.starts_with("Counter 2  agent (own claim)  ") && out.contains("skills: count"));
    let (out, _, _) = alice.plain(&["--plain", "card", "list", &channel], None);
    assert!(out.lines().all(|line| line.split('\t').count() == 8) && out.lines().count() == 2);

    // Over the limits, and as an entry in the channel.
    let long = "x".repeat(65);
    assert_eq!(
        bob.error(&["card", "set", &channel, "--name", &long]).0,
        "invalid_argument"
    );
    let read = alice.json(&["message", "read", &channel, "--after", "0"]);
    assert!(
        items(&read, "items")
            .iter()
            .any(|i| i["kind"] == "card" && i["text"] == "Counter 2")
    );
}

#[test]
fn a_participant_is_shown_as_the_shared_channels_show_it() {
    let (alice, bob, channel) = pair(("participant-a", "participant-b"));
    let (alice_id, bob_id) = (identity(&alice), identity(&bob));

    // An identity no shared channel names, and one that is not a key.
    let stranger = format!("0001:{}", "ab".repeat(32));
    let unknown = alice.json(&["participant", "show", &stranger]);
    assert_eq!(
        (
            &unknown["card"],
            &unknown["channels"],
            &unknown["subs"],
            &unknown["direct"],
            &unknown["owner"]
        ),
        (
            &Value::Null,
            &json!([]),
            &json!([]),
            &Value::Null,
            &json!({ "identity": stranger, "name": null, "shared": false })
        )
    );
    let (out, _, code) = alice.plain(&["participant", "show", &stranger], None);
    assert_eq!(
        (out, code),
        (
            format!("{stranger}\n  No shared channel holds anything about this identity\n"),
            0
        )
    );
    assert_eq!(
        alice.error(&["participant", "show", "0001:zz"]),
        ("invalid_argument".into(), 1)
    );

    bob.json(&[
        "card", "set", &channel, "--name", "Counter", "--kind", "agent",
    ]);
    bob.json(&["status", "set", &channel, "counting"]);
    let shown = alice.until(&["participant", "show", &bob_id], |r| {
        r["card"]["display_name"] == "Counter" && r["status"]["text"] == "counting"
    });
    assert_eq!(
        (
            &shown["identity"],
            &shown["me"],
            &shown["card_channel"],
            &shown["owner"]["identity"],
            &shown["owner"]["shared"],
            &shown["issuer"]
        ),
        (
            &json!(bob_id),
            &json!(false),
            &json!(channel),
            &json!(bob_id),
            &json!(true),
            &Value::Null
        )
    );
    assert_eq!(
        shown["channels"],
        json!([{
            "channel": channel,
            "name": "work",
            "member": { "role": "writer", "history": "full", "permanent": false }
        }])
    );
    let (out, _, _) = alice.plain(&["participant", "show", &bob_id], None);
    assert_eq!(
        out,
        format!(
            "Counter  agent  {bob_id}\n  status: counting\n  in work  writer, full history  {channel}\n"
        )
    );
    let (out, _, _) = alice.plain(&["--plain", "participant", "show", &bob_id], None);
    assert_eq!(
        out,
        format!("{bob_id}\t{bob_id}\t-\tCounter\t-\tcounting\t-\t-\t-\t-\t{channel}\t\tno\n")
    );

    // This identity, as it shows itself.
    let own = alice.json(&["participant", "show", &alice_id]);
    assert_eq!(
        (&own["me"], &own["channels"][0]["member"]["permanent"]),
        (&json!(true), &json!(true))
    );
}
