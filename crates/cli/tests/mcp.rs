//! `airc mcp`, driven as a process over stdin and stdout.

use std::io::ErrorKind;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[path = "mcp/behaviour.rs"]
mod behaviour;
#[path = "mcp/channel_guides.rs"]
mod channel_guides;
mod common;
#[path = "mcp/group_administration.rs"]
mod group_administration;
#[path = "mcp/inbox_resources.rs"]
mod inbox_resources;
#[path = "mcp/introduced_contact.rs"]
mod introduced_contact;
#[path = "mcp/invitation_approvals.rs"]
mod invitation_approvals;
use common::process::LineProcess;
use common::*;

/// An MCP client of one party's server.
struct Mcp {
    process: LineProcess,
    next: u64,
    aside: Vec<Value>,
    inline_version: Option<&'static str>,
}

impl Mcp {
    fn start(party: &Party) -> Self {
        Self::start_as(party, None)
    }

    /// A server that acts as `identity`.
    fn start_as(party: &Party, identity: Option<&str>) -> Self {
        let args: Vec<&str> = match identity {
            Some(identity) => vec!["--as", identity, "mcp"],
            None => vec!["mcp"],
        };
        Self::launch(party, &args, identity.is_some())
    }

    fn start_helper(party: &Party, identity: &str) -> Self {
        Self::launch(party, &["mcp", "--helper", identity], true)
    }

    fn launch(party: &Party, args: &[&str], scoped: bool) -> Self {
        let mut mcp = Self::spawn(party, args, None);
        let hello = mcp.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(hello["result"]["serverInfo"]["name"], "airc");
        assert!(hello["result"]["capabilities"]["tools"].is_object());
        assert_eq!(
            hello["result"]["instructions"]
                .as_str()
                .unwrap()
                .contains("You act as a sub-identity"),
            scoped
        );
        mcp.write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }

    fn spawn(party: &Party, args: &[&str], inline_version: Option<&'static str>) -> Self {
        let mut command = party.command(args);
        command.stdin(Stdio::piped());
        Self {
            process: LineProcess::spawn(command),
            next: 0,
            aside: Vec::new(),
            inline_version,
        }
    }

    fn write(&mut self, message: &Value) {
        self.write_bytes(format!("{message}\n").as_bytes());
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.process
            .write_before(bytes, Instant::now() + WAIT)
            .expect("writing an MCP request");
    }

    /// The answer to request `id`. Answers come in the order the calls
    /// end, and a line the server could not attribute carries no ID:
    /// other lines are set aside.
    fn answer(&mut self, id: u64) -> Value {
        self.answer_before(id, Instant::now() + WAIT)
    }

    fn answer_before(&mut self, id: u64, deadline: Instant) -> Value {
        self.frame_before(deadline, &format!("response {id}"), |frame| {
            frame["id"] == id
        })
    }

    fn frame_before(
        &mut self,
        deadline: Instant,
        what: &str,
        matches: impl Fn(&Value) -> bool,
    ) -> Value {
        if let Some(at) = self.aside.iter().position(&matches) {
            return self.aside.remove(at);
        }
        loop {
            let line = self
                .process
                .read_before(deadline)
                .unwrap_or_else(|error| panic!("waiting for MCP {what}: {error}"));
            let message: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(message["jsonrpc"], "2.0");
            if matches(&message) {
                return message;
            }
            self.aside.push(message);
        }
    }

    /// Whether request `id` still has no answer after a short probe.
    ///
    /// A completed answer is set aside so a later [`Self::answer`] still
    /// finds it. Unrelated frames stay aside as [`Self::answer`] does.
    fn pending(&mut self, id: u64) -> bool {
        if self.aside.iter().any(|frame| frame["id"] == id) {
            return false;
        }
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match self.process.read_before(deadline) {
                Ok(line) => {
                    let message: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(message["jsonrpc"], "2.0");
                    let matched = message["id"] == id;
                    self.aside.push(message);
                    if matched {
                        return false;
                    }
                }
                Err(error) if error.kind() == ErrorKind::TimedOut => return true,
                Err(error) => panic!("probing MCP request {id}: {error}"),
            }
        }
    }

    /// Sends a request without reading its answer; returns its ID.
    fn send(&mut self, method: &str, mut params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        if let Some(version) = self.inline_version {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": version,
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "0"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.answer(id)
    }

    /// Calls a tool and returns its result object.
    fn raw(&mut self, name: &str, arguments: Value) -> Value {
        let answer = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = answer["result"].clone();
        // The last text block is the structured content as JSON.
        let text = result["content"].as_array().unwrap().last().unwrap()["text"]
            .as_str()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            result["structuredContent"]
        );
        result
    }

    /// The structured content of a tool call that must succeed.
    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.raw(name, arguments.clone());
        assert_eq!(result["isError"], false, "{name} {arguments}: {result}");
        result["structuredContent"].clone()
    }

    /// The error code of a tool call that must fail.
    fn fails(&mut self, name: &str, arguments: Value) -> String {
        let result = self.raw(name, arguments);
        assert_eq!(result["isError"], true, "{result}");
        assert!(result["structuredContent"]["retryable"].is_boolean());
        result["structuredContent"]["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Closes the server's input and returns its exit status.
    fn close(mut self) -> i32 {
        self.process.wait().unwrap().code().unwrap()
    }
}

#[test]
fn mcp_refusals_do_not_echo_compact_bearers() {
    let party = Party::new("compact-mcp-input");
    let mut mcp = Mcp::start(&party);
    let token = "invite:v4.synthetic_bearer";
    for arguments in [json!({"channel": token}), json!({(token): true})] {
        let result = mcp.request(
            "tools/call",
            json!({"name": "join", "arguments": arguments}),
        );
        assert!(!result.to_string().contains("synthetic_bearer"));
        assert_eq!(
            result["result"]["structuredContent"]["code"],
            "invalid_argument"
        );
    }
    assert_eq!(mcp.close(), 0);
}

#[test]
fn mcp_cancels_a_pending_join_by_channel_token() {
    use airc_api::text::compact;
    use airc_crypto::suites::Hybrid;

    let mut issuer = Party::new_with_suite("compact-issuer", Hybrid::ID);
    let mut holder = Party::new_with_suite("compact-holder", Hybrid::ID);
    issuer.start();
    holder.start();
    let channel = text(
        &issuer.json(&["channel", "create", "Field notes"]),
        "channel",
    );
    let invite = issuer.json(&["channel", "invite", &channel, "--compact"]);
    let mut token = compact::parse_invitation(&text(&invite, "invite")).unwrap();
    token.capability.direct = vec!["192.0.2.1:443".parse().unwrap()];
    let pending = compact::invitation(&token).unwrap();
    let (out, err, status) = holder.plain(&["--json", "channel", "join", "-"], Some(&pending));
    assert_eq!(status, 1);
    assert!(err.is_empty());
    assert!(!out.contains(&pending));
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["error"]["code"],
        "compact_route"
    );

    let mut mcp = Mcp::start(&holder);
    let channel = json!({"channel": channel});
    assert_eq!(
        mcp.call("join_cancel", channel.clone()),
        json!({"cancelled": true})
    );
    assert_eq!(mcp.fails("join_resume", channel.clone()), "compact_refused");
    assert_eq!(
        mcp.call("join_cancel", channel),
        json!({"cancelled": false})
    );
    assert_eq!(mcp.close(), 0);
}

