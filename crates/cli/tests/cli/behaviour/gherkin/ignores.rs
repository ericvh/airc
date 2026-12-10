use super::{Channel, Scenario};
use crate::common::{Party, invite_writer, text};
use cucumber::{given, then, when};
use serde_json::Value;

impl Channel {
    fn chat_read(&self, read: &str, actor: &str, body: &str, include_ignored: bool) -> Value {
        let channel = self.channel.as_str();
        let id = self.messages[body].as_str();
        let mut args = match read {
            "live" => vec!["message", "read", channel],
            "history" | "timeline" => vec!["message", read, channel],
            "thread" | "context" | "fetch" => vec!["message", read, channel, id],
            "search" => vec!["message", "search", body],
            _ => unreachable!("read restricted by the step pattern"),
        };
        if include_ignored {
            args.push("--include-ignored");
        }
        self.parties[actor].json(&args)
    }
}

fn read_page<'a>(result: &'a Value, read: &str) -> &'a Value {
    match read {
        "timeline" | "context" => &result["page"],
        _ => result,
    }
}

fn read_message<'a>(result: &'a Value, read: &str, id: &str) -> Option<&'a Value> {
    match read {
        "thread" => Some(&result["root"]).filter(|root| root["id"] == id),
        "fetch" => Some(result).filter(|item| item["id"] == id),
        _ => {
            let key = if read == "search" { "message" } else { "id" };
            read_page(result, read)["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item[key] == id)
        }
    }
}

#[when(regex = r#"^(\w+) (adds|removes) an ignore for the message "([^"]+)"$"#)]
fn message_ignore(s: &mut Scenario, actor: String, action: String, body: String) {
    let channel = s.channel();
    let action = if action == "adds" { "add" } else { "remove" };
    channel.parties[&actor].json(&[
        "ignore",
        action,
        &channel.messages[&body],
        "--channel",
        &channel.channel,
    ]);
}

#[then(
    regex = r#"^(\w+)'s (live|history|timeline|thread|context|search) omits the content of "([^"]+)" and reports (\d+) omissions?$"#
)]
fn omitted(s: &mut Scenario, actor: String, read: String, body: String, count: u64) {
    let channel = s.channel();
    let result = channel.chat_read(&read, &actor, &body, false);
    let message = read_message(&result, &read, &channel.messages[&body]);
    assert_eq!(read_page(&result, &read)["omitted"], count, "{result}");
    if read == "thread" {
        assert_eq!(message.expect("thread root placeholder")["text"], "");
    } else {
        assert!(message.is_none(), "{result}");
    }
}

#[then(regex = r#"^(\w+)'s fetch of "([^"]+)" reports that it is ignored$"#)]
fn fetch_ignored(s: &mut Scenario, actor: String, body: String) {
    let channel = s.channel();
    assert_eq!(
        channel.parties[&actor].error(&[
            "message",
            "fetch",
            &channel.channel,
            &channel.messages[&body],
        ]),
        ("ignored".to_owned(), 1)
    );
}

#[then(
    regex = r#"^(\w+)'s (live|history|timeline|thread|context|search|fetch) with ignored messages includes "([^"]+)" marked as ignored$"#
)]
fn included(s: &mut Scenario, actor: String, read: String, body: String) {
    let channel = s.channel();
    let id = &channel.messages[&body];
    let result = if read == "history" {
        // Delivery can follow the send step. The visible ID controls the
        // later absence checks without implying the ignore is working.
        channel.parties[&actor].until(
            &["message", "history", &channel.channel, "--include-ignored"],
            |result| read_message(result, &read, id).is_some(),
        )
    } else {
        channel.chat_read(&read, &actor, &body, true)
    };
    let item = read_message(&result, &read, id).unwrap_or_else(|| panic!("missing {id}: {result}"));
    let field = if read == "search" { "preview" } else { "text" };
    assert_eq!(item[field], body, "{item}");
    assert_eq!(item["ignored"], true, "{item}");
}

#[then(regex = r#"^(\w+)'s history includes "([^"]+)"$"#)]
fn history_includes(s: &mut Scenario, actor: String, body: String) {
    let channel = s.channel();
    let result = channel.chat_read("history", &actor, &body, false);
    let item = read_message(&result, "history", &channel.messages[&body])
        .unwrap_or_else(|| panic!("missing {body}: {result}"));
    assert_eq!(item["text"], body, "{item}");
}

#[given(regex = r"^(\w+) and (\w+) share a second channel$")]
fn second_channel(s: &mut Scenario, owner: String, writer: String) {
    let channel = s.channel();
    let owner = &channel.parties[&owner];
    let second = text(
        &owner.json(&["channel", "create", "Second channel"]),
        "channel",
    );
    invite_writer(owner, &channel.parties[&writer], &second);
    assert!(channel.second_channel.replace(second).is_none());
}

