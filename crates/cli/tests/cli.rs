//! The `airc` binary, driven as a process: two daemons on the loopback
//! interface without a relay.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use predicates::prelude::*;
use serde_json::{Value, json};

mod common;
use common::*;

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
    let send = |party: &common::Party, body: &str, reply_to: Option<&str>| {
        let mut args = vec!["message", "send", channel.as_str(), body];
        if let Some(parent) = reply_to {
            args.extend(["--reply-to", parent]);
        }
        text(&party.json(&args), "id")
    };
    let holds = |party: &common::Party, id: &str| {
        party.until(&["message", "history", &channel], |value| {
            value["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == id)
        });
    };
    let woken = |party: &common::Party| -> Vec<String> {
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

#[test]
fn lease_commands_survive_restart_and_retry_after_release() {
    let mut party = Party::new("lease");
    party.start();
    let arbiter = text(&party.json(&["identity", "show"]), "identity");
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let listing = ["contract", "list", &channel];
    assert_eq!(party.json(&listing)["contracts"], serde_json::json!([]));
    assert_eq!(
        party.plain(&listing, None),
        (String::new(), String::new(), 0)
    );
    let declare = [
        "contract",
        "declare",
        &channel,
        "build",
        "--arbiter",
        &arbiter,
        "--lease-ms",
        "8000",
        "--idem",
        "00000000000000000000000000000001",
    ];
    let contract = text(&party.json(&declare), "id");
    let mut repeat = vec!["--plain"];
    repeat.extend(declare);
    assert_eq!(
        party.plain(&repeat, None),
        (format!("{contract}\n"), String::new(), 0)
    );
    let declaration = format!(
        "{contract}  build\n  declared by {arbiter}  owner {arbiter}  kind -\n  arbiter {arbiter}  1 slot(s)  8000 ms  margin 0 ms\n"
    );
    assert_eq!(party.plain(&listing, None), (declaration, String::new(), 0));
    let mut result = vec!["--plain"];
    result.extend(listing);
    assert_eq!(
        party.plain(&result, None),
        (
            format!(
                "{contract}\t{arbiter}\t{arbiter}\t-\t{arbiter}\t1\t8000\t0\tyes\tyes\tbuild\n"
            ),
            String::new(),
            0,
        )
    );
    assert_eq!(
        party.error(&["lease", "request", &channel, "bad", "worker"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        party.error(&["lease", "request", &channel, &contract, ""]),
        ("invalid_argument".into(), 1)
    );
    let request_args = [
        "lease",
        "request",
        &channel,
        &contract,
        "worker",
        "--auto-renew",
        "--idem",
        "00000000000000000000000000000002",
    ];
    let request = text(&party.json(&request_args), "id");
    let before = party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"][0]["request"] == request
    });
    let fence = before["contracts"][0]["tokens"]["worker"]["counter"].clone();
    let before = before["contracts"][0]["tokens"]["worker"]["leases"][0]["deadline_ms"]
        .as_u64()
        .unwrap();
    party.stop();
    party.start();
    let state = party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"][0]["deadline_ms"]
            .as_u64()
            .is_some_and(|deadline| deadline > before)
    });
    assert_eq!(state["contracts"][0]["tokens"]["worker"]["counter"], fence);
    let renew = [
        "lease",
        "renew",
        &channel,
        &contract,
        &request,
        "--idem",
        "00000000000000000000000000000003",
    ];
    let renewal = text(&party.json(&renew), "id");
    let release = [
        "lease",
        "release",
        &channel,
        &contract,
        &request,
        "--idem",
        "00000000000000000000000000000004",
    ];
    let released = text(&party.json(&release), "id");
    party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    assert_eq!(text(&party.json(&release), "id"), released);
    assert_eq!(text(&party.json(&renew), "id"), renewal);
    assert_eq!(text(&party.json(&request_args), "id"), request);
    assert_eq!(
        party.error(&["lease", "renew", &channel, &contract, &request]),
        ("not_found".into(), 1)
    );
    party.stop();
}