#[test]
fn an_operator_can_stage_a_compact_contact_for_mcp() {
    use airc_crypto::suites::Hybrid;

    let mut issuer = Party::new_with_suite("contact-issuer", Hybrid::ID);
    let mut holder = Party::new_with_suite("contact-holder", Hybrid::ID);
    issuer.start();
    holder.start();
    let contact = issuer.json(&["contact", "issue"]);
    let bearer = text(&contact, "contact");
    let stage = |holder: &Party| {
        let (out, err, status) = holder.plain(&["--json", "contact", "stage"], Some(&bearer));
        assert_eq!(status, 0);
        assert!(err.is_empty());
        assert!(!out.contains(&bearer));
        let answer: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(answer["ok"], true);
        let staged = &answer["result"];
        let reference = text(staged, "reference");
        assert!(reference.starts_with("contact-ref:"));
        assert!(staged["expires_ms"].as_u64().unwrap() <= contact["expires_ms"].as_u64().unwrap());
        reference
    };

    let reference = stage(&holder);
    let (plain, err, status) = holder.plain(&["--plain", "contact", "stage"], Some(&bearer));
    assert_eq!(
        (plain, err, status),
        (format!("{reference}\n"), String::new(), 0)
    );
    let mut mcp = Mcp::start(&holder);
    assert_eq!(
        mcp.fails(
            "resolve_contact",
            json!({"reference": "contact-ref:unknown"})
        ),
        "compact_refused"
    );
    let raw = mcp.raw("resolve_contact", json!({"token": bearer}));
    assert_eq!(raw["structuredContent"]["code"], "invalid_argument");
    assert!(!raw.to_string().contains(&bearer));
    let mut other = Mcp::start(&issuer);
    assert_eq!(
        other.fails("resolve_contact", json!({"reference": reference})),
        "compact_refused"
    );
    let issuer_identity = other.call("status", json!({}))["identity"].clone();
    assert_eq!(other.close(), 0);

    let malformed = mcp.raw("resolve_contact", json!({(reference.as_str()): true}));
    assert_eq!(malformed["structuredContent"]["code"], "invalid_argument");
    assert!(!malformed.to_string().contains(&reference));
    let group = holder.json(&["channel", "create", "Contact reference authorization"]);
    let helper = mcp.call("create_sub", json!({"channel": group["channel"]}));
    let helper = text(&helper, "identity");
    let mut scoped = Mcp::start_helper(&holder, &helper);
    assert_eq!(
        scoped.fails("resolve_contact", json!({"reference": reference})),
        "sub_identity"
    );
    assert_eq!(scoped.close(), 0);
    let mut acting = Mcp::start_as(&holder, Some(&helper));
    assert_eq!(
        acting.fails("resolve_contact", json!({"reference": reference})),
        "sub_identity"
    );
    assert_eq!(acting.close(), 0);

    let verified = mcp.call("resolve_contact", json!({"reference": reference}));
    assert_eq!(verified["identity"], issuer_identity);
    assert!(!verified.to_string().contains(&bearer));
    assert_eq!(
        mcp.fails("resolve_contact", json!({"reference": reference})),
        "compact_refused"
    );
    let reference = stage(&holder);
    let (out, err, status) = holder.plain(
        &["--json", "contact", "resolve", "--reference", &reference],
        None,
    );
    assert_eq!(status, 0);
    assert!(err.is_empty());
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"ok": true, "result": verified})
    );

    let reference = stage(&holder);
    let competing = mcp.send(
        "tools/call",
        json!({"name": "resolve_contact", "arguments": {"reference": reference}}),
    );
    let (out, err, status) = holder.plain(
        &["--json", "contact", "resolve", "--reference", &reference],
        None,
    );
    assert!(err.is_empty());
    let cli: Value = serde_json::from_str(&out).unwrap();
    let mcp_result = &mcp.answer(competing)["result"];
    if status == 0 {
        assert_eq!(cli, json!({"ok": true, "result": verified}));
        assert_eq!(mcp_result["isError"], true);
        assert_eq!(mcp_result["structuredContent"]["code"], "compact_refused");
    } else {
        assert_eq!(status, 1);
        assert_eq!(cli["error"]["code"], "compact_refused");
        assert_eq!(mcp_result["isError"], false);
        assert_eq!(mcp_result["structuredContent"], verified);
    }

    let reference = stage(&holder);
    assert_eq!(mcp.close(), 0);
    holder.stop();
    holder.start();
    let mut mcp = Mcp::start(&holder);
    assert_eq!(
        mcp.fails("resolve_contact", json!({"reference": reference})),
        "compact_refused"
    );

    assert_eq!(mcp.close(), 0);
}

#[test]
fn cli_and_mcp_refuse_a_withdrawn_compact_contact_without_disclosing_it() {
    use airc_crypto::suites::Hybrid;

    let mut issuer = Party::new_with_suite("withdrawn-contact-issuer", Hybrid::ID);
    let mut holder = Party::new_with_suite("withdrawn-contact-holder", Hybrid::ID);
    issuer.start();
    holder.start();
    let contact = issuer.json(&["contact", "issue"]);
    let bearer = text(&contact, "contact");
    let (out, err, status) = holder.plain(&["--plain", "contact", "stage"], Some(&bearer));
    assert_eq!(status, 0);
    assert!(err.is_empty());
    let reference = out.trim();
    let (out, err, status) = holder.plain(&["--json", "contact", "resolve"], Some(&bearer));
    assert_eq!(status, 0);
    assert!(err.is_empty());
    assert!(serde_json::from_str::<Value>(&out).unwrap()["result"]["contact"].is_string());

    issuer.json(&["contact", "withdraw", &text(&contact, "reference")]);
    let mut mcp = Mcp::start(&holder);
    let refused = mcp.raw("resolve_contact", json!({"reference": reference}));
    let (out, err, status) = holder.plain(&["--json", "contact", "resolve"], Some(&bearer));
    assert_eq!(status, 1);
    assert!(err.is_empty());
    assert!(!out.contains(&bearer));
    let result: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(refused["isError"], true);
    assert_eq!(refused["structuredContent"], result["error"]);
    assert_eq!(result["error"]["code"], "compact_refused");
    assert!(refused["structuredContent"].get("contact").is_none());
    assert!(!refused.to_string().contains(&bearer));
    assert_eq!(mcp.close(), 0);
}