#[given(regex = r#"^(\w+) sends "([^"]+)" in their second channel$"#)]
fn send_second(s: &mut Scenario, actor: String, body: String) {
    let channel = s.channel();
    let second = channel.second_channel.as_deref().unwrap();
    let id = text(
        &channel.parties[&actor].json(&["message", "send", second, &body]),
        "id",
    );
    channel.remember(&body, id);
}

#[given(regex = r#"^(\w+) receives "([^"]+)" in their second channel$"#)]
fn receive_second(s: &mut Scenario, actor: String, body: String) {
    let channel = s.channel();
    let second = channel.second_channel.as_deref().unwrap();
    let id = &channel.messages[&body];
    channel.parties[&actor].until(&["message", "history", second], |result| {
        read_message(result, "history", id).is_some_and(|item| item["text"] == body)
    });
}

#[then(regex = r#"^(\w+)'s history in their second channel (includes|omits) "([^"]+)"$"#)]
fn second_history(s: &mut Scenario, actor: String, expectation: String, body: String) {
    let channel = s.channel();
    let second = channel.second_channel.as_deref().unwrap();
    let result = channel.parties[&actor].json(&["message", "history", second]);
    let item = read_message(&result, "history", &channel.messages[&body]);
    match expectation.as_str() {
        "includes" => assert_eq!(item.expect("message in the second channel")["text"], body),
        "omits" => {
            assert!(item.is_none(), "{result}");
            assert_eq!(result["omitted"], 1, "{result}");
        }
        _ => unreachable!("expectation restricted by the step pattern"),
    }
}

#[given(regex = r"^(\w+) ignores (\w+) (in their first channel|in every channel)$")]
#[when(regex = r"^(\w+) ignores (\w+) (in their first channel|in every channel)$")]
fn identity_ignore(s: &mut Scenario, actor: String, author: String, scope: String) {
    set_identity_ignore(s, &actor, &author, &scope, "add");
}

#[when(regex = r"^(\w+) removes the ignore of (\w+) (in their first channel|in every channel)$")]
fn remove_identity_ignore(s: &mut Scenario, actor: String, author: String, scope: String) {
    set_identity_ignore(s, &actor, &author, &scope, "remove");
}

fn set_identity_ignore(s: &mut Scenario, actor: &str, author: &str, scope: &str, action: &str) {
    let channel = s.channel();
    let key = text(
        &channel.parties[author].json(&["daemon", "status"]),
        "identity",
    );
    let mut args = vec!["ignore", action, key.as_str()];
    if scope == "in their first channel" {
        args.extend(["--channel", &channel.channel]);
    }
    channel.parties[actor].json(&args);
}

#[when(regex = r#"^(\w+) mentions (\w+) in (the message|a task request) "([^"]+)"$"#)]
fn mention(s: &mut Scenario, author: String, recipient: String, kind: String, body: String) {
    let channel = s.channel();
    let recipient = text(
        &channel.parties[&recipient].json(&["daemon", "status"]),
        "identity",
    );
    let operation = if kind == "the message" {
        ["message", "send"]
    } else {
        ["task", "request"]
    };
    let id = text(
        &channel.parties[&author].json(&[
            operation[0],
            operation[1],
            &channel.channel,
            &body,
            "--mention",
            &recipient,
        ]),
        "id",
    );
    channel.remember(&body, id);
}

#[then(regex = r"^(\w+)'s (mention inbox|Activity) has no items$")]
fn no_activity(s: &mut Scenario, actor: String, surface: String) {
    let channel = s.channel();
    let args = if surface == "mention inbox" {
        &["message", "mentions"][..]
    } else {
        &["activity"]
    };
    let result = channel.parties[&actor].json(args);
    assert_eq!(result["items"], serde_json::json!([]), "{result}");
}

#[then(regex = r"^(\w+) has no unread messages in their first channel$")]
fn unread(s: &mut Scenario, actor: String) {
    let channel = s.channel();
    let result = channel.parties[&actor].json(&["channel", "list"]);
    let row = result["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["channel"] == channel.channel)
        .expect("the channel must be listed");
    assert_eq!(row["unread"], 0, "{row}");
}

#[when(regex = r"^(\w+) goes offline$")]
fn offline(s: &mut Scenario, actor: String) {
    s.channel().parties.get_mut(&actor).unwrap().stop();
}

#[when(regex = r"^(\w+) joins through (\w+)$")]
fn join(s: &mut Scenario, member: String, owner: String) {
    let channel = s.channel();
    let mut guest = Party::new(&member);
    guest.start();
    invite_writer(&channel.parties[&owner], &guest, &channel.channel);
    assert!(channel.parties.insert(member, guest).is_none());
}

#[when(regex = r"^(\w+) restores the daemon from a backup$")]
fn restore(s: &mut Scenario, actor: String) {
    let channel = s.channel();
    let party = channel.parties.get_mut(&actor).unwrap();
    let mut restored = Party::uninitialized("restored-ignores");
    party.json(&["daemon", "backup", "--to", restored.dir.to_str().unwrap()]);
    party.stop();
    restored.start();
    *party = restored;
}
