//! Drive both inbox subscription lifecycles over the real MCP stdio transport.

use super::*;

const URI: &str = "airc://self/inbox";
const MODERN: &str = "2026-07-28";
const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";
const ACK: &str = "notifications/subscriptions/acknowledged";
const UPDATED: &str = "notifications/resources/updated";

fn start_inline(party: &Party, args: &[&str]) -> Mcp {
    let mut mcp = Mcp::spawn(party, args, Some(MODERN));
    let discover = mcp.request("server/discover", json!({}));
    assert_eq!(
        discover["result"]["capabilities"]["resources"]["subscribe"], true,
        "{discover}"
    );
    mcp
}

fn snapshot(mcp: &mut Mcp) -> Value {
    let value = mcp.request("resources/read", json!({"uri": URI}));
    let contents = &value["result"]["contents"][0];
    assert_eq!(contents["uri"], URI, "{value}");
    assert_eq!(contents["mimeType"], "application/json");
    serde_json::from_str(contents["text"].as_str().unwrap()).unwrap()
}

fn publish(sender: &Party, receiver: &Party, channel: &str, marker: &str) -> String {
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let message = sender.json(&["message", "send", channel, marker, "--mention", &identity]);
    let id = text(&message, "id");
    receiver.until(&["message", "inbox"], |result| {
        items(result, "items")
            .iter()
            .any(|item| item["message"] == id)
    });
    id
}

fn observe(mcp: &mut Mcp, id: Option<u64>) -> Value {
    mcp.frame_before(
        Instant::now() + Duration::from_secs(5),
        "inbox update",
        |frame| {
            frame["method"] == UPDATED && frame["params"]["_meta"][SUBSCRIPTION_ID].as_u64() == id
        },
    )
}

fn quiet(mcp: &mut Mcp) {
    assert!(mcp.aside.iter().all(|frame| frame["method"] != UPDATED));
    let deadline = Instant::now() + Duration::from_millis(200);
    loop {
        match mcp.process.read_before(deadline) {
            Ok(line) => {
                let frame: Value = serde_json::from_str(&line).unwrap();
                assert_ne!(frame["method"], UPDATED, "{frame}");
                mcp.aside.push(frame);
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => break,
            Err(error) => panic!("waiting for quiet MCP stream: {error}"),
        }
    }
}

fn listen(mcp: &mut Mcp) -> u64 {
    let id = mcp.send(
        "subscriptions/listen",
        json!({"notifications": {
            "resourceSubscriptions": [URI, "airc://someone-else/inbox"],
            "toolsListChanged": true
        }}),
    );
    let ack = mcp.frame_before(
        Instant::now() + Duration::from_secs(4),
        "subscription acknowledgment",
        |frame| frame["params"]["_meta"][SUBSCRIPTION_ID] == id || frame["id"] == id,
    );
    assert_eq!(ack["method"], ACK, "{ack}");
    assert_eq!(
        ack["params"]["notifications"],
        json!({"resourceSubscriptions": [URI]})
    );
    id
}

fn cancel(mcp: &mut Mcp, id: u64) {
    mcp.write(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": {"requestId": id},
    }));
}

fn open_connections(party: &Party, number: usize) {
    party.until(&["daemon", "status"], |value| {
        value["local_connections"]["open"] == number
    });
}