#[test]
fn two_daemons_share_a_channel_and_a_direct_message() {
    let mut alice = Party::new("alice");
    let mut bob = Party::new("bob");

    // Before a daemon runs.
    assert_eq!(alice.error(&["init"]), ("already_initialized".into(), 1));
    assert_eq!(
        alice.error(&["channel", "list"]),
        ("daemon_not_running".into(), 3)
    );
    let shown = alice.json(&["identity", "show"]);
    let plain = alice.run(&["channel", "list"]);
    assert_eq!(plain.status.code(), Some(3));
    assert!(plain.stdout.is_empty());
    assert!(String::from_utf8_lossy(&plain.stderr).starts_with("airc: no daemon is running"));

    alice.start();
    bob.start();
    let a = alice.json(&["daemon", "status"]);
    let b = bob.json(&["daemon", "status"]);
    assert_eq!(a["api_version"], 1);
    assert_eq!(a["contact"], shown["contact"]);
    assert_eq!(
        alice.error(&["daemon", "run", "--no-relay"]).0,
        "daemon_already_running"
    );
    bob.json(&["peer", "add", &text(&a, "addr")]);
    assert_eq!(
        bob.json(&["peer", "list"])["peers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A channel with a member admitted for new messages only.
    let created = alice.json(&["channel", "create", "ops"]);
    let channel = text(&created, "channel");
    assert_eq!(
        (&created["name"], &created["member"]),
        (&"ops".into(), &true.into())
    );
    alice.json(&["message", "send", &channel, "before bob"]);
    alice.json(&["channel", "grant", &channel, &text(&b, "contact")]);
    alice.json(&[
        "message",
        "send",
        &channel,
        "welcome",
        "--mention",
        &text(&b, "identity"),
    ]);
    assert_eq!(bob.json(&["channel", "join", &channel])["member"], false);
    bob.sees(&channel, &["welcome"]);
    alice.sees(&channel, &["before bob", "welcome"]);

    let members = alice.json(&["channel", "members", &channel]);
    let roles: Vec<(&str, bool)> = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["me"].as_bool().unwrap()))
        .collect();
    assert_eq!(roles.len(), 2);
    assert!(roles.contains(&("admin", true)) && roles.contains(&("writer", false)));

    // The read cursor moves only on request, and a wait returns on arrival.
    let listed = bob.json(&["channel", "list"]);
    let entry = &listed["channels"][0];
    assert_eq!(
        (&entry["name"], &entry["cursor"]),
        (&"ops".into(), &0.into())
    );
    let unread = entry["unread"].as_u64().unwrap();
    assert!(unread >= 2);
    let first = bob.json(&["message", "read", &channel, "--ack"]);
    let items = first["items"].as_array().unwrap();
    assert_eq!(items.len() as u64, unread);
    let welcome = items.iter().find(|i| i["text"] == "welcome").unwrap();
    assert_eq!(
        (&welcome["addressed"], &welcome["author"]),
        (&true.into(), &a["identity"])
    );
    assert_eq!(first["cursor"], items.last().unwrap()["position"]);
    assert_eq!(
        bob.json(&["message", "read", &channel])["items"],
        Value::Array(vec![])
    );

    // A retried send with the same key is one message.
    let key = "000102030405060708090a0b0c0d0e0f";
    let sent = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    let again = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    assert_eq!(sent["id"], again["id"]);
    let waited = alice.json(&["message", "read", &channel, "--after", "0", "--wait", "20"]);
    assert!(!waited["items"].as_array().unwrap().is_empty());
    alice.sees(&channel, &["before bob", "welcome", "hello"]);

    // Text mode: one line per entry on stdout, nothing on stderr.
    let plain = alice.run(&["message", "read", &channel, "--after", "0"]);
    let lines = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.stderr.is_empty() && plain.status.success());
    assert!(
        lines.lines().any(|line| line.ends_with("  hello")),
        "{lines}"
    );
    assert!(
        alice
            .run(&["--quiet", "message", "ack", &channel, "1"])
            .stdout
            .is_empty()
    );

    // A direct channel opens for a member of a shared channel, by identity
    // and without a message. The first message creates its key.
    let opened = bob.json(&["channel", "direct", &text(&a, "identity")]);
    let direct = text(&opened, "channel");
    assert_eq!(opened["kind"], "direct");
    assert_eq!(opened["peer"], a["identity"]);
    assert_eq!(
        bob.json(&["channel", "direct", &text(&a, "identity")]),
        opened
    );
    assert_eq!(
        bob.json(&["message", "history", &direct])["items"],
        Value::Array(vec![])
    );
    assert_eq!(
        bob.error(&[
            "channel",
            "direct",
            &text(&bob.json(&["identity", "show"]), "identity")
        ]),
        ("invalid_argument".into(), 1)
    );
    bob.json(&["message", "send", &direct, "first"]);
    alice.sees(&direct, &["first"]);

    // A direct message to a contact token uses the same channel.
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "psst"]);
    assert_eq!(text(&dm, "channel"), direct);
    alice.sees(&direct, &["first", "psst"]);
    let kinds: Vec<String> = alice.json(&["channel", "list"])["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| text(c, "kind"))
        .collect();
    assert_eq!(kinds.iter().filter(|k| *k == "direct").count(), 1);

    // Failures are reported by code.
    assert_eq!(
        alice.error(&["message", "read", "ch:nonsense"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        alice.error(&["message", "read", "nonsense"]),
        ("unknown_channel".into(), 1)
    );
    assert_eq!(
        bob.error(&["channel", "revoke", &channel, &text(&a, "identity")])
            .0,
        "rejected"
    );
    let usage = alice.run(&["message", "send"]);
    assert_eq!(usage.status.code(), Some(2));

    // A restarted daemon has the same history and cursor.
    let before = bob.chats(&channel);
    bob.stop();
    assert_eq!(bob.error(&["channel", "list"]).1, 3);
    bob.start();
    assert_eq!(bob.chats(&channel), before);
    assert_eq!(bob.chats(&direct), ["first", "psst"]);
    let listed = bob.json(&["channel", "list"]);
    let entry = listed["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == channel.as_str())
        .unwrap();
    assert_eq!(entry["cursor"], first["cursor"]);

    // The restarted daemon reconnects and continues its log.
    bob.json(&["message", "send", &channel, "back"]);
    alice.sees(&channel, &["before bob", "welcome", "hello", "back"]);

    // Removal: the removed member no longer reads what follows.
    alice.json(&["channel", "revoke", &channel, &text(&b, "identity")]);
    alice.json(&["message", "send", &channel, "bob is gone"]);
    alice.sees(
        &channel,
        &["before bob", "welcome", "hello", "back", "bob is gone"],
    );
    let deadline = Instant::now() + WAIT;
    while bob.json(&["channel", "list"])["channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["channel"] == channel.as_str() && c["member"] == true)
    {
        assert!(
            Instant::now() < deadline,
            "bob did not learn of the removal"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(bob.chats(&channel), ["welcome", "hello", "back"]);

    alice.stop();
    bob.stop();
}

#[test]
fn an_agent_acts_under_its_owners_delegation() {
    let owner = Party::new("owner");
    let mut agent = Party::new("agent");
    let stranger = Party::new("stranger");
    let mut admin = Party::new("admin");
    let own = owner.json(&["identity", "show"]);
    assert_eq!(
        (&own["owner"], &own["kind"]),
        (&own["identity"], &Value::Null)
    );

    // The owner signs offline; the agent adopts before its daemon starts.
    let agent_contact = text(&agent.json(&["identity", "show"]), "contact");
    let issued = owner.json(&[
        "identity",
        "delegate",
        &agent_contact,
        "--expires-days",
        "30",
    ]);
    assert!(issued["not_after_ms"].is_u64());
    let delegation = text(&issued, "delegation");
    // `--plain` prints the token alone.
    let (plain, _, exit) = owner.plain(&["--plain", "identity", "delegate", &agent_contact], None);
    assert_eq!(exit, 0);
    let token = plain.strip_suffix('\n').unwrap();
    assert!(!token.contains(char::is_whitespace), "{plain:?}");
    assert_eq!(
        token.split_once(':').unwrap().0,
        delegation.split_once(':').unwrap().0
    );
    let adopted = agent.json(&["identity", "adopt", &delegation]);
    assert_eq!(
        (&adopted["owner"], &adopted["kind"]),
        (&own["identity"], &"agent".into())
    );
    assert_eq!(adopted["daemon_reloaded"], false);
    // A delegation is for one identity.
    assert_eq!(
        stranger.error(&["identity", "adopt", &delegation]),
        ("delegation".into(), 1)
    );
    assert_eq!(
        owner
            .error(&[
                "identity",
                "delegate",
                &agent_contact,
                "--expires-days",
                "0"
            ])
            .0,
        "delegation"
    );

    agent.start();
    admin.start();
    let status = agent.json(&["daemon", "status"]);
    assert_eq!(
        (&status["owner"], &status["kind"]),
        (&own["identity"], &"agent".into())
    );
    let channel = text(&admin.json(&["channel", "create", "ops"]), "channel");
    admin.json(&["channel", "grant", &channel, &text(&status, "contact")]);
    let members = admin.json(&["channel", "members", &channel]);
    let member = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["identity"] == status["identity"])
        .unwrap();
    assert_eq!(
        (&member["owner"], &member["kind"]),
        (&own["identity"], &"agent".into())
    );

    // A contact that presents another identity's chain is refused.
    let theirs =
        airc_daemon::text::parse_contact(&text(&stranger.json(&["identity", "show"]), "contact"))
            .unwrap();
    let chain = airc_daemon::text::parse_delegation(&delegation).unwrap();
    let forged = airc_daemon::text::contact(&theirs.identity, &theirs.kem, &chain);
    assert_eq!(
        admin.error(&["channel", "grant", &channel, &forged]),
        ("delegation".into(), 1)
    );

    // A running daemon takes up a new delegation at once.
    let renewed = text(
        &owner.json(&["identity", "delegate", &agent_contact, "--kind", "human"]),
        "delegation",
    );
    assert_eq!(
        agent.json(&["identity", "adopt", &renewed])["daemon_reloaded"],
        true
    );
    assert_eq!(agent.json(&["daemon", "status"])["kind"], "human");
    agent.stop();
    admin.stop();
}

#[test]
fn protected_keys_need_their_passphrase() {
    let mut party = Party::new("locked");
    let plain = party.json(&["identity", "show"]);
    let dir = party.dir.clone();
    let file = |name: &str, content: &str| {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let (good, bad) = (file("pass", "correct horse\n"), file("bad", "wrong\n"));
    let secret_before = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(secret_before.contains("\"secrets\""));

    assert_eq!(
        party.json(&["identity", "protect", "--new-passphrase-file", &good])["protected"],
        true
    );
    let stored = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(!stored.contains("\"secrets\"") && stored.contains("\"sealed\""));
    // Public information needs no passphrase.
    assert_eq!(
        party.json(&["identity", "show"])["contact"],
        plain["contact"]
    );

    // Without a terminal there is no prompt: the command fails at once.
    assert_eq!(
        party.error(&["daemon", "run", "--no-relay"]),
        ("keys_locked".into(), 1)
    );
    assert_eq!(
        party.error(&["--passphrase-file", &bad, "daemon", "run", "--no-relay"]),
        ("wrong_passphrase".into(), 1)
    );
    let contact = text(&plain, "contact");
    assert_eq!(
        party.error(&["identity", "delegate", &contact]).0,
        "keys_locked"
    );

    // With the passphrase the daemon runs as the same identity.
    party.daemon = Some(
        party
            .command(&["--passphrase-file", &good, "daemon", "run", "--no-relay"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    while party.raw(&["daemon", "status"]).1 != 0 {
        assert!(Instant::now() < deadline, "daemon did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        party.json(&["daemon", "status"])["identity"],
        plain["identity"]
    );
    party.stop();

    assert_eq!(
        party.json(&["--passphrase-file", &good, "identity", "unprotect"])["protected"],
        false
    );
    party.start();
    party.stop();
}

#[test]
fn an_invitation_admits_its_holder_once() {
    let mut alice = Party::new("inviter");
    let mut bob = Party::new("invited");
    let mut carol = Party::new("uninvited");
    alice.start();
    bob.start();
    carol.start();
    let channel = text(&alice.json(&["channel", "create", "ops"]), "channel");
    alice.json(&["message", "send", &channel, "earlier"]);
    assert_eq!(
        alice
            .error(&["channel", "invite", &channel, "--uses", "0"])
            .0,
        "invalid_argument"
    );
    let issued = alice.json(&["channel", "invite", &channel, "--history", "full"]);
    assert_eq!(
        (&issued["channel"], &issued["uses"]),
        (&channel.clone().into(), &1.into())
    );
    let invite = text(&issued, "invite");
    assert_eq!(
        bob.error(&["channel", "invite", &channel]).0,
        "unknown_channel"
    );

    // The token without its prefix is refused with a message naming the prefix.
    let (bare, exit) = bob.raw(&["channel", "join", invite.strip_prefix("invite:").unwrap()]);
    assert_eq!(
        (exit, &bare["error"]["code"]),
        (1, &"invalid_argument".into())
    );
    let message = bare["error"]["message"].as_str().unwrap();
    assert!(message.contains("'invite:' prefix"), "{message}");
    // One token is all the invited party needs: no address, no contact.
    assert_eq!(bob.json(&["channel", "join", &invite])["channel"], channel);
    bob.sees(&channel, &["earlier"]);
    bob.json(&["message", "send", &channel, "thanks"]);
    alice.sees(&channel, &["earlier", "thanks"]);
    assert_eq!(bob.error(&["channel", "invite", &channel]).0, "rejected");

    // The invitation is used up.
    carol.json(&["channel", "join", &invite]);
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);
    assert_eq!(
        carol.json(&["channel", "list"])["channels"][0]["member"],
        false
    );
    assert_eq!(
        carol.error(&["channel", "join", "invite:00"]).0,
        "invalid_argument"
    );
    // An expired invitation is refused where it is used.
    let short = text(
        &alice.json(&["channel", "invite", &channel, "--ttl", "1"]),
        "invite",
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        carol.error(&["channel", "join", &short]).0,
        "invitation_expired"
    );

    // An invitation does not bring back a member the channel removed.
    let many = text(
        &alice.json(&["channel", "invite", &channel, "--uses", "5"]),
        "invite",
    );
    let bob_identity = text(&bob.json(&["daemon", "status"]), "identity");
    bob.json(&["channel", "request-keys", &channel]);
    alice.json(&["channel", "revoke", &channel, &bob_identity]);
    bob.json(&["channel", "join", &many]);
    carol.json(&["channel", "join", &many]);
    let deadline = Instant::now() + WAIT;
    loop {
        let members = alice.json(&["channel", "members", &channel]);
        let identities: Vec<String> = members["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| text(m, "identity"))
            .collect();
        assert!(!identities.contains(&bob_identity));
        if identities.len() == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "carol was not admitted");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);

    #[cfg(unix)]
    {
        // The state file holds the invitation secrets.
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(alice.dir.join("state.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn tasks_are_requested_reported_and_listed() {
    let (alice, bob, channel) = pair(("task-a", "task-b"));
    let me = |party: &Party| text(&party.json(&["daemon", "status"]), "identity");
    let (alice_id, bob_id) = (me(&alice), me(&bob));

    // Nothing yet, in each output mode.
    assert_eq!(
        alice.json(&["task", "list", &channel])["tasks"],
        Value::Array(vec![])
    );
    assert_eq!(
        alice.plain(&["task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        alice.plain(&["--plain", "task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );

    // A request addressed to Bob. Repeating it with its key writes once.
    let key = "00112233445566778899aabbccddeeff";
    let request = [
        "task",
        "request",
        &channel,
        "count the words",
        "--mention",
        &bob_id,
        "--deadline-in",
        "3600",
        "--idem",
        key,
    ];
    let task = text(&alice.json(&request), "id");
    assert_eq!(text(&alice.json(&request), "id"), task);
    assert_eq!(
        items(&alice.json(&["task", "list", &channel]), "tasks").len(),
        1
    );

    // Bob is woken by it and by nothing else.
    alice.json(&["message", "send", &channel, "not for anyone"]);
    let woken = bob.json(&["message", "wait", "--timeout", "30"]);
    let addressed = items(&woken, "items");
    assert_eq!(addressed.len(), 1);
    assert_eq!(
        (&addressed[0]["channel"], &addressed[0]["channel_kind"]),
        (&channel.clone().into(), &"group".into())
    );
    let message = &addressed[0]["message"];
    assert_eq!(
        (
            &message["kind"],
            &message["id"],
            &message["text"],
            &message["addressed"]
        ),
        (
            &"request".into(),
            &task.clone().into(),
            &"count the words".into(),
            &true.into()
        )
    );
    assert_eq!(
        (&message["author"], &message["owner"]),
        (&alice_id.clone().into(), &alice_id.clone().into())
    );
    assert_eq!(message["author_kind"], Value::Null);
    // Waiting moves no cursor: the entry is still unread.
    assert_eq!(items(&bob.json(&["message", "wait"]), "items").len(), 1);
    let position = message["position"].as_u64().unwrap();
    bob.json(&["message", "ack", &channel, &position.to_string()]);
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );
    // Marking it unread moves the cursor back to just before it, in every
    // output form, and the entry addresses bob again.
    let before = (position - 1).to_string();
    assert_eq!(
        bob.json(&["message", "unread", &channel, &task]),
        serde_json::json!({ "cursor": position - 1 })
    );
    assert_eq!(
        bob.plain(&["--plain", "message", "unread", &channel, &task], None),
        (format!("{before}\t-\n"), String::new(), 0)
    );
    assert_eq!(
        bob.plain(&["message", "unread", &channel, &task], None),
        (format!("Read cursor at {before}\n"), String::new(), 0)
    );
    assert_eq!(items(&bob.json(&["message", "wait"]), "items").len(), 1);
    assert_eq!(
        bob.error(&["message", "unread", &channel, &alice_id]),
        ("invalid_argument".into(), 1)
    );
    // A well-formed token of no held message.
    let last = if task.ends_with('0') { '1' } else { '0' };
    let unknown = format!("{}{last}", &task[..task.len() - 1]);
    assert_eq!(
        bob.error(&["message", "unread", &channel, &unknown]),
        ("not_found".into(), 1)
    );
    bob.json(&["message", "ack", &channel, &position.to_string()]);

    // Progress, then a result that ends the task.
    bob.json(&["task", "progress", &channel, &task, "halfway"]);
    let result = text(
        &bob.json(&[
            "task",
            "result",
            &channel,
            &task,
            "three words",
            "--mention",
            &alice_id,
        ]),
        "id",
    );
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][0]["state"] == "succeeded"
    });
    let held = &listed["tasks"][0];
    assert_eq!(
        (&held["task"], &held["channel"]),
        (&task.clone().into(), &channel.clone().into())
    );
    assert_eq!(
        (&held["progress"], &held["latest_progress"]["text"]),
        (&1.into(), &"halfway".into())
    );
    assert_eq!(
        (
            &held["ended_by"]["id"],
            &held["ended_by"]["kind"],
            &held["ended_by"]["refers_to"]
        ),
        (&result.into(), &"result".into(), &task.clone().into())
    );
    assert!(held["deadline_ms"].is_u64());
    assert_eq!(
        items(&alice.json(&["message", "wait"]), "items")[0]["message"]["text"],
        "three words"
    );
    // Later events do not reopen or change it.
    bob.json(&[
        "task",
        "result",
        &channel,
        &task,
        "changed my mind",
        "--failed",
    ]);
    alice.json(&["task", "cancel", &channel, &task]);

    // Only the requester withdraws a request; a result may report failure.
    let second = text(&alice.json(&["task", "request", &channel, "second"]), "id");
    let third = text(&alice.json(&["task", "request", &channel, "third"]), "id");
    bob.until(&["task", "list", &channel], |r| {
        r["tasks"].as_array().unwrap().len() == 3
    });
    assert_eq!(
        bob.error(&["task", "cancel", &channel, &second]),
        ("not_found".into(), 1)
    );
    alice.json(&["task", "cancel", &channel, &second]);
    bob.json(&["task", "result", &channel, &third, "could not", "--failed"]);
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][2]["state"] == "failed"
    });
    let states: Vec<&str> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["succeeded", "cancelled", "failed"]);
    let open = alice.json(&["task", "list", &channel, "--state", "open"]);
    assert_eq!(open["tasks"], Value::Array(vec![]));
    let cancelled = alice.json(&["task", "list", &channel, "--state", "cancelled"]);
    assert_eq!(cancelled["tasks"][0]["task"], second);

    // Text, plain, and quiet forms.
    let (out, err, exit) = alice.plain(&["task", "list", &channel, "--state", "failed"], None);
    assert!(out.starts_with("failed ") && out.contains("third") && out.contains(&third));
    assert_eq!((err.as_str(), exit), ("", 0));
    let (out, _, _) = alice.plain(&["--plain", "task", "list", &channel], None);
    let rows: Vec<Vec<&str>> = out.lines().map(|line| line.split('\t').collect()).collect();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == 10));
    // Who ended each task: the worker, the requester, the worker.
    assert_eq!(
        (rows[0][9], rows[1][9], rows[2][9]),
        (bob_id.as_str(), alice_id.as_str(), bob_id.as_str())
    );
    assert_eq!(
        (rows[0][0], rows[0][1], rows[0][2], rows[0][6], rows[0][8]),
        (
            task.as_str(),
            "succeeded",
            alice_id.as_str(),
            "1",
            "count the words"
        )
    );
    assert_eq!((rows[1][5], rows[1][7] != "-"), ("-", true));
    let (out, _, exit) = alice.plain(&["--plain", "task", "request", &channel, "fourth"], None);
    assert!(out.starts_with("msg:") && out.lines().count() == 1 && exit == 0);
    assert_eq!(
        alice.plain(&["--quiet", "task", "request", &channel, "fifth"], None),
        (String::new(), String::new(), 0)
    );

    // Errors.
    assert_eq!(
        bob.error(&["task", "progress", &channel, "msg:zz", "x"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(bob.error(&["task", "list", "ch:00"]).0, "invalid_argument");
    let other = text(&alice.json(&["channel", "create", "elsewhere"]), "channel");
    assert_eq!(
        bob.error(&["task", "list", &other]),
        ("unknown_channel".into(), 1)
    );
    let usage = bob.run(&["task", "request", &channel]);
    assert_eq!((usage.status.code(), usage.stdout.len()), (Some(2), 0));
    // With --json a usage error is a result object too.
    assert_eq!(
        bob.error(&["task", "request", &channel]),
        ("usage".into(), 2)
    );
    assert_eq!(bob.error(&["no-such-command"]), ("usage".into(), 2));
    // A report needs a task: a chat entry is none.
    let chat = text(
        &alice.json(&["message", "send", &channel, "plain talk"]),
        "id",
    );
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == chat.as_str())
    });
    assert_eq!(
        bob.error(&["task", "progress", &channel, &chat, "x"]),
        ("not_found".into(), 1)
    );
    assert_eq!(
        bob.error(&["task", "result", &channel, &chat, "x"]),
        ("not_found".into(), 1)
    );
    // A reader that closes the pipe early is no failure.
    let mut child = bob
        .command(&["schema"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let closed = child.wait_with_output().unwrap();
    assert_eq!((closed.status.code(), closed.stderr.len()), (Some(0), 0));
    let (_, err, exit) = bob.plain(&["task", "cancel", &channel, &third], None);
    assert!(err.starts_with("airc: ") && exit == 1);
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
fn reading_within_a_budget_bulk_input_and_plain_output() {
    let (alice, bob, channel) = pair(("bulk-a", "bulk-b"));
    let bob_id = text(&bob.json(&["daemon", "status"]), "identity");

    // One record per line; one result line per record.
    let records = format!(
        "{}\n\n{}\nnot json\n{}\n{}\n",
        r#"{"text":"one"}"#,
        format_args!(
            r#"{{"text":"two","mentions":["{bob_id}"],"idem":"000102030405060708090a0b0c0d0e0f"}}"#
        ),
        r#"{"text":"three","op":"stop","channel":"ch:00"}"#,
        r#"{"words":"no text"}"#,
    );
    let (out, err, exit) = alice.plain(
        &["--json", "message", "send", &channel, "--batch"],
        Some(&records),
    );
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let ok: Vec<bool> = lines.iter().map(|l| l["ok"].as_bool().unwrap()).collect();
    assert_eq!(
        (ok, exit, err.as_str()),
        (vec![true, true, false, true, false], 1, "")
    );
    assert_eq!(lines[2]["error"]["code"], "invalid_argument");
    assert!(
        lines[0]["result"]["id"]
            .as_str()
            .unwrap()
            .starts_with("msg:")
    );
    // The command's own operation and channel win over a record's.
    assert_eq!(lines[3]["result"]["channel"], channel);
    assert_eq!(alice.chats(&channel), ["one", "two", "three"]);

    // Sent again, the record with a key writes nothing new.
    let again = r#"{"text":"two","idem":"000102030405060708090a0b0c0d0e0f"}"#;
    let (out, err, exit) = alice.plain(&["message", "send", &channel, "--batch"], Some(again));
    assert_eq!(
        (out.trim(), err.as_str(), exit),
        (
            format!("Wrote {}", text(&lines[1]["result"], "id")).as_str(),
            "",
            0
        )
    );
    assert_eq!(alice.chats(&channel).len(), 3);
    let (out, err, exit) = alice.plain(
        &["--plain", "message", "send", &channel, "--batch"],
        Some("{}\n{\"text\":\"four\"}\n"),
    );
    // A failed record keeps its line.
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.len() == 2 && lines[0] == "-" && lines[1].starts_with("msg:"));
    assert!(err.starts_with("airc: record 1: ") && exit == 1);
    let tasks = "{\"text\":\"a\"}\n{\"text\":\"b\"}\n";
    let (out, _, exit) = alice.plain(
        &["--quiet", "task", "request", &channel, "--batch"],
        Some(tasks),
    );
    assert_eq!((out.as_str(), exit), ("", 0));
    assert_eq!(
        items(&alice.json(&["task", "list", &channel]), "tasks").len(),
        2
    );

    // A budget on the text returned, with the position to continue from.
    bob.sees(&channel, &["one", "two", "three", "four"]);
    let all = items(
        &bob.json(&["message", "read", &channel, "--after", "0"]),
        "items",
    );
    let first_chat = all.iter().position(|i| i["kind"] == "chat").unwrap();
    let before = all[first_chat]["position"].as_u64().unwrap() - 1;
    let page = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &before.to_string(),
        "--max-bytes",
        "6",
    ]);
    let texts: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["one", "two"]);
    assert_eq!(
        (&page["more"], page["next"].as_u64()),
        (&true.into(), Some(before + 2))
    );
    // An entry larger than the budget is still returned, alone.
    let page = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &page["next"].to_string(),
        "--max-bytes",
        "1",
    ]);
    assert_eq!(
        (items(&page, "items").len(), &page["items"][0]["text"]),
        (1, &"three".into())
    );
    let rest = bob.json(&[
        "message",
        "read",
        &channel,
        "--after",
        &all.last().unwrap()["position"].to_string(),
    ]);
    assert_eq!(
        (&rest["items"], &rest["more"], &rest["next"]),
        (
            &Value::Array(vec![]),
            &false.into(),
            &all.last().unwrap()["position"]
        )
    );
    // Every entry names its author's owner.
    assert!(
        all.iter().all(|i| i["owner"].is_string()
            && i.get("author_kind").is_some()
            && i["hops"].is_u64())
    );

    // Plain records: fixed fields, one line each, whatever the text holds.
    alice.plain(
        &["message", "send", &channel, "-"],
        Some("tab\there\nnext \\ line"),
    );
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == "tab\there\nnext \\ line")
    });
    let (out, _, _) = bob.plain(
        &["--plain", "message", "read", &channel, "--after", "0"],
        None,
    );
    let rows: Vec<Vec<&str>> = out.lines().map(|line| line.split('\t').collect()).collect();
    assert!(rows.iter().all(|row| row.len() == 11));
    let last = rows.iter().rev().find(|row| row[6] == "chat").unwrap();
    assert_eq!(last[10], "tab\\there\\nnext \\\\ line");
    assert_eq!((last[4], last[8], last[9]), ("-", "no", "-"));
    // Nothing a terminal or a line reader acts on leaves a field raw.
    let hostile = "a\u{1b}[2Jb\u{85}c\u{2028}d\u{202e}e\u{7}\rf";
    alice.plain(&["message", "send", &channel, "-"], Some(hostile));
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == hostile)
    });
    let (out, _, _) = bob.plain(
        &["--plain", "message", "read", &channel, "--after", "0"],
        None,
    );
    assert_eq!(
        out.lines().last().unwrap().split('\t').nth(10),
        Some("a\\u{1b}[2Jb\\u{85}c\\u{2028}d\\u{202e}e\\u{7}\\rf")
    );
    assert!(
        !out.chars()
            .any(|c| c != '\t' && c != '\n' && (c.is_control() || c == '\u{2028}'))
    );
    // In text output a further line of an entry is marked as one.
    alice.plain(
        &["message", "send", &channel, "-"],
        Some("first\n  999  FORGED\u{1b}[0m"),
    );
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"].as_str().unwrap().starts_with("first\n"))
    });
    let (out, _, _) = bob.plain(&["message", "read", &channel, "--after", "0"], None);
    assert!(
        out.contains("first\n      |   999  FORGED\u{fffd}[0m"),
        "{out}"
    );
    assert_eq!(
        bob.error(&["message", "read", &channel, "--limit", "0"]).0,
        "invalid_argument"
    );
    let (out, _, _) = bob.plain(&["--plain", "channel", "list"], None);
    let row: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(
        (row.len(), row[0], row[1], row[2], row[5]),
        (6, channel.as_str(), "group", "yes", "work")
    );
    let (out, _, _) = bob.plain(&["--plain", "channel", "members", &channel], None);
    assert!(out.lines().count() == 2 && out.lines().all(|l| l.split('\t').count() == 9));
    let (out, _, _) = bob.plain(&["--plain", "peer", "list"], None);
    assert!(out.lines().count() == 1 && out.split('\t').count() == 3);
    let (out, _, _) = bob.plain(&["--plain", "message", "wait"], None);
    assert!(out.lines().count() == 1 && out.split('\t').count() == 13);
    // Usage errors: exit status 2, nothing on stdout, a hint on stderr.
    bob.assert(&["--plain", "--json", "channel", "list"], None)
        .code(2)
        .stdout(
            predicates::str::contains("\"code\":\"usage\"")
                .and(predicates::str::contains("cannot be used with")),
        )
        .stderr(predicates::str::is_empty());
    bob.assert(&["message", "send"], None)
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(predicates::str::contains("Usage:"));
    // Completion scripts and the manual page come from the same grammar.
    bob.assert(&["completions", "bash"], None)
        .success()
        .stdout(predicates::str::contains("airc"));
    bob.assert(&["man"], None)
        .success()
        .stdout(predicates::str::starts_with(".ie"));
}