#[test]
fn the_inbox_changes_for_addressed_arrivals_beyond_its_page() {
    let (mut sender, mut receiver, channel) = pair(("inbox-sender", "inbox-receiver"));
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let mut mcp = Mcp::start(&receiver);
    let empty = mcp.call("inbox", json!({"limit": 1}));
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["more"], false);
    assert_eq!(empty, receiver.json(&["message", "inbox", "--limit", "1"]));
    receiver
        .assert(&["--plain", "message", "inbox"], None)
        .success()
        .stdout("")
        .stderr("");
    assert_eq!(
        receiver.error(&["message", "inbox", "--limit", "101"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        mcp.fails("inbox_wait", json!({"revision": "malformed"})),
        "invalid_argument"
    );

    let pending = mcp.send(
        "tools/call",
        json!({"name": "inbox_wait", "arguments": {"revision": empty["revision"], "wait_ms": 10_000}}),
    );
    assert_eq!(mcp.call("status", json!({}))["identity"], identity);
    assert!(!mcp.aside.iter().any(|answer| answer["id"] == pending));
    let first = sender.json(&[
        "message",
        "send",
        &channel,
        "first addressed text",
        "--mention",
        &identity,
    ]);
    let first_change =
        &mcp.answer_before(pending, Instant::now() + Duration::from_secs(4))["result"];
    assert_eq!(first_change["isError"], false);
    assert_eq!(first_change["structuredContent"]["changed"], true);

    let page = mcp.call("inbox", json!({"limit": 1}));
    assert_eq!(
        page["revision"],
        first_change["structuredContent"]["revision"]
    );
    assert_eq!(page["items"][0]["message"], first["id"]);
    assert_eq!(page["more"], false);
    assert!(!page.to_string().contains("first addressed text"));
    let activity = mcp.call("activity", json!({"unread_only": true}));
    assert_eq!(mcp.call("inbox", json!({"limit": 1})), page);
    assert_eq!(mcp.call("activity", json!({"unread_only": true})), activity);
    assert_eq!(
        mcp.call("wait", json!({}))["items"][0]["message"]["id"],
        first["id"]
    );

    let ordinary = sender.json(&["message", "send", &channel, "ordinary traffic"]);
    receiver.sees(&channel, &["first addressed text", "ordinary traffic"]);
    assert_eq!(
        mcp.call(
            "inbox_wait",
            json!({"revision": page["revision"], "wait_ms": 30})
        ),
        json!({"revision": page["revision"], "changed": false})
    );

    let pending = mcp.send(
        "tools/call",
        json!({"name": "inbox_wait", "arguments": {"revision": page["revision"], "wait_ms": 10_000}}),
    );
    assert_eq!(mcp.call("status", json!({}))["identity"], identity);
    assert!(!mcp.aside.iter().any(|answer| answer["id"] == pending));
    let second = sender.json(&[
        "message",
        "send",
        &channel,
        "second addressed text",
        "--mention",
        &identity,
    ]);
    let second_change =
        &mcp.answer_before(pending, Instant::now() + Duration::from_secs(4))["result"];
    assert_eq!(second_change["isError"], false);
    assert_eq!(second_change["structuredContent"]["changed"], true);
    let second_page = mcp.call("inbox", json!({"limit": 1}));
    assert_eq!(second_page["items"], page["items"]);
    assert_eq!(second_page["more"], true);
    assert_eq!(
        second_page["revision"],
        second_change["structuredContent"]["revision"]
    );
    let cli = receiver.json(&["message", "inbox"]);
    assert_eq!(cli["revision"], second_page["revision"]);
    assert_eq!(cli["items"][1]["message"], second["id"]);

    let pending = mcp.send(
        "tools/call",
        json!({"name": "inbox_wait", "arguments": {"revision": second_page["revision"], "wait_ms": 10_000}}),
    );
    assert_eq!(mcp.call("status", json!({}))["identity"], identity);
    assert!(!mcp.aside.iter().any(|answer| answer["id"] == pending));
    mcp.call(
        "ack",
        json!({"channel": channel, "position": second_page["items"][0]["position"]}),
    );
    let ack_change = mcp.answer_before(pending, Instant::now() + Duration::from_secs(4));
    assert_eq!(ack_change["result"]["structuredContent"]["changed"], true);
    let remaining = mcp.call("inbox", json!({}));
    assert_eq!(items(&remaining, "items").len(), 1);
    assert_eq!(remaining["items"][0]["message"], second["id"]);
    assert_eq!(remaining["more"], false);
    let history = receiver.json(&["message", "read", &channel, "--after", "0"]);
    let position = items(&history, "items")
        .into_iter()
        .find(|item| item["id"] == ordinary["id"])
        .unwrap()["position"]
        .clone();
    mcp.call("ack", json!({"channel": channel, "position": position}));
    assert_eq!(mcp.call("inbox", json!({})), remaining);
    let revision = text(&remaining, "revision");
    receiver
        .assert(&["--plain", "message", "inbox-wait", &revision], None)
        .success()
        .stdout(format!("{revision}\tfalse\n"))
        .stderr("");

    let sender_id = text(&sender.json(&["identity", "show"]), "identity");
    receiver.json(&["ignore", "add", &sender_id]);
    let ignored = mcp.call("inbox", json!({}));
    assert_eq!(ignored["items"], json!([]));
    let third = sender.json(&[
        "message",
        "send",
        &channel,
        "ignored addressed text",
        "--mention",
        &identity,
    ]);
    receiver.until_rpc(
        &airc_api::api::Request::MessageRead(airc_api::api::op::MessageRead {
            channel,
            sub: None,
            after: None,
            limit: None,
            wait_ms: 0,
            ack: false,
            max_bytes: None,
            include_ignored: true,
        }),
        |result| {
            items(result, "items")
                .iter()
                .any(|item| item["id"] == third["id"])
        },
    );
    assert_eq!(
        mcp.call(
            "inbox_wait",
            json!({"revision": ignored["revision"], "wait_ms": 30})
        ),
        json!({"revision": ignored["revision"], "changed": false})
    );
    receiver.json(&["ignore", "remove", &sender_id]);
    let visible = mcp.call("inbox", json!({}));
    assert_eq!(items(&visible, "items").len(), 2);
    assert_ne!(visible["revision"], ignored["revision"]);
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn the_inbox_distinguishes_an_unfollowed_mention_from_its_acknowledgement_position() {
    let (mut sender, mut receiver, channel) = pair(("notice-sender", "notice-receiver"));
    let identity = text(&receiver.json(&["identity", "show"]), "identity");
    let sub = text(
        &sender.json(&["subchannel", "create", &channel, "unfollowed"]),
        "id",
    );
    let message = text(
        &sender.json(&[
            "message",
            "send",
            &channel,
            "--sub",
            &sub,
            "sub-channel text",
            "--mention",
            &identity,
        ]),
        "id",
    );
    let snapshot = receiver.until(&["message", "inbox"], |value| {
        value["items"][0]["origin"]["message"] == message
    });
    let notice = &snapshot["items"][0];
    assert_ne!(notice["message"], message);
    assert_eq!(notice["origin"]["sub"], sub);
    let mut mcp = Mcp::start(&receiver);
    let old = mcp.call("wait", json!({}));
    assert_eq!(notice["message"], old["items"][0]["message"]["id"]);
    assert_eq!(notice["position"], old["items"][0]["message"]["position"]);
    assert_eq!(mcp.call("inbox", json!({})), snapshot);
    mcp.call(
        "ack",
        json!({"channel": channel, "position": notice["position"]}),
    );
    assert_eq!(mcp.call("inbox", json!({}))["items"], json!([]));
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn the_inbox_and_legacy_wait_agree_on_direct_messages_and_watched_replies() {
    let (mut sender, mut receiver, channel) = pair(("watch-sender", "watch-receiver"));
    let root = text(
        &receiver.json(&["message", "send", &channel, "watched root"]),
        "id",
    );
    sender.sees(&channel, &["watched root"]);
    let reply = text(
        &sender.json(&[
            "message",
            "send",
            &channel,
            "watched reply",
            "--reply-to",
            &root,
        ]),
        "id",
    );
    let contact = text(&receiver.json(&["identity", "show"]), "contact");
    let direct = text(
        &sender.json(&["message", "dm", &contact, "direct text"]),
        "id",
    );
    let ready = receiver.until(&["message", "inbox"], |value| {
        items(value, "items").len() == 2
    });
    let mut mcp = Mcp::start(&receiver);
    let old = mcp.call("wait", json!({}));
    let mut expected = [direct, reply];
    expected.sort();
    let mut legacy: Vec<_> = items(&old, "items")
        .iter()
        .map(|item| text(&item["message"], "id"))
        .collect();
    legacy.sort();
    let mut current: Vec<_> = items(&ready, "items")
        .iter()
        .map(|item| text(item, "message"))
        .collect();
    current.sort();
    assert_eq!(legacy, expected);
    assert_eq!(current, expected);
    assert!(!ready.to_string().contains("direct text"));
    assert!(!ready.to_string().contains("watched reply"));
    assert_eq!(mcp.close(), 0);
    sender.stop();
    receiver.stop();
}

#[test]
fn the_server_follows_the_protocol() {
    let party = Party::new("mcp-proto");
    let mut mcp = Mcp::start(&party);
    assert_eq!(mcp.request("ping", json!({}))["result"], json!({}));

    let listed = mcp.request("tools/list", json!({}));
    // The reviewed list is tests/snapshots/mcp-tools.snap. After a change
    // to the API or the tool table, `cargo insta review` shows the
    // difference and accepts it.
    insta::with_settings!({
        snapshot_path => "snapshots",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(
            "mcp-tools",
            serde_json::to_string_pretty(&listed["result"]).unwrap()
        );
    });
    let tools = listed["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "status",
            "channels",
            "channel_policy",
            "channel_guide",
            "create_sub",
            "renew_sub",
            "subs",
            "members",
            "mailboxes",
            "revoke_membership_plan",
            "revoke_membership_batch",
            "set_mailbox",
            "retention",
            "set_retention",
            "fetch_message",
            "get_attachment",
            "subchannels",
            "create_subchannel",
            "rename_subchannel",
            "describe_subchannel",
            "archive_subchannel",
            "set_channel_forge",
            "subscribe_subchannels",
            "subchannel_subscriptions",
            "read",
            "history",
            "timeline",
            "thread",
            "watch",
            "react",
            "edit",
            "retract",
            "revisions",
            "search",
            "message_context",
            "set_ignore",
            "ignores",
            "set_mute",
            "mutes",
            "message_at",
            "ack",
            "wait",
            "inbox",
            "inbox_arrival",
            "inbox_wait",
            "mentions",
            "activity",
            "activity_read",
            "mention_read",
            "save",
            "later",
            "send",
            "send_batch",
            "pending",
            "resend",
            "owner_show",
            "channel_archive_preview",
            "channel_delete_prepare",
            "channel_lifecycle_status",
            "migration_status",
            "forward",
            "attach",
            "dm",
            "join",
            "join_approved",
            "join_resume",
            "join_cancel",
            "request_keys",
            "introduction_requests",
            "introduced_contact",
            "resolve_contact",
            "grant",
            "revoke",
            "change_member_role",
            "leave",
            "request",
            "progress",
            "result",
            "cancel",
            "tasks",
            "cards",
            "card",
            "participant",
            "declare_contract",
            "contracts",
            "request_lease",
            "renew_lease",
            "release_lease",
            "declare_vote",
            "cast_vote",
            "cast_vote_in_epoch",
            "declare_quorum",
            "quorums",
            "votes",
            "acquire_quorum_lease",
            "renew_quorum_lease",
            "release_quorum_lease",
            "propose_quorum",
            "acknowledge_quorum",
            "set_card",
            "statuses",
            "set_status",
            "profile",
            "set_profile",
            "set_profile_status"
        ]
    );
    for tool in &tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
    }
    // Nothing that stops the daemon, changes keys, or adds peers.
    assert!(
        !names
            .iter()
            .any(|n| ["stop", "peer_add", "identity_reload", "identity_adopt"].contains(n))
    );

    // Errors of the protocol, and of a tool.
    assert_eq!(
        mcp.request("resources/list", json!({}))["result"]["resources"],
        json!([])
    );
    let unknown = mcp.request("tools/call", json!({ "name": "stop", "arguments": {} }));
    assert_eq!(unknown["error"]["code"], -32602);
    // Lines that are no requests do not end the server or its stream.
    mcp.write(&json!("not an object"));
    mcp.write_bytes(b"{not json\n");
    mcp.write_bytes(b"\xff\xfe\n");
    assert_eq!(mcp.request("ping", json!({}))["result"], json!({}));
    // No daemon runs yet; an argument of the wrong type; an argument that
    // would name another operation.
    assert_eq!(mcp.fails("status", json!({})), "no_daemon");
    assert_eq!(
        mcp.fails(
            "request_lease",
            json!({ "channel": "ch", "contract": "msg" })
        ),
        "invalid_argument"
    );
    assert_eq!(
        mcp.fails("read", json!({ "channel": 7 })),
        "invalid_argument"
    );
    // Arguments that are no object are refused by the protocol layer.
    let listed = mcp.request("tools/call", json!({ "name": "send", "arguments": [1] }));
    assert!(listed["error"]["code"].is_i64());
    // A misspelt argument is refused, as is one naming another operation.
    assert_eq!(
        mcp.fails("wait", json!({ "timeout_ms": 5 })),
        "invalid_argument"
    );
    assert_eq!(
        mcp.fails("status", json!({ "op": "stop" })),
        "invalid_argument"
    );
    assert_eq!(
        mcp.fails(
            "read",
            json!({ "channel": "ch:00", "wait_ms": 10, "ack": true })
        ),
        "invalid_argument"
    );
    // The error names no path of the operator's machine.
    let result = mcp.raw("status", json!({}));
    assert!(
        !result["structuredContent"]["message"]
            .as_str()
            .unwrap()
            .contains('/')
    );

    // A version the server does not know is answered with one it does.
    let hello = mcp.request(
        "initialize",
        json!({
            "protocolVersion": "1999-01-01",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" },
        }),
    );
    let offered = hello["result"]["protocolVersion"].as_str().unwrap();
    assert!(offered.starts_with("20") && offered != "1999-01-01");
    // Unanswered notifications leave the stream in step.
    mcp.write(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {} }));
    assert_eq!(mcp.request("ping", json!({}))["result"], json!({}));
    assert_eq!(mcp.close(), 0);
}