#[test]
fn a_watched_subchannel_reply_uses_its_own_cursor_and_its_mention_uses_the_notice() {
    use airc_api::api::{Request, op};

    let (mut sender, mut receiver, channel) = pair(("sub-watch-sender", "sub-watch-receiver"));
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let sub = text(
        &sender.json(&["subchannel", "create", &channel, "build"]),
        "id",
    );
    receiver.json(&["subchannel", "subscribe", &channel, &sub]);
    let send = |body: &str, parent: Option<&str>, mention: bool| -> String {
        let sent: Value = sender.call(&Request::MessageSend(op::MessageSend {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            text: body.to_owned(),
            mentions: mention.then(|| identity.clone()).into_iter().collect(),
            reply_to: parent.map(str::to_owned),
            idem: None,
        }));
        text(&sent, "id")
    };
    let author = text(&sender.json(&["identity", "show"]), "identity");
    let route = json!({"channel":channel,"author":author});
    let root = send("Build topic", None, false);
    receiver.until(&["message", "history", &channel, "--sub", &sub], |page| {
        page["items"][0]["id"] == root
    });
    let mut mcp = start_inline(&receiver, &["mcp"]);
    let listener = listen(&mut mcp);
    let before = snapshot(&mut mcp);

    mcp.call("inbox_arrival", route.clone());
    let reply = send("Build details", Some(&root), false);
    receiver.until(&["message", "thread", &channel, &root], |page| {
        page["replies"][0]["id"] == reply
    });
    assert_eq!(snapshot(&mut mcp), before);
    quiet(&mut mcp);
    mcp.call(
        "watch",
        json!({"channel":channel,"message":root,"watch":true}),
    );
    observe(&mut mcp, Some(listener));
    let ready = snapshot(&mut mcp);
    let entry = &ready["items"][0];
    assert_eq!(entry["message"], reply);
    assert_eq!(mcp.call("inbox_arrival", route.clone())["sequence"], 0);
    assert_eq!(entry["sub"], sub);
    assert!(entry.get("origin").is_none());
    assert_eq!(mcp.call("wait", json!({}))["items"], json!([]));
    let plain = receiver.plain(&["--plain", "message", "inbox"], None);
    assert_eq!(
        plain,
        (
            format!("{channel}\t{reply}\t{}\t{sub}\t\n", entry["position"]),
            String::new(),
            0
        )
    );

    // A later edit adding an explicit mention writes no notice.
    sender.json(&[
        "message",
        "edit",
        &channel,
        &reply,
        "Build details edited",
        "--mention",
        &identity,
    ]);
    receiver.until(&["message", "thread", &channel, &root], |page| {
        page["replies"][0]["text"] == "Build details edited"
    });
    assert_eq!(snapshot(&mut mcp), ready);
    quiet(&mut mcp);
    mcp.call(
        "set_mute",
        json!({"channel":channel,"sub":sub,"active":true}),
    );
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp)["items"], json!([]));
    mcp.call(
        "set_mute",
        json!({"channel":channel,"sub":sub,"active":false}),
    );
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp), ready);
    mcp.call(
        "ack",
        json!({"channel":channel,"position":entry["position"]}),
    );
    assert_eq!(snapshot(&mut mcp), ready);

    let mention = send("Mention in the watched thread", Some(&root), true);
    observe(&mut mcp, Some(listener));
    receiver.until(&["message", "thread", &channel, &root], |page| {
        items(page, "replies")
            .iter()
            .any(|item| item["id"] == mention)
    });
    let with_notice = snapshot(&mut mcp);
    assert_eq!(items(&with_notice, "items").len(), 2);
    let notice = &with_notice["items"][0];
    assert_eq!(notice["origin"], json!({"sub":sub,"message":mention}));
    assert!(notice.get("sub").is_none());
    mcp.call(
        "ack",
        json!({"channel":channel,"position":notice["position"]}),
    );
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp), ready);

    assert_eq!(mcp.close(), 0);
    receiver.stop();
    receiver.start();
    let mut mcp = start_inline(&receiver, &["mcp"]);
    assert_eq!(snapshot(&mut mcp)["items"], ready["items"]);
    let listener = listen(&mut mcp);
    mcp.call(
        "ack",
        json!({"channel":channel,"sub":sub,"position":entry["position"]}),
    );
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp)["items"], json!([]));
    mcp.call("inbox_arrival", route.clone());
    let fresh = send("New watched reply", Some(&root), false);
    observe(&mut mcp, Some(listener));
    assert_eq!(
        mcp.call("inbox_arrival", route.clone())["entry"]["message"],
        fresh
    );
    for watch in [false, true] {
        mcp.call(
            "watch",
            json!({"channel":channel,"message":root,"watch":watch}),
        );
        observe(&mut mcp, Some(listener));
    }
    assert_eq!(snapshot(&mut mcp)["items"][0]["message"], fresh);
    assert!(mcp.call("inbox_arrival", route).get("entry").is_none());
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn notification_mutes_scope_inbox_updates_using_the_original_conversation() {
    let (mut sender, mut receiver, channel) = pair(("mute-sender", "mute-receiver"));
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let sub = text(
        &sender.json(&["subchannel", "create", &channel, "unfollowed"]),
        "id",
    );
    receiver.until(&["subchannel", "list", &channel], |result| {
        result["subchannels"][0]["id"] == sub
    });
    assert_eq!(
        receiver.json(&["subchannel", "subscriptions", &channel])["patterns"],
        json!([]),
    );
    assert_eq!(
        receiver.json(&["mute", "add", &channel, "--sub", &sub]),
        json!({"items":[{"channel":channel, "sub":sub}]}),
    );
    sender.json(&["subchannel", "rename", &channel, &sub, "renamed"]);
    receiver.until(&["subchannel", "list", &channel], |result| {
        result["subchannels"][0]["name"] == "renamed"
    });

    let mut mcp = start_inline(&receiver, &["mcp"]);
    let listener = listen(&mut mcp);
    let main = publish(&sender, &receiver, &channel, "ordinary mention");
    observe(&mut mcp, Some(listener));
    let before = mcp.call("inbox", json!({"limit":1}));
    assert_eq!(before["items"][0]["message"], main);
    assert_eq!(before["more"], false);
    let original = text(
        &sender.json(&[
            "message",
            "send",
            &channel,
            "--sub",
            &sub,
            "muted mention",
            "--mention",
            &identity,
        ]),
        "id",
    );
    let activity = receiver.until(&["activity", "--kind", "mention"], |result| {
        items(result, "items")
            .iter()
            .any(|row| row["target"]["message"] == original)
    });
    assert_eq!(activity["unread"], 2);
    let history = receiver.json(&["message", "history", &channel, "--sub", &sub]);
    assert!(
        items(&history, "items")
            .iter()
            .all(|entry| entry["id"] != original)
    );
    let legacy = mcp.call("wait", json!({}));
    let notice = &legacy["items"][1]["message"];
    assert_eq!(legacy["items"].as_array().unwrap().len(), 2);
    assert_ne!(notice["id"], original);
    let notice_id = notice["id"].as_str().unwrap();
    assert_eq!(
        mcp.call(
            "fetch_message",
            json!({"channel":channel,"message":notice_id,"wait_ms":0})
        )["id"],
        notice_id,
    );
    assert_eq!(mcp.call("inbox", json!({"limit":1})), before);
    assert_eq!(
        mcp.call(
            "inbox_wait",
            json!({"revision":before["revision"],"wait_ms":30})
        ),
        json!({"revision":before["revision"],"changed":false}),
    );
    quiet(&mut mcp);

    mcp.call("set_mute", json!({"channel":channel,"active":true}));
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp)["items"], json!([]));
    let alerts = mcp.call("activity", json!({"include_mutes":true}));
    assert_eq!(alerts["notification_mutes"]["identity"], identity);
    assert_eq!(
        alerts["notification_mutes"]["mutes"]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(alerts["unread"], activity["unread"]);
    mcp.call("set_mute", json!({"channel":channel,"active":false}));
    observe(&mut mcp, Some(listener));
    assert_eq!(snapshot(&mut mcp), before);
    assert_eq!(
        mcp.call("mutes", json!({})),
        json!({"items":[{"channel":channel,"sub":sub}]}),
    );
    assert_eq!(
        mcp.call(
            "set_mute",
            json!({"channel":channel,"sub":sub,"active":false})
        ),
        json!({"items":[]}),
    );
    observe(&mut mcp, Some(listener));
    let backlog = snapshot(&mut mcp);
    assert_eq!(backlog["items"][1]["message"], notice_id);
    assert_eq!(backlog["items"][1]["position"], notice["position"]);
    assert_eq!(backlog["items"][1]["origin"]["message"], original);
    assert_eq!(receiver.json(&["activity", "--kind", "mention"]), activity);
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn legacy_inbox_resource_subscribes_unsubscribes_and_catches_up_after_reconnect() {
    let (mut sender, mut receiver, channel) =
        pair(("legacy-inbox-sender", "legacy-inbox-receiver"));
    let mut mcp = Mcp::start(&receiver);
    let listed = mcp.request("resources/list", json!({}));
    assert_eq!(listed["result"]["resources"][0]["uri"], URI);
    assert_eq!(listed["result"]["resources"].as_array().unwrap().len(), 1);
    assert_eq!(
        mcp.request("resources/read", json!({"uri": "airc://elsewhere/inbox"}))["error"]["code"],
        -32002
    );
    assert_eq!(
        mcp.request(
            "subscriptions/listen",
            json!({"notifications":{"resourceSubscriptions":[URI]}})
        )["error"]["code"],
        -32601
    );
    assert_eq!(snapshot(&mut mcp), mcp.call("inbox", json!({})));

    let first = publish(&sender, &receiver, &channel, "unsubscribed message");
    quiet(&mut mcp);
    for _ in 0..2 {
        assert_eq!(
            mcp.request("resources/subscribe", json!({"uri": URI}))["result"],
            json!({})
        );
    }
    open_connections(&receiver, 2);
    let second = publish(&sender, &receiver, &channel, "legacy subscribed message");
    assert_eq!(observe(&mut mcp, None)["params"], json!({"uri": URI}));
    let inbox = snapshot(&mut mcp);
    assert_eq!(inbox["items"][0]["message"], first);
    assert_eq!(inbox["items"][1]["message"], second);
    assert!(!inbox.to_string().contains("legacy subscribed message"));

    assert_eq!(
        mcp.request("resources/unsubscribe", json!({"uri": URI}))["result"],
        json!({})
    );
    open_connections(&receiver, 1);
    let third = publish(&sender, &receiver, &channel, "unsubscribed again");
    quiet(&mut mcp);
    assert_eq!(mcp.close(), 0);

    let mut reconnected = Mcp::start(&receiver);
    let inbox = snapshot(&mut reconnected);
    assert_eq!(inbox["items"][2]["message"], third);
    assert_eq!(reconnected.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn inline_inbox_subscriptions_share_one_wait_and_release_it_on_cancel() {
    let (mut sender, mut receiver, channel) =
        pair(("inline-inbox-sender", "inline-inbox-receiver"));
    let mut mcp = start_inline(&receiver, &["mcp"]);
    assert_eq!(
        mcp.request("resources/subscribe", json!({"uri": URI}))["error"]["code"],
        -32601
    );
    let on_wire = mcp.request("resources/read", json!({"uri": URI}));
    assert_eq!(on_wire["result"]["cacheScope"], "private");
    assert_eq!(on_wire["result"]["ttlMs"], 0);
    assert_eq!(on_wire["result"]["resultType"], "complete");

    let first = listen(&mut mcp);
    // A live initialize request leaves the inline lifecycle in place.
    assert!(
        mcp.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "clientInfo": {"name": "late initialize", "version": "0"},
                "capabilities": {},
            })
        )["result"]
            .is_object()
    );
    // An inline session can select an older application version per request.
    mcp.inline_version = Some("2025-11-25");
    let second = listen(&mut mcp);
    mcp.inline_version = Some(MODERN);
    let third = listen(&mut mcp);
    let fourth = listen(&mut mcp);
    let refused = mcp.request(
        "subscriptions/listen",
        json!({"notifications": {"resourceSubscriptions": [URI]}}),
    );
    assert_eq!(refused["error"]["code"], -32600);
    open_connections(&receiver, 2);

    // The change comes after the acknowledgement and before the first read.
    let message = publish(&sender, &receiver, &channel, "inline initial read race");
    for id in [first, second, third, fourth] {
        let update = observe(&mut mcp, Some(id));
        assert_eq!(update["params"]["uri"], URI);
        assert_eq!(update["params"].as_object().unwrap().len(), 2);
        cancel(&mut mcp, id);
    }
    let first_read = snapshot(&mut mcp);
    assert_eq!(first_read["items"][0]["message"], message);
    open_connections(&receiver, 1);
    let after_cancel = publish(&sender, &receiver, &channel, "inline cancelled message");
    quiet(&mut mcp);
    assert_eq!(snapshot(&mut mcp)["items"][1]["message"], after_cancel);

    let revived = listen(&mut mcp);
    publish(&sender, &receiver, &channel, "after resubscribe");
    observe(&mut mcp, Some(revived));
    assert_eq!(mcp.close(), 0);
    open_connections(&receiver, 1);
    sender.stop();
    receiver.stop();
}