#[test]
fn the_schema_matches_its_fixture_and_names_every_operation() {
    let party = Party::new("schema");
    let schema = party.json(&["schema"]);
    // The reviewed schema is docs/api-schema.snap. After a change to the
    // API, `cargo insta review` shows the difference and accepts it.
    insta::with_settings!({
        snapshot_path => "../../../docs",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!("api-schema", serde_json::to_string_pretty(&schema).unwrap());
    });
    let stored = schema.clone();

    // Every operation a request can name has a result type, and every
    // result type named is defined.
    let mut operations: Vec<String> = schema["request"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            let op = &variant["properties"]["op"];
            op["const"]
                .as_str()
                .or_else(|| op["enum"][0].as_str())
                .unwrap()
                .to_owned()
        })
        .collect();
    operations.sort();
    let named: Vec<String> = schema["operations"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(operations, named);
    for result in schema["operations"].as_object().unwrap().values() {
        let name = result.as_str().unwrap();
        let name = name.rsplit('[').next().unwrap().trim_end_matches("]}");
        assert!(
            name.starts_with('{') || schema["results"].get(name).is_some(),
            "undefined result type {name}"
        );
    }
    // Without --json the schema itself is printed.
    let (out, _, exit) = party.plain(&["schema"], None);
    assert_eq!(
        (serde_json::from_str::<Value>(&out).unwrap(), exit),
        (stored, 0)
    );
}

