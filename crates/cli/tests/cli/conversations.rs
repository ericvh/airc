use crate::common::{Party, items, pair, text};
use serde_json::Value;

#[test]
fn history_pages_backwards_without_acknowledging_either_stream() {
    let mut party = Party::new("history");
    party.start();
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    let sub = text(
        &party.json(&["subchannel", "create", &channel, "build"]),
        "id",
    );
    for body in ["first", "second", "third"] {
        party.json(&["message", "send", &channel, "--sub", &sub, body]);
    }
    let recent = [
        "message", "history", &channel, "--sub", &sub, "--limit", "2",
    ];
    let page = party.json(&recent);
    assert_eq!(page["cursor"], 0);
    assert_eq!(page["older"], true);
    assert_eq!(page["items"][0]["text"], "second");
    assert_eq!(page["items"][1]["text"], "third");
    let position = page["items"][0]["position"].to_string();
    let mut older = recent.to_vec();
    older.extend(["--before", &position]);
    let old = party.json(&older);
    assert_eq!(old["items"].as_array().unwrap().len(), 1);
    assert_eq!(old["items"][0]["text"], "first");
    assert_eq!(old["older"], false);
    assert_eq!(old["cursor"], 0);
    let (out, stderr, status) = party.plain(&recent, None);
    assert_eq!((stderr, status), (String::new(), 0));
    assert!(out.contains("second") && out.contains("third"));
    assert!(!out.contains("first"));
    let (out, stderr, status) = party.plain(
        &[
            "--plain", "message", "history", &channel, "--sub", &sub, "--before", "1",
        ],
        None,
    );
    assert_eq!((out, stderr, status), (String::new(), String::new(), 0));
    assert_eq!(
        party.error(&["message", "history", &channel, "--limit", "101"]),
        ("invalid_argument".to_owned(), 1)
    );
    let main = party.json(&["message", "history", &channel]);
    assert_eq!(main["cursor"], 0);
    assert!(
        main["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["kind"] != "chat")
    );
    party.stop();
}

#[test]
fn search_opens_exact_message_with_context_and_preserves_cursors() {
    let mut party = Party::new("search");
    party.start();
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    let other = text(&party.json(&["channel", "create", "other"]), "channel");
    let sub = text(
        &party.json(&["subchannel", "create", &channel, "build"]),
        "id",
    );
    party.json(&["message", "send", &channel, "--sub", &sub, "earlier"]);
    let target = text(
        &party.json(&["message", "send", &channel, "--sub", &sub, "Café READY"]),
        "id",
    );
    party.json(&["message", "send", &channel, "--sub", &sub, "following"]);
    party.json(&["message", "send", &channel, "--sub", &sub, "latest"]);
    party.json(&["message", "send", &other, "Café in another stream"]);

    let found = party.json(&["message", "search", "  CAFÉ  "]);
    assert_eq!(found["more"], false);
    let items = found["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let nested = items.iter().find(|item| item["message"] == target).unwrap();
    assert_eq!(nested["channel"], channel);
    assert_eq!(nested["sub"], sub);
    assert_eq!(nested["sub_path"], "build");
    assert_eq!(nested["preview"], "Café READY");
    assert!(
        items
            .iter()
            .any(|item| item["channel"] == other && item["sub"].is_null())
    );
    assert_eq!(
        party.json(&["message", "search", "CAFÉ", "--limit", "1"])["more"],
        true
    );
    let (out, stderr, status) = party.plain(&["--plain", "message", "search", "café ready"], None);
    assert_eq!(
        (out, stderr, status),
        (
            format!("{channel}\t{sub}\t{target}\tCafé READY\n"),
            String::new(),
            0
        )
    );
    party
        .assert(&["message", "search", "café ready"], None)
        .success()
        .stdout(format!("{channel}  {target}  Café READY\n"))
        .stderr("");
    assert_eq!(
        party.json(&["message", "search", "no such phrase"])["items"],
        serde_json::json!([])
    );
    assert_eq!(
        party.error(&["message", "search", " "]).0,
        "invalid_argument"
    );
    assert_eq!(
        party
            .error(&["message", "search", "ready", "--limit", "0"])
            .0,
        "invalid_argument"
    );

    let page = party.json(&["message", "context", &channel, &target, "--radius", "1"]);
    assert_eq!(page["sub"], sub);
    assert_eq!(page["newer"], true);
    assert_eq!(page["page"]["older"], false);
    assert_eq!(page["page"]["cursor"], 0);
    assert_eq!(page["page"]["items"][0]["text"], "earlier");
    assert_eq!(page["page"]["items"][1]["id"], target);
    assert_eq!(page["page"]["items"][2]["text"], "following");
    assert_eq!(
        party.error(&["message", "context", &other, &target]).0,
        "not_found"
    );
    assert_eq!(
        party
            .error(&["message", "context", &channel, &target, "--radius", "50"])
            .0,
        "invalid_argument"
    );
    assert_eq!(
        party.json(&["message", "history", &channel, "--sub", &sub])["cursor"],
        0
    );
    party.stop();
}

#[test]
fn threads_and_emoji_reactions_sync_without_entering_the_timeline() {
    let (mut alice, mut bob, channel) = pair(("thread-alice", "thread-bob"));
    let root = text(
        &alice.json(&["message", "send", &channel, "Thread root"]),
        "id",
    );
    let root_thread = ["message", "thread", &channel, &root];
    bob.until(&["message", "history", &channel], |value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == root)
    });
    let first = text(
        &bob.json(&[
            "message",
            "send",
            &channel,
            "--reply-to",
            &root,
            "First reply",
        ]),
        "id",
    );
    alice.until(&root_thread, |value| value["replies"][0]["id"] == first);
    let second = text(
        &alice.json(&[
            "message",
            "send",
            &channel,
            "--reply-to",
            &first,
            "Reply to a reply",
        ]),
        "id",
    );
    let child_thread = ["message", "thread", &channel, &second];
    bob.until(&root_thread, |value| value["replies"][1]["id"] == second);
    let thread = bob.json(&child_thread);
    assert_eq!(thread["replies"][0]["id"], first);
    assert_eq!(thread["replies"][1]["id"], second);
    let timeline = ["message", "timeline", &channel];
    assert!(
        bob.json(&timeline)["page"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["id"] != first && item["id"] != second)
    );
    let summary = bob.json(&timeline);
    let activity = summary["activity"]
        .as_array()
        .unwrap()
        .iter()
        .find(|activity| activity["message"] == root)
        .unwrap();
    assert_eq!(activity["replies"], 2);
    assert_eq!(activity["participants"].as_array().unwrap().len(), 2);

    assert_eq!(
        bob.error(&["message", "react", &channel, &root, "word"]).0,
        "invalid_argument"
    );
    let mark = [
        "message",
        "react",
        &channel,
        &root,
        "🎉",
        "--idem",
        "00000000000000000000000000000031",
    ];
    assert_eq!(bob.json(&mark), bob.json(&mark));
    alice.until(&timeline, |value| {
        value["activity"][0]["reactions"][0]["count"] == 1
    });
    alice.json(&["message", "react", &channel, &root, "🎉"]);
    let combined = bob.until(&timeline, |value| {
        value["activity"][0]["reactions"][0]["count"] == 2
    });
    assert_eq!(combined["activity"][0]["reactions"][0]["mine"], true);
    bob.json(&["message", "react", &channel, &root, "🎉", "--remove"]);
    let removed = alice.until(&timeline, |value| {
        value["activity"][0]["reactions"][0]["count"] == 1
    });
    assert_eq!(removed["activity"][0]["reactions"][0]["mine"], true);
    assert!(
        alice.json(&["message", "history", &channel])["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "reaction")
    );

    bob.stop();
    bob.start();
    let after_restart = bob.json(&timeline);
    assert_eq!(after_restart["activity"][0]["reactions"][0]["count"], 1);
    assert_eq!(after_restart["activity"][0]["reactions"][0]["mine"], false);
    alice.stop();
    bob.stop();
}

#[test]
fn replies_wake_the_identities_that_watch_a_thread_and_the_choice_survives_a_restart() {
    let (mut alice, mut bob, channel) = pair(("watch-alice", "watch-bob"));
    let send = |party: &Party, body: &str, reply_to: Option<&str>| {
        let mut args = vec!["message", "send", channel.as_str(), body];
        if let Some(parent) = reply_to {
            args.extend(["--reply-to", parent]);
        }
        text(&party.json(&args), "id")
    };
    let holds = |party: &Party, id: &str| {
        party.until(&["message", "history", &channel], |value| {
            value["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == id)
        });
    };
    let woken = |party: &Party| -> Vec<String> {
        items(&party.json(&["message", "wait"]), "items")
            .iter()
            .map(|item| text(&item["message"], "id"))
            .collect()
    };

    let root = send(&alice, "Thread root", None);
    holds(&bob, &root);
    // The root mentions nobody: it does not address bob.
    assert!(woken(&bob).is_empty());
    let first = send(&bob, "First reply", Some(&root));
    holds(&alice, &first);
    // Alice wrote the first message of the thread.
    assert_eq!(woken(&alice), std::slice::from_ref(&first));
    let thread = ["message", "thread", &channel, &root];
    assert_eq!(alice.json(&thread)["watched"], true);

    // Bob replied in the thread.
    let second = send(&alice, "Second reply", Some(&root));
    holds(&bob, &second);
    assert_eq!(woken(&bob), std::slice::from_ref(&second));

    let off = bob.json(&["message", "watch", &channel, &second, "--off"]);
    assert_eq!(off["root"], root);
    assert_eq!(off["watched"], false);
    assert_eq!(off["choice"], false);
    let third = send(&alice, "Third reply", Some(&root));
    holds(&bob, &third);
    assert!(woken(&bob).is_empty());
    assert_eq!(bob.json(&thread)["watched"], false);

    bob.stop();
    bob.start();
    assert!(woken(&bob).is_empty());
    let default = bob.json(&["message", "watch", &channel, &root, "--default"]);
    assert_eq!(default["watched"], true);
    assert_eq!(default["choice"], Value::Null);
    assert_eq!(woken(&bob), [second, third]);
    assert_eq!(
        bob.error(&["message", "watch", &channel, &channel]).0,
        "invalid_argument"
    );
    alice.stop();
    bob.stop();
}

#[test]
fn admins_set_the_channel_forge_and_members_receive_it() {
    let (mut alice, mut bob, channel) = pair(("forge-alice", "forge-bob"));
    let sub = text(
        &alice.json(&["subchannel", "create", &channel, "web"]),
        "id",
    );
    alice.json(&[
        "channel",
        "forge",
        &channel,
        "--github",
        "hugoferreira/airc",
    ]);
    alice.json(&[
        "channel",
        "forge",
        &channel,
        "--sub",
        &sub,
        "--gitlab",
        "team/platform/web",
        "--url",
        "https://gitlab.example.org",
    ]);
    let forge_of = |value: &Value| {
        value["channels"]
            .as_array()
            .and_then(|channels| channels.iter().find(|c| c["channel"] == channel))
            .map(|channel| channel["forge"].clone())
    };
    let listed = bob.until(&["channel", "list"], |value| {
        forge_of(value).is_some_and(|forge| !forge.is_null())
    });
    assert_eq!(
        forge_of(&listed).unwrap(),
        serde_json::json!({
            "provider": "github",
            "base_url": "https://github.com",
            "repository": "hugoferreira/airc",
        })
    );
    let subs = bob.until(&["subchannel", "list", &channel], |value| {
        value["subchannels"][0]["forge"]["provider"] == "gitlab"
    });
    assert_eq!(
        subs["subchannels"][0]["forge"]["base_url"],
        "https://gitlab.example.org"
    );

    assert_eq!(
        bob.error(&["channel", "forge", &channel, "--github", "team/other"]),
        ("rejected".into(), 1)
    );
    assert_eq!(
        alice
            .error(&["channel", "forge", &channel, "--github", "a/b/c"])
            .0,
        "invalid_argument"
    );
    alice.json(&["channel", "forge", &channel, "--clear"]);
    bob.until(&["channel", "list"], |value| {
        forge_of(value).is_some_and(|forge| forge.is_null())
    });
    alice.stop();
    bob.stop();
}

#[test]
fn subchannel_commands_preserve_subscriptions_and_independent_cursors() {
    let (mut alice, mut bob, channel) = pair(("sub-alice", "sub-bob"));
    let bob_key = text(&bob.json(&["identity", "show"]), "identity");
    let list = ["subchannel", "list", &channel];
    assert_eq!(alice.json(&list)["subchannels"], serde_json::json!([]));
    assert_eq!(alice.plain(&list, None), (String::new(), String::new(), 0));
    let root = text(
        &alice.json(&["subchannel", "create", &channel, "proj"]),
        "id",
    );
    let create = [
        "subchannel",
        "create",
        &channel,
        "build",
        "--parent",
        &root,
        "--description",
        "Build results",
        "--idem",
        "00000000000000000000000000000011",
    ];
    let sub = text(&alice.json(&create), "id");
    assert_eq!(text(&alice.json(&create), "id"), sub);
    let bob_list = bob.until(&list, |value| {
        value["subchannels"]
            .as_array()
            .is_some_and(|s| s.len() == 2)
    });
    assert!(
        bob_list["subchannels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"] == "proj.build")
    );
    assert_eq!(
        bob.error(&["subchannel", "archive", &channel, &sub]),
        ("rejected".into(), 1)
    );
    assert_eq!(
        bob.error(&["subchannel", "subscribe", &channel, "proj*"]),
        ("invalid_argument".into(), 1)
    );
    let (out, stderr, status) = bob.plain(&["--plain", "subchannel", "list", &channel], None);
    assert_eq!((stderr, status), (String::new(), 0));
    assert!(
        out.lines()
            .any(|line| line == format!("{sub}\t{root}\tproj.build\tno\tbuild\tBuild results"))
    );
    alice
        .assert(&list, None)
        .success()
        .stdout(predicates::str::contains("proj.build  Build results"));

    let written = text(
        &alice.json(&[
            "message",
            "send",
            &channel,
            "ready",
            "--sub",
            &sub,
            "--mention",
            &bob_key,
        ]),
        "id",
    );
    let tagged = ["message", "read", &channel, "--sub", &sub];
    bob.until(&["message", "wait"], |value| {
        value["items"].as_array().unwrap().iter().any(|item| {
            item["message"]["kind"] == "sub_mention" && item["message"]["refers_to"] == written
        })
    });
    assert_eq!(bob.json(&tagged)["items"], serde_json::json!([]));
    assert_eq!(
        bob.json(&["message", "search", "ready"])["items"],
        serde_json::json!([])
    );
    let main_mention = text(
        &alice.json(&[
            "message",
            "send",
            &channel,
            "Main mention",
            "--mention",
            &bob_key,
        ]),
        "id",
    );
    let bob_contact = text(&bob.json(&["identity", "show"]), "contact");
    alice.json(&[
        "message",
        "dm",
        &bob_contact,
        "Direct messages belong in DMs",
    ]);
    let mentions = ["message", "mentions"];
    let unseen = bob.until(&mentions, |value| {
        value["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2)
    });
    let nested = unseen["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["target"]["message"] == written)
        .unwrap();
    let notice = text(nested, "notice");
    assert_ne!(notice, written);
    assert_eq!(nested["target"]["sub"], sub);
    assert_eq!(nested["target"]["sub_path"], "proj.build");
    assert_eq!(nested["target"]["preview"], "Mention in a sub-channel");
    assert_eq!(
        bob.json(&["message", "mentions", "--limit", "1"])["more"],
        true
    );
    assert_eq!(
        bob.error(&["message", "mentions", "--limit", "0"]).0,
        "invalid_argument"
    );
    let (out, stderr, status) = bob.plain(&["--plain", "message", "mentions"], None);
    assert_eq!((stderr, status), (String::new(), 0));
    assert!(
        out.lines().any(|line| line
            == format!("{channel}\t{sub}\t{notice}\t{written}\tMention in a sub-channel"))
    );
    assert_eq!(
        bob.error(&["message", "mention-read", &channel, &written])
            .0,
        "not_found"
    );
    let mark = ["message", "mention-read", &channel, &notice];
    assert_eq!(bob.json(&mark), serde_json::json!({}));
    assert_eq!(bob.json(&mark), serde_json::json!({}));
    let remaining = bob.json(&mentions);
    assert_eq!(remaining["items"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["items"][0]["target"]["message"], main_mention);
    assert_eq!(bob.json(&["message", "read", &channel])["cursor"], 0);
    let subscribe = [
        "subchannel",
        "subscribe",
        &channel,
        "proj.*",
        "--idem",
        "00000000000000000000000000000012",
    ];
    assert_eq!(
        bob.json(&subscribe)["patterns"],
        serde_json::json!(["proj.*"])
    );
    let received = bob.until(&tagged, |value| value["items"][0]["id"] == written);
    assert_eq!(received["items"][0]["sub"], sub);
    assert_eq!(
        bob.json(&["message", "ack", &channel, "1", "--sub", &sub])["cursor"],
        1
    );
    assert_eq!(bob.json(&["message", "read", &channel])["cursor"], 0);
    bob.stop();
    bob.start();
    let remaining = bob.json(&mentions);
    assert_eq!(remaining["items"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["items"][0]["target"]["message"], main_mention);
    assert_eq!(bob.json(&tagged)["cursor"], 1);
    assert_eq!(bob.json(&tagged)["items"], serde_json::json!([]));
    assert_eq!(
        bob.json(&["subchannel", "subscriptions", &channel])["patterns"],
        serde_json::json!(["proj.*"])
    );

    alice.json(&["subchannel", "rename", &channel, &sub, "ci"]);
    alice.json(&["subchannel", "describe", &channel, &sub, "CI results"]);
    alice.json(&["subchannel", "archive", &channel, &root]);
    assert_eq!(
        alice.error(&["message", "send", &channel, "closed", "--sub", &sub]),
        ("rejected".into(), 1)
    );
    alice.json(&["subchannel", "reopen", &channel, &root]);
    alice.json(&["message", "send", &channel, "new", "--sub", &sub]);
    bob.until(&tagged, |value| value["items"][0]["text"] == "new");
    bob.json(&["subchannel", "subscribe", &channel, &sub]);
    assert_eq!(
        bob.json(&["subchannel", "subscriptions", &channel])["patterns"],
        serde_json::json!([sub])
    );
    bob.json(&["subchannel", "subscribe", &channel]);
    bob.stop();
    bob.start();
    assert_eq!(
        bob.json(&subscribe)["patterns"],
        serde_json::json!(["proj.*"])
    );
    assert_eq!(
        bob.json(&["subchannel", "subscriptions", &channel])["patterns"],
        serde_json::json!([])
    );
    alice.stop();
    bob.stop();
}