#[test]
fn helper_revocation_closes_its_inbox_and_refuses_inline_preflight() {
    let mut party = Party::new("resource-helper");
    party.start();
    let channel = text(&party.json(&["channel", "create", "in scope"]), "channel");
    let outside = text(&party.json(&["channel", "create", "outside"]), "channel");
    let mut primary = Mcp::start(&party);
    let helper = text(
        &primary.call("create_sub", json!({"channel": channel})),
        "identity",
    );
    let mut scoped = start_inline(&party, &["mcp", "--helper", &helper]);
    let id = listen(&mut scoped);
    let author = text(&party.json(&["identity", "show"]), "identity");
    let route = json!({"channel":channel, "author":author});
    let baseline = scoped.call("inbox_arrival", route.clone());
    assert_eq!(baseline["identity"], helper);
    assert_eq!(baseline["owner"], author);
    assert_eq!(
        scoped.fails("inbox_arrival", json!({"channel":outside, "author":author})),
        "unknown_channel"
    );
    primary.call(
        "send",
        json!({"channel": outside, "text": "outside resource", "mentions": [helper]}),
    );
    quiet(&mut scoped);
    let in_scope = primary.call(
        "send",
        json!({"channel": channel, "text": "inside resource", "mentions": [helper]}),
    );
    observe(&mut scoped, Some(id));
    let inbox = snapshot(&mut scoped);
    assert_eq!(items(&inbox, "items").len(), 1);
    assert_eq!(inbox["items"][0]["message"], in_scope["id"]);
    assert_eq!(
        scoped.call("inbox_arrival", route)["entry"],
        inbox["items"][0]
    );
    scoped.call("set_mute", json!({"channel":channel,"active":true}));
    observe(&mut scoped, Some(id));
    let rules_on_disk = || {
        let saved = std::fs::read(party.dir.join("state.json")).unwrap();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        saved
            .get("mutes")
            .and_then(|mutes| mutes.get(&helper))
            .cloned()
    };
    assert_eq!(rules_on_disk(), Some(json!([{"channel":channel}])));

    primary.call("revoke", json!({"channel": channel, "identity": helper}));
    let ended = scoped.answer_before(id, Instant::now() + Duration::from_secs(5));
    assert_eq!(ended["result"]["resultType"], "complete");
    assert_eq!(
        scoped.request("resources/read", json!({"uri": URI}))["error"]["code"],
        -32602
    );
    scoped.inline_version = Some("2025-11-25");
    let refused = scoped.request(
        "subscriptions/listen",
        json!({"notifications": {"resourceSubscriptions": [URI]}}),
    );
    assert_eq!(refused["error"]["code"], -32002);
    assert!(scoped.aside.iter().all(|frame| frame["method"] != ACK));
    assert_eq!(rules_on_disk(), None);
    assert_eq!(scoped.close(), 0);
    assert_eq!(primary.close(), 0);
    party.stop();
}