#[test]
fn two_agents_of_different_owners_exchange_a_task_under_an_observer() {
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let human = Party::new("x-human");
    let (owner_one, owner_two) = (Party::new("x-owner-1"), Party::new("x-owner-2"));
    let mut requester = Party::new("x-requester");
    let mut worker = Party::new("x-worker");
    let delegate = |owner: &Party, agent: &Party| {
        let contact = text(&agent.json(&["identity", "show"]), "contact");
        let issued = owner.json(&["identity", "delegate", &contact]);
        agent.json(&["identity", "adopt", &text(&issued, "delegation")]);
    };
    delegate(&owner_one, &requester);
    delegate(&owner_two, &worker);
    let mut human = human;
    human.start();
    requester.start();
    worker.start();

    // The requester's channel has the human as observer; the worker joins
    // by invitation.
    let human_status = human.json(&["daemon", "status"]);
    let channel = text(
        &requester.json(&[
            "channel",
            "create",
            "jobs",
            "--observer",
            &text(&human_status, "contact"),
        ]),
        "channel",
    );
    let invite = text(&requester.json(&["channel", "invite", &channel]), "invite");
    worker.json(&["channel", "join", &invite]);
    worker.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    human.json(&[
        "peer",
        "add",
        &text(&requester.json(&["daemon", "status"]), "addr"),
    ]);
    human.json(&["channel", "join", &channel]);
    let worker_id = text(&worker.json(&["daemon", "status"]), "identity");

    let script = |name: &str, args: &[&str]| {
        Command::new("sh")
            .arg(scripts.join(name))
            .args(args)
            .env("AIRC", env!("CARGO_BIN_EXE_airc"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let serving = script("worker.sh", &[worker.dir.to_str().unwrap()]);
    let asking = script(
        "requester.sh",
        &[
            requester.dir.to_str().unwrap(),
            &channel,
            &worker_id,
            "shout this",
        ],
    );
    let asked = asking.wait_with_output().unwrap();
    assert_eq!(
        (
            String::from_utf8_lossy(&asked.stdout).trim(),
            asked.status.code()
        ),
        ("SHOUT THIS", Some(0)),
        "{}",
        String::from_utf8_lossy(&asked.stderr)
    );
    assert!(serving.wait_with_output().unwrap().status.success());

    // The human reads both entries, each with the owner that answers for
    // its author.
    let owner = |party: &Party| text(&party.json(&["identity", "show"]), "identity");
    let read = human.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "result")
    });
    let entry = |kind: &str| {
        items(&read, "items")
            .into_iter()
            .find(|i| i["kind"] == kind)
            .unwrap()
    };
    let (request, result) = (entry("request"), entry("result"));
    assert_eq!(
        (&request["text"], &request["owner"], &request["author_kind"]),
        (
            &"shout this".into(),
            &owner(&owner_one).into(),
            &"agent".into()
        )
    );
    assert_eq!(
        (
            &result["text"],
            &result["owner"],
            &result["author_kind"],
            &result["refers_to"]
        ),
        (
            &"SHOUT THIS".into(),
            &owner(&owner_two).into(),
            &"agent".into(),
            &request["id"]
        )
    );
    let members = human.json(&["channel", "members", &channel]);
    let observer = items(&members, "members")
        .into_iter()
        .find(|m| m["me"] == true)
        .unwrap();
    assert_eq!(
        (&observer["permanent"], &observer["role"]),
        (&true.into(), &"reader".into())
    );
    let tasks = human.json(&["task", "list", &channel]);
    assert_eq!(tasks["tasks"][0]["state"], "succeeded");
}