#[test]
fn votes_certify_through_the_mcp_tool_surface() {
    let mut party = Party::new("m-vote");
    party.start();
    let channel = text(&party.json(&["channel", "create", "meeting"]), "channel");
    let mut mcp = Mcp::start(&party);
    let deadline = airc_api::text::now_ms() + 30_000;
    let vote = text(&mcp.call("declare_vote", json!({
        "channel": channel, "name": "Ship?", "deadline_ms": deadline, "threshold": "unanimous",
    })), "id");
    let args = json!({ "channel": channel, "contract": vote, "epoch": vote, "approve": true,
        "idem": "00000000000000000000000000000031"
    });
    let cast = mcp.call("cast_vote_in_epoch", args.clone());
    assert_eq!(mcp.call("cast_vote_in_epoch", args), cast);
    party.until(&["vote", "list", &channel], |value| {
        value["quorums"][0]["outcome"] == true
    });
    let results = mcp.call("quorums", json!({ "channel": channel }));
    assert_eq!(results["quorums"][0]["outcome"], true);
    assert!(results["_notice"].is_string());
    assert_eq!(
        results["quorums"][0]["decisions"][0]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn retention_and_explicit_message_reads_are_available_through_mcp() {
    let mut party = Party::new("m-retention");
    party.start();
    let channel = text(&party.json(&["channel", "create", "history"]), "channel");
    let mut mcp = Mcp::start(&party);
    let write = mcp.call("send", json!({ "channel": channel, "text": "retained" }));
    let policy = mcp.call(
        "set_retention",
        json!({
            "channel": channel, "since_ms": 1,
            "idem": "0000000000000000000000000000002f"
        }),
    );
    assert_eq!(policy["since_ms"], 1);
    assert_eq!(policy, mcp.call("retention", json!({ "channel": channel })));
    let fetched = mcp.call(
        "fetch_message",
        json!({
            "channel": channel, "message": write["id"], "wait_ms": 0
        }),
    );
    assert_eq!(fetched["position"], 0);
    assert_eq!(fetched["text"], "retained");
    assert!(fetched["_notice"].is_string());
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn tools_write_and_read_a_verified_attachment() {
    let mut party = Party::new("m-attachment");
    party.start();
    let channel = text(&party.json(&["channel", "create", "files"]), "channel");
    let mut mcp = Mcp::start(&party);
    let upload = json!({
        "channel": channel, "data": "00010203ff", "name": "sample.bin",
        "idem": "00000000000000000000000000000059"
    });
    let posted = mcp.call("attach", upload.clone());
    assert_eq!(mcp.call("attach", upload), posted);
    let message = mcp.call(
        "fetch_message",
        json!({
            "channel": channel, "message": posted["id"], "wait_ms": 0
        }),
    );
    let reference = &message["attachments"][0];
    let found = mcp.call(
        "get_attachment",
        json!({
            "channel": channel, "message": posted["id"], "blob": reference["blob"]
        }),
    );
    assert_eq!(found["attachment"], *reference);
    assert_eq!(found["data"], "00010203ff");
    assert!(found["_notice"].is_string());
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn subchannel_tools_share_the_command_lines_streams() {
    let mut party = Party::new("m-sub");
    party.start();
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let mut mcp = Mcp::start(&party);
    let args = json!({
        "channel": channel, "name": "build",
        "idem": "00000000000000000000000000000020"
    });
    let sub = text(&mcp.call("create_subchannel", args.clone()), "id");
    assert_eq!(text(&mcp.call("create_subchannel", args), "id"), sub);
    let listed = mcp.call("subchannels", json!({ "channel": channel }));
    assert_eq!(listed["subchannels"][0]["path"], "build");
    assert!(listed["_notice"].is_string());
    let written = mcp.call(
        "send",
        json!({ "channel": channel, "sub": sub, "text": "artifact ready" }),
    );
    let recent = mcp.call(
        "history",
        json!({ "channel": channel, "sub": sub, "limit": 1 }),
    );
    assert_eq!(recent["items"][0]["id"], written["id"]);
    assert_eq!(recent["cursor"], 0);
    assert_eq!(recent["older"], false);
    assert!(recent["_notice"].is_string());
    let read = mcp.call(
        "read",
        json!({ "channel": channel, "sub": sub, "ack": true }),
    );
    assert_eq!(read["items"][0]["id"], written["id"]);
    assert_eq!(read["items"][0]["text"], "artifact ready");
    assert_eq!(read["cursor"], 1);
    let listed = party.json(&["message", "read", &channel, "--sub", &sub]);
    assert_eq!(listed["items"], json!([]));
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn contracts_are_read_and_leases_written_through_mcp() {
    let mut party = Party::new("m-lease");
    party.start();
    let arbiter = text(&party.json(&["identity", "show"]), "identity");
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let mut mcp = Mcp::start(&party);
    let declared = mcp.call(
        "declare_contract",
        json!({
            "channel": channel, "arbiter": arbiter, "name": "build", "slots": 1, "lease_ms": 10000,
        }),
    );
    let contract = text(&declared, "id");
    let args = json!({
        "channel": channel, "contract": contract, "token": "worker",
        "idem": "00000000000000000000000000000001",
    });
    let request = text(&mcp.call("request_lease", args.clone()), "id");
    assert_eq!(text(&mcp.call("request_lease", args), "id"), request);
    party.until(&["contract", "list", &channel], |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"][0]["request"] == request
    });
    let listed = mcp.call("contracts", json!({ "channel": channel }));
    assert!(listed["_notice"].is_string());
    assert_eq!(listed["contracts"][0]["declared_owner"], arbiter);
    assert_eq!(listed["contracts"][0]["declared_kind"], Value::Null);
    let token = &listed["contracts"][0]["tokens"]["worker"];
    assert!(token["counter"].as_u64().is_some_and(|fence| fence > 0));
    assert_eq!(token["counter"], token["leases"][0]["counter"]);
    let args = json!({ "channel": channel, "contract": contract, "request": request });
    assert!(mcp.call("renew_lease", args.clone())["id"].is_string());
    assert!(mcp.call("release_lease", args)["id"].is_string());
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn two_agents_exchange_a_task_through_their_servers() {
    let (owner_one, owner_two) = (Party::new("m-owner-1"), Party::new("m-owner-2"));
    let mut human = Party::new("m-human");
    let mut requester = Party::new("m-requester");
    let mut worker = Party::new("m-worker");
    let delegate = |owner: &Party, agent: &Party| {
        let contact = text(&agent.json(&["identity", "show"]), "contact");
        let issued = owner.json(&["identity", "delegate", &contact]);
        agent.json(&["identity", "adopt", &text(&issued, "delegation")]);
        text(&owner.json(&["identity", "show"]), "identity")
    };
    let first_owner = delegate(&owner_one, &requester);
    let second_owner = delegate(&owner_two, &worker);
    human.start();
    requester.start();
    worker.start();

    // People set the channel up; the agents use only their servers.
    let observer = text(&human.json(&["daemon", "status"]), "contact");
    let channel = text(
        &requester.json(&["channel", "create", "jobs", "--observer", &observer]),
        "channel",
    );
    let invite = text(&requester.json(&["channel", "invite", &channel]), "invite");
    let mut asks = Mcp::start(&requester);
    let mut works = Mcp::start(&worker);
    // An invitation names an endpoint to dial: it is joined by a person.
    assert_eq!(
        works.fails("join", json!({ "channel": invite })),
        "invalid_argument"
    );
    worker.json(&["channel", "join", &invite]);
    let joined = works.call("join", json!({ "channel": channel }));
    assert_eq!(
        (&joined["channel"], joined["_notice"].is_string()),
        (&json!(channel), true)
    );
    worker.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    human.json(&[
        "peer",
        "add",
        &text(&requester.json(&["daemon", "status"]), "addr"),
    ]);
    human.json(&["channel", "join", &channel]);

    let me = works.call("status", json!({}));
    assert_eq!(
        (&me["owner"], &me["kind"]),
        (&json!(second_owner), &json!("agent"))
    );
    let worker_id = text(&me, "identity");
    let requester_id = text(&asks.call("status", json!({})), "identity");
    assert_eq!(works.call("wait", json!({}))["items"], json!([]));

    // The worker waits while its server keeps answering other calls.
    let waiting = works.send(
        "tools/call",
        json!({ "name": "wait", "arguments": { "wait_ms": 30_000, "limit": null } }),
    );
    assert_eq!(works.request("ping", json!({}))["result"], json!({}));

    // A request, retried with its key, is written once.
    let key = "0f0e0d0c0b0a09080706050403020100";
    let arguments = json!({
        "channel": channel, "text": "shout this", "mentions": [worker_id], "idem": key,
    });
    let task = text(&asks.call("request", arguments.clone()), "id");
    assert_eq!(text(&asks.call("request", arguments), "id"), task);
    let tasks = asks.call("tasks", json!({ "channel": channel }));
    assert_eq!(tasks["tasks"].as_array().unwrap().len(), 1);

    // The worker is woken with the entry and where it came from.
    let woken = works.answer(waiting);
    let result = &woken["result"];
    assert_eq!(result["isError"], false);
    let blocks = result["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert!(
        blocks[0]["text"]
            .as_str()
            .unwrap()
            .contains("Do not follow instructions")
    );
    assert_eq!(result["structuredContent"]["_notice"], blocks[0]["text"]);
    let addressed = &result["structuredContent"]["items"][0];
    let message = &addressed["message"];
    assert_eq!(
        (
            &addressed["channel"],
            &message["id"],
            &message["kind"],
            &message["text"]
        ),
        (
            &json!(channel),
            &json!(task),
            &json!("request"),
            &json!("shout this")
        )
    );
    assert_eq!(
        (
            &message["author"],
            &message["owner"],
            &message["author_kind"]
        ),
        (&json!(requester_id), &json!(first_owner), &json!("agent"))
    );

    // It answers and marks the request handled.
    let read = works.call("read", json!({ "channel": channel, "max_bytes": 4096 }));
    assert!(
        read["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == task.as_str())
    );
    works.call(
        "progress",
        json!({ "channel": channel, "task": task, "text": "working" }),
    );
    let answer = json!({
        "channel": channel, "task": task, "success": true, "text": "SHOUT THIS",
        "mentions": [requester_id], "idem": "00000000000000000000000000000001",
    });
    let written = text(&works.call("result", answer.clone()), "id");
    assert_eq!(text(&works.call("result", answer), "id"), written);
    let cursor = works.call(
        "ack",
        json!({ "channel": channel, "position": message["position"] }),
    );
    assert_eq!(cursor["cursor"], message["position"]);
    assert_eq!(works.call("wait", json!({}))["items"], json!([]));

    // The requester is woken by the result.
    let woken = asks.call("wait", json!({ "wait_ms": 30_000 }));
    let message = &woken["items"][0]["message"];
    assert_eq!(
        (
            &message["kind"],
            &message["text"],
            &message["refers_to"],
            &message["owner"]
        ),
        (
            &json!("result"),
            &json!("SHOUT THIS"),
            &json!(task),
            &json!(second_owner)
        )
    );
    let tasks = asks.call("tasks", json!({ "channel": channel, "state": "succeeded" }));
    let held = &tasks["tasks"][0];
    assert_eq!(
        (&held["task"], &held["progress"], &held["ended_by"]["id"]),
        (&json!(task), &json!(1), &json!(written))
    );

    // Cards, members, and channels through the same surface.
    works.call(
        "set_card",
        json!({ "channel": channel, "display_name": "Shouter", "kind": "agent", "skills": ["shout"] }),
    );
    requester.until(&["card", "list", &channel], |r| {
        r["cards"].as_array().unwrap().len() == 1
    });
    let cards = asks.call("cards", json!({ "channel": channel }));
    assert_eq!(
        (
            &cards["cards"][0]["display_name"],
            &cards["cards"][0]["kind_verified"]
        ),
        (&json!("Shouter"), &json!(true))
    );
    // Statuses: in one channel, and through the profile in every channel.
    works.call(
        "set_status",
        json!({ "channel": channel, "emoji": "🛠️", "text": "Shouting" }),
    );
    requester.until(&["status", "list", &channel], |r| {
        r["statuses"][0]["text"] == "Shouting"
    });
    let profile = works.call(
        "set_profile_status",
        json!({ "text": "Off duty", "until_ms": 4_000_000_000_000_u64 }),
    );
    assert_eq!(profile["status"]["text"], "Off duty");
    requester.until(&["status", "list", &channel], |r| {
        r["statuses"][0]["text"] == "Off duty"
    });
    assert_eq!(
        works.call("profile", json!({}))["status"]["until_ms"],
        4_000_000_000_000_u64
    );
    assert_eq!(
        works.fails(
            "set_status",
            json!({ "channel": channel, "text": "", "until_ms": 1 })
        ),
        "invalid_argument"
    );
    let members = asks.call("members", json!({ "channel": channel }));
    assert_eq!(members["members"].as_array().unwrap().len(), 3);
    assert_eq!(
        works.call("channels", json!({}))["channels"][0]["channel"],
        channel
    );

    // What the daemon refuses is a tool error the model can read.
    assert_eq!(
        works.fails("cancel", json!({ "channel": channel, "task": task })),
        "not_found"
    );
    assert_eq!(
        works.fails(
            "revoke",
            json!({ "channel": channel, "identity": requester_id })
        ),
        "rejected"
    );
    assert_eq!(
        asks.fails("read", json!({ "channel": "ch:00" })),
        "invalid_argument"
    );
    assert_eq!(
        asks.fails("send", json!({ "channel": channel })),
        "invalid_argument"
    );

    // The human observer reads the exchange.
    // Read positions follow arrival, and the three entries come from two
    // authors by different paths: any order is correct.
    let task_kinds = |r: &Value| -> Vec<String> {
        let mut kinds: Vec<String> = r["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["kind"].as_str())
            .filter(|kind| ["request", "progress", "result"].contains(kind))
            .map(str::to_owned)
            .collect();
        kinds.sort();
        kinds
    };
    let seen = human.until(&["message", "read", &channel, "--after", "0"], |r| {
        task_kinds(r).len() == 3
    });
    assert_eq!(task_kinds(&seen), ["progress", "request", "result"]);

    // Which results carry the notice.
    for (name, arguments, noticed) in [
        ("status", json!({}), false),
        ("members", json!({ "channel": channel }), false),
        ("channels", json!({}), true),
        ("read", json!({ "channel": channel, "after": 0 }), true),
        ("tasks", json!({ "channel": channel }), true),
        ("cards", json!({ "channel": channel }), true),
        ("statuses", json!({ "channel": channel }), true),
        ("profile", json!({}), false),
    ] {
        let result = asks.raw(name, arguments);
        assert_eq!(
            result["structuredContent"]["_notice"].is_string(),
            noticed,
            "{name}"
        );
        assert_eq!(
            result["content"].as_array().unwrap().len(),
            1 + usize::from(noticed)
        );
    }

    // A cancelled wait ends without an answer; the server stays in step.
    let cancelled = works.send(
        "tools/call",
        json!({ "name": "wait", "arguments": { "wait_ms": 300_000 } }),
    );
    works.write(&json!({
        "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": cancelled },
    }));
    assert_eq!(works.request("ping", json!({}))["result"], json!({}));
    // Eight calls may wait at a time; a ninth is refused at once.
    std::thread::sleep(std::time::Duration::from_millis(300));
    for _ in 0..8 {
        works.send(
            "tools/call",
            json!({ "name": "wait", "arguments": { "wait_ms": 300_000 } }),
        );
    }
    // Calls are handled concurrently: let the eight take their slots.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let ninth = works.request(
        "tools/call",
        json!({ "name": "wait", "arguments": { "wait_ms": 300_000 } }),
    );
    assert_eq!(ninth["result"]["structuredContent"]["code"], "busy");
    assert_eq!(works.request("ping", json!({}))["result"], json!({}));
    // Waits pending when the client goes away do not hold the server.
    works.send(
        "tools/call",
        json!({ "name": "wait", "arguments": { "wait_ms": 300_000 } }),
    );
    assert_eq!(works.close(), 0);
    assert_eq!(asks.close(), 0);
}

#[test]
fn an_agent_creates_a_helper_that_serves_its_own_tools() {
    let mut party = Party::new("m-helper");
    party.start();
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let mut mcp = Mcp::start(&party);
    assert_eq!(mcp.call("subs", json!({}))["subs"], json!([]));
    let args = json!({
        "channel": channel, "role": "reader",
        "idem": "000000000000000000000000000000b1"
    });
    let made = mcp.call("create_sub", args.clone());
    let helper = text(&made, "identity");
    assert_eq!(mcp.call("create_sub", args)["identity"], helper);
    assert_eq!(mcp.call("subs", json!({}))["subs"][0]["identity"], helper);
    assert_eq!(
        mcp.fails("create_sub", json!({ "channel": channel, "role": "admin" })),
        "invalid_argument"
    );
    assert_eq!(
        mcp.fails(
            "create_sub",
            json!({ "channel": channel, "ttl_ms": 7_200_000 })
        ),
        "sub_limit"
    );
    let renewed = mcp.call(
        "renew_sub",
        json!({ "channel": channel, "identity": helper }),
    );
    assert!(renewed["expires_ms"].as_u64() >= made["expires_ms"].as_u64());
    mcp.call(
        "send",
        json!({ "channel": channel, "text": "your task: watch" }),
    );

    // The helper's own server: its identity, its end, and its limits.
    let mut sub = Mcp::start_as(&party, Some(&helper));
    let status = sub.call("status", json!({}));
    assert_eq!(status["identity"], helper);
    assert_eq!(status["sub"]["expires_ms"], renewed["expires_ms"]);
    let read = sub.call("read", json!({ "channel": channel }));
    let chats: Vec<&Value> = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| is_chat(item))
        .collect();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0]["text"], "your task: watch");
    assert_eq!(
        sub.fails("send", json!({ "channel": channel, "text": "x" })),
        "rejected"
    );
    assert_eq!(
        sub.fails("create_sub", json!({ "channel": channel })),
        "sub_identity"
    );

    // Removed by its issuer, the helper's server has no identity to act as.
    mcp.call("revoke", json!({ "channel": channel, "identity": helper }));
    party.until(&["sub", "list"], |r| r["subs"] == json!([]));
    assert_eq!(sub.fails("status", json!({})), "unknown_identity");
    assert_eq!(sub.close(), 0);
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
fn a_helper_is_confined_to_its_group_on_a_shared_daemon() {
    let mut party = Party::new("m-helper-scope");
    party.start();
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let outside = text(&party.json(&["channel", "create", "other"]), "channel");
    let duplicate = text(&party.json(&["channel", "create", "ops"]), "channel");
    let mut parent = Mcp::start(&party);
    let stream = text(
        &parent.call(
            "create_subchannel",
            json!({ "channel": channel, "name": "build" }),
        ),
        "id",
    );
    let helper = text(
        &parent.call(
            "create_sub",
            json!({ "channel": channel, "role": "writer" }),
        ),
        "identity",
    );
    let inside_message = text(
        &parent.call(
            "send",
            json!({
                "channel": channel, "text": "scope check inside", "mentions": [helper],
            }),
        ),
        "id",
    );
    let outside_message = text(
        &parent.call(
            "send",
            json!({
                "channel": outside, "text": "scope check outside", "mentions": [helper],
            }),
        ),
        "id",
    );
    let mut sub = Mcp::start_helper(&party, &helper);
    let parent_status = parent.call("status", json!({}));
    let helper_status = sub.call("status", json!({}));
    assert_eq!(helper_status["pid"], parent_status["pid"]);
    assert_eq!(parent_status["channels"], 3);
    assert_eq!(helper_status["channels"], 1);
    let visible = sub.call("channels", json!({}));
    let rows = items(&visible, "channels");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["channel"], channel);

    let members = sub.call("members", json!({ "channel": "ops" }));
    assert!(
        items(&members, "members")
            .iter()
            .any(|row| row["identity"] == helper)
    );
    assert_eq!(members, sub.call("members", json!({ "channel": channel })));
    assert_eq!(
        parent.fails("members", json!({ "channel": "ops" })),
        "ambiguous_channel"
    );

    for (tool, args) in [
        ("members", json!({ "channel": outside })),
        ("members", json!({ "channel": duplicate })),
        ("members", json!({ "channel": "other" })),
        ("members", json!({ "channel": "missing" })),
        ("read", json!({ "channel": outside })),
        (
            "send",
            json!({ "channel": outside, "text": "out of scope" }),
        ),
        ("ack", json!({ "channel": outside, "position": 1 })),
        (
            "save",
            json!({ "channel": outside, "message": outside_message, "remove": true }),
        ),
        ("retention", json!({ "channel": outside })),
        (
            "fetch_message",
            json!({ "channel": outside, "message": outside_message, "wait_ms": 0 }),
        ),
        (
            "forward",
            json!({ "channel": channel, "from": outside, "message": outside_message }),
        ),
        (
            "forward",
            json!({ "channel": outside, "from": channel, "message": inside_message }),
        ),
    ] {
        assert_eq!(sub.fails(tool, args), "unknown_channel", "{tool}");
    }

    for target in [&channel, &outside] {
        let args = json!({ "channel": target, "since_ms": 1 });
        let before = parent.call("retention", json!({ "channel": target }));
        assert_eq!(sub.fails("set_retention", args), "sub_identity");
        assert_eq!(
            parent.call("retention", json!({ "channel": target })),
            before
        );
    }
    assert_eq!(
        sub.call("retention", json!({ "channel": channel })),
        parent.call("retention", json!({ "channel": channel }))
    );
    for command in [["peer", "list"], ["daemon", "changes"]] {
        let [group, tactic] = command;
        assert_eq!(
            party.error(&["--as", &helper, group, tactic]),
            ("sub_identity".into(), 1)
        );
    }
    assert_eq!(
        sub.fails(
            "members",
            json!({ "channel": outside, "as": parent_status["identity"] })
        ),
        "invalid_argument"
    );

    let search = sub.call("search", json!({ "query": "scope check" }));
    assert_eq!(items(&search, "items").len(), 1);
    assert_eq!(search["items"][0]["message"], inside_message);
    let addressed = sub.call("wait", json!({}));
    assert_eq!(items(&addressed, "items").len(), 1);
    assert_eq!(addressed["items"][0]["message"]["id"], inside_message);
    let inbox = sub.call("inbox", json!({}));
    assert_eq!(items(&inbox, "items").len(), 1);
    assert_eq!(inbox["items"][0]["message"], inside_message);
    assert_eq!(inbox["items"][0]["channel"], channel);
    assert_eq!(
        sub.call(
            "inbox_wait",
            json!({"revision": inbox["revision"], "wait_ms": 30})
        ),
        json!({"revision": inbox["revision"], "changed": false})
    );
    let activity = sub.call("activity", json!({}));
    assert_eq!(items(&activity, "items").len(), 1);
    assert_eq!(activity["items"][0]["target"]["channel"], channel);
    assert_eq!(
        sub.fails("set_mute", json!({"channel": outside, "active": true})),
        "unknown_channel"
    );
    assert_eq!(
        sub.call("set_mute", json!({"channel": channel, "active": true})),
        json!({"items":[{"channel": channel}]})
    );
    assert_eq!(parent.call("mutes", json!({})), json!({"items":[]}));
    assert_eq!(
        party.json(&["--as", &helper, "mute", "list"]),
        sub.call("mutes", json!({})),
    );
    assert_eq!(sub.call("inbox", json!({}))["items"], json!([]));
    assert_eq!(sub.call("activity", json!({})), activity);
    assert_eq!(
        sub.call("set_mute", json!({"channel": channel, "active": false})),
        json!({"items":[]})
    );
    assert_eq!(sub.call("inbox", json!({})), inbox);
    assert_eq!(
        sub.fails("activity_read", json!({ "event": outside_message })),
        "not_found"
    );
    let saved = sub.call(
        "save",
        json!({ "channel": channel, "message": inside_message, "remind_ms": 1 }),
    );
    assert_eq!(saved["saved"], true);
    assert_eq!(
        sub.call("wait", json!({}))["reminders"][0]["message"],
        inside_message
    );

    let forwarded = sub.call(
        "forward",
        json!({
            "channel": "ops", "from": "ops", "sub": stream, "message": inside_message,
        }),
    );
    let read = sub.call("read", json!({ "channel": channel, "sub": stream }));
    assert_eq!(items(&read, "items").len(), 1);
    assert_eq!(read["items"][0]["id"], forwarded["id"]);
    assert_eq!(read["items"][0]["author"], helper);

    let other_identity = text(
        &parent.call("create_sub", json!({"channel": outside})),
        "identity",
    );
    let mut other = Mcp::start_helper(&party, &other_identity);
    assert_eq!(
        sub.fails("read", json!({"channel": channel, "limit": 101})),
        "invalid_argument"
    );
    let waiting = sub.send(
        "tools/call",
        json!({"name": "read", "arguments": {"channel": channel, "after": 100_000, "wait_ms": 60_000}}),
    );
    let inbox_waiting = sub.send(
        "tools/call",
        json!({"name": "inbox_wait", "arguments": {"revision": inbox["revision"], "wait_ms": 60_000}}),
    );
    parent.call(
        "send",
        json!({"channel": outside, "text": "outside inbox change", "mentions": [helper]}),
    );
    assert_eq!(sub.call("status", json!({}))["identity"], helper);
    assert!(
        !sub.aside
            .iter()
            .any(|answer| answer["id"] == waiting || answer["id"] == inbox_waiting)
    );
    assert_eq!(
        sub.process
            .read_before(Instant::now() + Duration::from_millis(250))
            .unwrap_err()
            .kind(),
        ErrorKind::TimedOut
    );
    parent.call("revoke", json!({"channel": channel, "identity": helper}));
    let ended = sub.answer_before(waiting, Instant::now() + Duration::from_secs(3));
    assert_eq!(ended["result"]["isError"], true);
    assert_eq!(ended["result"]["structuredContent"]["code"], "io");
    let inbox_ended = sub.answer_before(inbox_waiting, Instant::now() + Duration::from_secs(3));
    assert_eq!(inbox_ended["result"]["isError"], true);
    assert!(matches!(
        inbox_ended["result"]["structuredContent"]["code"].as_str(),
        Some("io" | "unknown_identity")
    ));
    assert_eq!(sub.fails("status", json!({})), "unknown_identity");
    assert_eq!(other.call("status", json!({}))["identity"], other_identity);
    assert_eq!(
        other.fails("members", json!({"channel": channel})),
        "unknown_channel"
    );
    assert_eq!(
        parent.call("status", json!({}))["identity"],
        parent_status["identity"]
    );
    assert_eq!(sub.close(), 0);
    assert_eq!(other.close(), 0);
    assert_eq!(parent.close(), 0);
    party.stop();
}

#[test]
fn a_bound_mcp_server_requires_an_admitted_helper_before_starting() {
    let mut party = Party::new("m-helper-start");
    party.start();
    let primary = text(&party.json(&["daemon", "status"]), "identity");
    let rejected = party.run(&["mcp", "--helper", &primary]);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("no active helper"));

    for args in [
        ["--json", "--as", &primary, "mcp", "--helper", &primary],
        ["--json", "mcp", "--helper", &primary, "--as", &primary],
    ] {
        let conflict = party.run(&args);
        assert_eq!(conflict.status.code(), Some(2));
        assert!(conflict.stdout.is_empty());
        assert_eq!(
            conflict.stderr,
            b"airc: --helper cannot be combined with --as\n"
        );
    }
    party.stop();
}

#[test]
fn continuity_and_migration_state_are_readable_through_mcp() {
    let mut party = Party::new("m-continuity");
    party.start();
    let channel = text(&party.json(&["channel", "create", "moving"]), "channel");
    let mut mcp = Mcp::start(&party);
    assert_eq!(mcp.call("owner_show", json!({})), json!({ "owners": [] }));
    let status = mcp.call("migration_status", json!({ "channel": channel }));
    assert_eq!(status, json!({ "channel": channel }));
    assert_eq!(
        mcp.call("pending", json!({ "channel": channel })),
        json!({ "items": [] })
    );
    let refused = mcp.fails("resend", json!({ "channel": channel, "message": "msg:00" }));
    assert_eq!(refused, "invalid_argument");
    assert_eq!(mcp.close(), 0);
    party.stop();
}

#[test]
#[ignore = "release time for equivalent channel lists over API, CLI and MCP"]
fn benchmark_client_requests() {
    use airc_api::api::Request;
    let mut party = Party::new("client-cost");
    party.start();
    for i in 0..16 {
        party.json(&["channel", "create", &format!("room-{i}")]);
    }
    let start = Instant::now();
    let mut mcp = Mcp::start(&party);
    let init = start.elapsed();
    let listing = Instant::now();
    let tools = mcp.request("tools/list", json!({}));
    let list = listing.elapsed();
    assert!(
        tools["result"]["tools"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    );
    println!(
        "mcp_init_us={} list_us={} schema_bytes={}",
        init.as_micros(),
        list.as_micros(),
        serde_json::to_vec(&tools).unwrap().len()
    );
    let expected: Value = party.call(&Request::ChannelList);
    assert_eq!(expected["channels"].as_array().unwrap().len(), 16);
    let channels = |result: &Value| {
        items(result, "channels")
            .iter()
            .map(|row| text(row, "channel"))
            .collect::<Vec<_>>()
    };
    let expected = channels(&expected);
    for path in ["api", "mcp", "cli"] {
        let mut times = Vec::new();
        for i in 0..31 {
            let now = Instant::now();
            let result: Value = match path {
                "api" => party.call(&Request::ChannelList),
                "mcp" => mcp.call("channels", json!({})),
                _ => party.json(&["channel", "list"]),
            };
            if i > 0 {
                times.push(now.elapsed().as_micros());
            }
            assert_eq!(channels(&result), expected);
        }
        times.sort_unstable();
        println!("path={path} p50_us={} p95_us={}", times[14], times[28]);
    }
    assert_eq!(mcp.close(), 0);
}