#[test]
fn legacy_inbox_subscription_recovers_on_the_same_connection_after_daemon_restart() {
    let (mut sender, mut receiver, channel) =
        pair(("restart-inbox-sender", "restart-inbox-receiver"));
    let author = text(&sender.json(&["identity", "show"]), "identity");
    let route = json!({"channel":channel, "author":author});
    let initial = publish(&sender, &receiver, &channel, "held before restart");
    let mut mcp = Mcp::start(&receiver);
    assert_eq!(
        mcp.request("resources/subscribe", json!({"uri": URI}))["result"],
        json!({})
    );
    open_connections(&receiver, 2);
    let before = snapshot(&mut mcp);
    assert_eq!(before["items"][0]["message"], initial);
    let baseline = mcp.call("inbox_arrival", route.clone());
    assert_eq!(baseline["sequence"], 0);

    receiver.stop();
    // A live stdio session survives while the local daemon is unavailable.
    assert_eq!(mcp.request("ping", json!({}))["result"], json!({}));
    assert_eq!(
        mcp.request("resources/list", json!({}))["result"]["resources"],
        json!([])
    );
    receiver.start();
    assert_eq!(observe(&mut mcp, None)["params"], json!({"uri": URI}));
    let after = snapshot(&mut mcp);
    assert_eq!(after["items"], before["items"]);
    let fresh = mcp.call("inbox_arrival", route);
    assert_ne!(fresh["epoch"], baseline["epoch"]);
    assert_eq!(fresh["sequence"], 0);
    assert_ne!(after["revision"], before["revision"]);
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn an_arrival_beyond_the_resource_page_updates_the_subscription() {
    let (mut sender, mut receiver, channel) = pair(("full-inbox-sender", "full-inbox-receiver"));
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    for index in 0..100 {
        let _: Value = sender.call(&airc_api::api::Request::MessageSend(
            airc_api::api::op::MessageSend {
                channel: channel.clone(),
                sub: None,
                text: format!("page entry {index}"),
                mentions: vec![identity.clone()],
                reply_to: None,
                idem: None,
            },
        ));
    }
    receiver.until(&["message", "inbox"], |value| {
        items(value, "items").len() == 100
    });
    let mut mcp = start_inline(&receiver, &["mcp"]);
    let id = listen(&mut mcp);
    let before = snapshot(&mut mcp);
    assert_eq!(before["more"], false);
    let author = text(&sender.json(&["identity", "show"]), "identity");
    let route = json!({"channel":channel, "author":author});
    assert_eq!(mcp.call("inbox_arrival", route.clone())["sequence"], 0);

    let sent: Value = sender.call(&airc_api::api::Request::MessageSend(
        airc_api::api::op::MessageSend {
            channel,
            sub: None,
            text: "beyond the first page".to_owned(),
            mentions: vec![identity],
            reply_to: None,
            idem: None,
        },
    ));
    observe(&mut mcp, Some(id));
    let after = snapshot(&mut mcp);
    assert_eq!(before["items"], after["items"]);
    assert_eq!(after["more"], true);
    let arrival = mcp.call("inbox_arrival", route);
    assert_eq!(arrival["entry"]["message"], sent["id"]);
    assert_eq!(arrival["revision"], after["revision"]);
    assert_ne!(before["revision"], after["revision"]);
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn inline_updates_coexist_with_a_tool_wait_and_reconnect_preserves_unread_work() {
    let (mut sender, mut receiver, channel) = pair(("busy-sender", "busy-receiver"));
    let mut client = start_inline(&receiver, &["mcp"]);
    let subscription = listen(&mut client);
    let initial = snapshot(&mut client);
    let pending = client.send(
        "tools/call",
        json!({"name": "inbox_wait", "arguments": {"revision": initial["revision"], "wait_ms": 10_000}}),
    );
    assert_eq!(snapshot(&mut client), initial);
    assert!(!client.aside.iter().any(|frame| frame["id"] == pending));

    let first = publish(&sender, &receiver, &channel, "while waiting");
    let update = observe(&mut client, Some(subscription));
    assert_eq!(update["params"]["uri"], URI);
    assert!(!update.to_string().contains("while waiting"));
    let answer = client.answer_before(pending, Instant::now() + Duration::from_secs(4));
    assert_eq!(answer["result"]["structuredContent"]["changed"], true);
    assert_eq!(snapshot(&mut client)["items"][0]["message"], first);
    assert_eq!(client.close(), 0);
    open_connections(&receiver, 1);

    let second = publish(&sender, &receiver, &channel, "while disconnected");
    let mut fresh = start_inline(&receiver, &["mcp"]);
    let backlog = snapshot(&mut fresh);
    assert_eq!(backlog["items"].as_array().unwrap().len(), 2);
    assert_eq!(backlog["items"][0]["message"], first);
    assert_eq!(backlog["items"][1]["message"], second);
    let third = publish(&sender, &receiver, &channel, "before subscribing");
    quiet(&mut fresh);
    assert_eq!(snapshot(&mut fresh)["items"][2]["message"], third);
    assert_eq!(fresh.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn a_due_reminder_survives_reconnect_without_waking_the_addressed_inbox() {
    let (mut sender, mut receiver, channel) = pair(("reminder-sender", "reminder-receiver"));
    let message = publish(&sender, &receiver, &channel, "remember me");
    let mut client = start_inline(&receiver, &["mcp"]);
    let unread = snapshot(&mut client);
    client.call(
        "ack",
        json!({"channel":channel,"position":unread["items"][0]["position"]}),
    );
    let baseline = snapshot(&mut client);
    assert_eq!(baseline["items"], json!([]));
    let subscription = listen(&mut client);
    client.call(
        "save",
        json!({"channel":channel,"message":message,"remind_ms":1}),
    );
    assert_eq!(
        client.call("wait", json!({"wait_ms":100}))["reminders"][0]["message"],
        message
    );
    assert_eq!(
        client.call(
            "inbox_wait",
            json!({"revision":baseline["revision"],"wait_ms":40})
        )["changed"],
        false
    );
    assert_eq!(snapshot(&mut client), baseline);
    quiet(&mut client);
    let next = publish(&sender, &receiver, &channel, "new mention");
    observe(&mut client, Some(subscription));
    assert_eq!(client.close(), 0);
    let mut fresh = Mcp::start(&receiver);
    let inbox = fresh.call("inbox", json!({}));
    assert_eq!(items(&inbox, "items").len(), 1);
    assert_eq!(inbox["items"][0]["message"], next);
    assert_eq!(
        fresh.call("wait", json!({}))["reminders"][0]["message"],
        message
    );
    fresh.call(
        "save",
        json!({"channel":channel,"message":message,"remove":true}),
    );
    assert_eq!(fresh.call("inbox", json!({})), inbox);
    assert_eq!(fresh.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn an_inbox_revision_cannot_transfer_another_helpers_unread_work() {
    let mut party = Party::new("split-inboxes");
    party.start();
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    let mut owner = Mcp::start(&party);
    let mut helper = || {
        text(
            &owner.call("create_sub", json!({"channel":channel})),
            "identity",
        )
    };
    let first = helper();
    let second = helper();
    let mut a = start_inline(&party, &["mcp", "--helper", &first]);
    let mut b = start_inline(&party, &["mcp", "--helper", &second]);
    assert_eq!(a.call("status", json!({}))["identity"], first);
    assert_eq!(b.call("status", json!({}))["identity"], second);
    let initial = snapshot(&mut b);
    let other = snapshot(&mut a);
    assert_ne!(initial["revision"], other["revision"]);
    let listen_a = listen(&mut a);
    let listen_b = listen(&mut b);
    let sent = owner.call(
        "send",
        json!({"channel":channel,"text":"first only","mentions":[first]}),
    );
    observe(&mut a, Some(listen_a));
    let pending = snapshot(&mut a);
    assert_eq!(pending["items"][0]["message"], sent["id"]);
    quiet(&mut b);
    assert_eq!(
        b.call(
            "inbox_wait",
            json!({"revision":pending["revision"],"wait_ms":100})
        ),
        json!({"changed":true,"revision":initial["revision"]})
    );
    assert_eq!(snapshot(&mut b), initial);
    let other = owner.call(
        "send",
        json!({"channel":channel,"text":"second only","mentions":[second]}),
    );
    observe(&mut b, Some(listen_b));
    let second_page = snapshot(&mut b);
    assert_eq!(items(&second_page, "items").len(), 1);
    assert_eq!(second_page["items"][0]["message"], other["id"]);
    quiet(&mut a);
    assert_eq!(a.close(), 0);
    let mut fresh = Mcp::start_helper(&party, &first);
    assert_eq!(fresh.call("status", json!({}))["identity"], first);
    assert_eq!(fresh.call("inbox", json!({})), pending);
    assert_eq!(fresh.close(), 0);
    assert_eq!(b.close(), 0);
    assert_eq!(owner.close(), 0);
    party.stop();
}

#[test]
fn arrival_observation_never_replays_unmuted_or_acknowledged_work() {
    let (mut sender, mut receiver, channel) = pair(("arrival-writer", "arrival-reader"));
    let author = text(&sender.json(&["identity", "show"]), "identity");
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let mut mcp = Mcp::start(&receiver);
    let sample =
        |mcp: &mut Mcp| mcp.call("inbox_arrival", json!({"channel":channel,"author":author}));
    publish(&sender, &receiver, &channel, "existing");
    let baseline = receiver.json(&["message", "inbox-arrival", &channel, &author]);
    assert_eq!(baseline, sample(&mut mcp));
    assert_eq!(baseline["sequence"], 0);
    assert_eq!(baseline["identity"], identity);
    assert_eq!(baseline["owner"], identity);
    assert!(baseline.get("entry").is_none());
    mcp.fails(
        "inbox_arrival",
        json!({"channel":channel,"author":identity}),
    );

    let first = publish(&sender, &receiver, &channel, "peer-controlled text");
    let observed = sample(&mut mcp);
    assert_eq!(observed["sequence"], 1);
    assert_eq!(observed["entry"]["message"], first);
    assert!(!observed.to_string().contains("peer-controlled"));
    assert_eq!(sample(&mut mcp), observed);
    mcp.call("set_mute", json!({"channel":channel,"active":true}));
    sender.json(&["message", "send", &channel, "muted", "--mention", &identity]);
    receiver.sees(&channel, &["existing", "peer-controlled text", "muted"]);
    mcp.call("set_mute", json!({"channel":channel,"active":false}));
    assert_eq!(items(&snapshot(&mut mcp), "items").len(), 3);
    let unmuted = sample(&mut mcp);
    assert_eq!(unmuted["sequence"], 1);
    assert!(unmuted.get("entry").is_none());

    publish(&sender, &receiver, &channel, "then ignored");
    receiver.json(&["ignore", "add", &author]);
    receiver.json(&["ignore", "remove", &author]);
    assert!(sample(&mut mcp).get("entry").is_none());
    let latest = publish(&sender, &receiver, &channel, "fresh");
    let pending = sample(&mut mcp);
    assert_eq!(pending["entry"]["message"], latest);
    mcp.call(
        "ack",
        json!({"channel":channel,"position":pending["entry"]["position"]}),
    );
    assert!(sample(&mut mcp).get("entry").is_none());
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}