#[test]
fn a_channel_is_addressed_by_its_name_when_one_tracked_channel_has_it() {
    let mut party = Party::new("names");
    party.start();
    let release = text(&party.json(&["channel", "create", "release"]), "channel");

    // A name stands for the token in a write, a read, and an invitation.
    let sent = party.json(&["message", "send", "release", "by name"]);
    assert_eq!(sent["channel"], release);
    assert_eq!(party.chats("release"), ["by name"]);
    assert_eq!(party.chats(&release), ["by name"]);
    assert_eq!(
        party.json(&["channel", "invite", "release"])["channel"],
        release
    );
    let (stdout, stderr, exit) = party.plain(&["--plain", "message", "send", "release", "x"], None);
    assert!(stdout.starts_with("msg:"), "{stdout:?}");
    assert_eq!((stderr, exit), (String::new(), 0));

    // No tracked channel has the name.
    assert_eq!(
        party.error(&["message", "send", "Release", "x"]),
        ("unknown_channel".into(), 1)
    );
    assert_eq!(
        party.error(&["message", "read", ""]),
        ("unknown_channel".into(), 1)
    );
    // Text that starts with `ch:` is a token, and `channel join` takes
    // tokens only.
    assert_eq!(
        party.error(&["message", "send", "ch:release", "x"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        party.error(&["channel", "join", "release"]),
        ("invalid_argument".into(), 1)
    );

    // A second channel of the same name: the name picks neither, and the
    // error lists both tokens.
    let second = text(&party.json(&["channel", "create", "release"]), "channel");
    assert_ne!(second, release);
    let (value, exit) = party.raw(&["message", "send", "release", "which"]);
    assert_eq!(
        (exit, &value["error"]["code"], &value["error"]["retryable"]),
        (1, &"ambiguous_channel".into(), &false.into())
    );
    let message = value["error"]["message"].as_str().unwrap();
    assert!(
        message.contains(&release) && message.contains(&second),
        "{message}"
    );
    let failed = party.run(&["message", "send", "release", "which"]);
    assert_eq!((failed.status.code(), failed.stdout.len()), (Some(1), 0));
    assert!(String::from_utf8(failed.stderr).unwrap().contains(&second));
    assert_eq!(party.chats(&release), ["by name", "x"]);
    assert!(party.chats(&second).is_empty());

    // A party admitted with the default invitation, which gives no earlier
    // content, addresses the channel by the same name.
    let mut guest = Party::new("names-guest");
    guest.start();
    let invite = text(&party.json(&["channel", "invite", &second]), "invite");
    guest.json(&["channel", "join", &invite]);
    guest.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    assert_eq!(
        guest.json(&["message", "send", "release", "from the guest"])["channel"],
        second
    );
}

#[test]
fn sub_identities_act_in_one_channel_and_survive_a_restart() {
    let (mut alice, mut bob, channel) = pair(("sub-a", "sub-b"));
    alice.json(&["message", "send", &channel, "before the helper"]);
    let me = text(&alice.json(&["daemon", "status"]), "identity");

    // Nothing yet.
    assert_eq!(alice.json(&["sub", "list"])["subs"], json!([]));
    let (out, _, exit) = alice.plain(&["--plain", "sub", "list"], None);
    assert_eq!((out.as_str(), exit), ("", 0));
    let (out, _, _) = alice.plain(&["sub", "list"], None);
    assert!(out.starts_with("No sub-identities"), "{out}");

    // Creation, and a retry with the same key.
    let key = "000000000000000000000000000000a1";
    let create = ["sub", "create", "work", "--subscribe", "*", "--idem", key];
    let made = alice.json(&create);
    let helper = text(&made, "identity");
    assert_eq!(made["channel"], channel);
    assert_eq!(made["issuer"], me);
    assert_eq!(made["member"], true);
    let remaining = made["remaining_ms"].as_u64().unwrap();
    assert!((3_500_000..=3_600_000).contains(&remaining), "{remaining}");
    assert_eq!(alice.json(&create)["identity"], helper);
    assert_eq!(items(&alice.json(&["sub", "list"]), "subs").len(), 1);
    let (out, _, _) = alice.plain(&["--plain", "sub", "list"], None);
    let row: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(
        (row.len(), row[0], row[1], row[5]),
        (6, helper.as_str(), channel.as_str(), "yes")
    );
    let (out, _, _) = alice.plain(&["sub", "list"], None);
    assert!(out.contains(&helper) && out.contains("until"), "{out}");

    // The members list names the issuer and the end.
    let members = alice.json(&["channel", "members", &channel]);
    let row = items(&members, "members")
        .into_iter()
        .find(|m| m["identity"] == helper.as_str())
        .unwrap();
    assert_eq!(
        (&row["issuer"], &row["role"], &row["history"]),
        (&json!(me), &json!("writer"), &json!("new"))
    );
    assert_eq!(row["expires_ms"], made["expires_ms"]);

    // The helper acts under its own identity, and reads from its admission.
    let status = alice.json(&["--as", &helper, "daemon", "status"]);
    assert_eq!(status["identity"], helper);
    assert_eq!(status["sub"]["issuer"], me);
    let (out, _, _) = alice.plain(&["--as", &helper, "daemon", "status"], None);
    assert!(
        out.contains("Sub of:") && out.contains("unless renewed"),
        "{out}"
    );
    alice.json(&[
        "--as",
        &helper,
        "message",
        "send",
        &channel,
        "from the helper",
    ]);
    bob.sees(&channel, &["before the helper", "from the helper"]);
    let read = bob.json(&["message", "read", &channel]);
    let last = items(&read, "items").pop().unwrap();
    assert_eq!(last["author"], helper);
    let seen = alice.json(&["--as", &helper, "message", "read", &channel, "--ack"]);
    let texts: Vec<Value> = items(&seen, "items")
        .iter()
        .filter(|m| m["kind"] == "chat")
        .map(|m| m["text"].clone())
        .collect();
    assert_eq!(texts, [json!("from the helper")]);

    // What a sub-identity may not do, and identities the daemon lacks.
    for refused in [
        vec!["sub", "create", "work"],
        vec!["channel", "create", "other"],
        vec!["channel", "invite", "work"],
        vec!["daemon", "stop"],
    ] {
        let mut args = vec!["--as", helper.as_str()];
        args.extend(refused);
        assert_eq!(alice.error(&args), ("sub_identity".into(), 1), "{args:?}");
    }
    let other = text(&bob.json(&["daemon", "status"]), "identity");
    assert_eq!(
        alice.error(&["--as", &other, "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        alice.error(&["--as", "nonsense", "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        alice.error(&["sub", "create", "work", "--role", "writer", "--ttl", "7200"]),
        ("sub_limit".into(), 1)
    );
    assert_eq!(
        bob.error(&["sub", "renew", "work", &helper]),
        ("not_found".into(), 1)
    );
    assert_eq!(
        alice.error(&["sub", "create", "nowhere"]),
        ("unknown_channel".into(), 1)
    );

    // Keys and read position survive a restart.
    alice.stop();
    alice.start();
    // The restarted daemon listens on a new port.
    let addr = text(&bob.json(&["daemon", "status"]), "addr");
    alice.json(&["peer", "add", &addr]);
    let listed = alice.json(&["sub", "list"]);
    assert_eq!(listed["subs"][0]["identity"], helper);
    assert_eq!(listed["subs"][0]["member"], true);
    let again = alice.json(&["--as", &helper, "message", "read", &channel]);
    assert_eq!(again["items"], json!([]));
    alice.json(&[
        "--as",
        &helper,
        "message",
        "send",
        &channel,
        "after the restart",
    ]);
    bob.sees(
        &channel,
        &["before the helper", "from the helper", "after the restart"],
    );

    // A renewal moves the end, and a retry moves it no further.
    let key = "000000000000000000000000000000a2";
    std::thread::sleep(std::time::Duration::from_millis(20));
    let renew = ["sub", "renew", "work", &helper, "--idem", key];
    let renewed = alice.json(&renew);
    assert!(renewed["expires_ms"].as_u64() > made["expires_ms"].as_u64());
    assert_eq!(alice.json(&renew)["expires_ms"], renewed["expires_ms"]);
    let (out, _, _) = alice.plain(&["--plain", "sub", "renew", "work", &helper], None);
    assert_eq!(out.trim_end(), helper);
    let (out, _, _) = alice.plain(&["sub", "renew", "work", &helper], None);
    assert!(out.starts_with("Renewed sub-identity"), "{out}");

    // Removal: the daemon forgets the keys.
    let key = "000000000000000000000000000000a3";
    let remove = ["sub", "remove", "work", &helper, "--idem", key];
    let removed = alice.json(&remove);
    assert_eq!(alice.json(&remove)["id"], removed["id"]);
    alice.until(&["sub", "list"], |r| r["subs"] == json!([]));
    assert_eq!(
        alice.error(&["--as", &helper, "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    bob.until(&["channel", "members", &channel], |r| {
        r["members"].as_array().unwrap().len() == 2
    });

    // A channel that admits none.
    let closed = text(
        &alice.json(&["channel", "create", "closed", "--max-subs", "0"]),
        "channel",
    );
    assert_eq!(
        alice.error(&["sub", "create", &closed]),
        ("sub_limit".into(), 1)
    );
    let (out, _, _) = alice.plain(&["--plain", "sub", "create", "work"], None);
    assert!(out.starts_with("0001:") || out.contains(':'), "{out}");
    let (out, _, _) = alice.plain(&["sub", "create", "work"], None);
    assert!(
        out.starts_with("Created sub-identity") && out.contains("--as"),
        "{out}"
    );
    alice.stop();
    bob.stop();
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
    let waiter = {
        let dir = bob.dir.clone();
        let current = current.clone();
        std::thread::spawn(move || {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_airc"))
                .args([
                    "--state-dir",
                    dir.to_str().unwrap(),
                    "--plain",
                    "daemon",
                    "changes",
                    "--after",
                    &current,
                    "--wait",
                    "30",
                ])
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()
        })
    };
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

    let empty = tempfile::tempdir().unwrap();
    let output = Command::new(assert_cmd::cargo::cargo_bin("airc"))
        .arg("--json")
        .arg("--state-dir")
        .arg(empty.path().join("state"))
        .args(["daemon", "check"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["error"]["code"], "not_initialized");
}
