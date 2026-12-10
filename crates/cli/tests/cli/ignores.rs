use crate::common::{Party, invite_writer, pair, text};

fn has_message(page: &serde_json::Value, id: &str) -> bool {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["id"] == id)
}

#[test]
fn private_ignores_hide_threads_across_surfaces_and_survive_backup() {
    let (mut reader, author, channel) = pair(("ignore-reader", "ignore-author"));
    let mut third = Party::new("ignore-third");
    third.start();
    invite_writer(&reader, &third, &channel);
    let identity = text(&reader.json(&["daemon", "status"]), "identity");
    let root = text(
        &author.json(&[
            "message",
            "send",
            &channel,
            "ignored conversation",
            "--mention",
            &identity,
        ]),
        "id",
    );
    reader.until(&["message", "history", &channel], |page| {
        has_message(page, &root)
    });
    third.until(&["message", "history", &channel], |page| {
        has_message(page, &root)
    });
    reader.json(&["message", "save", &channel, &root]);
    let filter = ["ignore", "add", &root, "--channel", &channel];
    let before = reader.json(&["message", "read", &channel]);
    let rules = reader.json(&filter);
    assert_eq!(reader.json(&filter), rules);
    assert_eq!(reader.json(&["ignore", "list"]), rules);
    let (plain, stderr, code) = reader.plain(&["--plain", "ignore", "list"], None);
    assert_eq!(
        (plain, stderr, code),
        (format!("message\t{root}\t{channel}\n"), String::new(), 0)
    );
    assert_eq!(reader.error(&["ignore", "add", &root]), ("usage".into(), 2));

    let reply = text(
        &third.json(&[
            "message",
            "send",
            &channel,
            "ignored conversation reply",
            "--reply-to",
            &root,
            "--mention",
            &identity,
        ]),
        "id",
    );
    reader.until(
        &["message", "history", &channel, "--include-ignored"],
        |page| {
            page["items"].as_array().unwrap().iter().any(|item| {
                item["id"] == reply && item["ignored"] == true && item["addressed"] == false
            })
        },
    );
    let page = reader.json(&["message", "read", &channel]);
    assert_eq!(page["cursor"], before["cursor"]);
    assert_eq!(page["omitted"], 2);
    assert!(!has_message(&page, &root) && !has_message(&page, &reply));
    assert_eq!(reader.json(&["message", "history", &channel])["omitted"], 2);
    assert_eq!(
        reader.json(&["message", "timeline", &channel])["page"]["omitted"],
        1
    );
    assert_eq!(
        reader.json(&["message", "context", &channel, &root])["page"]["omitted"],
        2
    );
    let thread = reader.json(&["message", "thread", &channel, &root]);
    assert_eq!(thread["root"]["text"], "");
    assert_eq!(thread["omitted"], 2);
    assert_eq!(thread["replies"], serde_json::json!([]));
    assert_eq!(
        reader.json(&["message", "search", "ignored conversation"])["omitted"],
        2
    );
    assert_eq!(
        reader.error(&["message", "fetch", &channel, &root]),
        ("ignored".into(), 1)
    );
    assert_eq!(
        reader.json(&["message", "fetch", &channel, &root, "--include-ignored"])["ignored"],
        true
    );
    for request in [
        &["message", "mentions"][..],
        &["message", "wait"],
        &["message", "later"],
        &["activity", "--kind", "mention"],
    ] {
        assert_eq!(reader.json(request)["items"], serde_json::json!([]));
    }
    author.until(&["message", "history", &channel], |page| {
        has_message(page, &reply)
    });

    let mut restored = Party::uninitialized("ignore-restored");
    reader.json(&["daemon", "backup", "--to", restored.dir.to_str().unwrap()]);
    reader.stop();
    restored.start();
    assert_eq!(restored.json(&["ignore", "list"]), rules);
    assert_eq!(
        restored.json(&["message", "history", &channel])["omitted"],
        2
    );
    let restore = ["ignore", "remove", &root, "--channel", &channel];
    assert_eq!(restored.json(&restore)["items"], serde_json::json!([]));
    assert_eq!(restored.json(&restore)["items"], serde_json::json!([]));
    assert!(has_message(
        &restored.json(&["message", "history", &channel]),
        &reply
    ));
}

#[test]
fn scoped_identity_ignores_leave_protocol_entries_and_other_channels_visible() {
    let (reader, author, first) = pair(("ignore-scope-reader", "ignore-scope-author"));
    let second = text(
        &reader.json(&["channel", "create", "ignore second"]),
        "channel",
    );
    invite_writer(&reader, &author, &second);
    let identity = text(&reader.json(&["daemon", "status"]), "identity");
    let author_key = text(&author.json(&["daemon", "status"]), "identity");
    reader.json(&["message", "read", &first, "--ack"]);
    reader.json(&["ignore", "add", &author_key, "--channel", &first]);
    let before = reader.json(&["channel", "list"])["channels"].clone();
    let hidden = text(
        &author.json(&[
            "message",
            "send",
            &first,
            "scope hidden",
            "--mention",
            &identity,
        ]),
        "id",
    );
    let visible = text(
        &author.json(&["message", "send", &second, "scope visible"]),
        "id",
    );
    reader.until(
        &["message", "history", &first, "--include-ignored"],
        |page| has_message(page, &hidden),
    );
    reader.until(&["message", "history", &second], |page| {
        has_message(page, &visible)
    });
    let unread = |list: &serde_json::Value| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|item| item["channel"] == first)
            .unwrap()["unread"]
            .clone()
    };
    assert_eq!(
        unread(&reader.json(&["channel", "list"])["channels"]),
        unread(&before)
    );

    let task = text(
        &author.json(&[
            "task",
            "request",
            &first,
            "protocol stays visible",
            "--mention",
            &identity,
        ]),
        "id",
    );
    reader.until(&["message", "wait"], |page| {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["message"]["id"] == task)
    });
    assert!(!has_message(
        &reader.json(&["message", "history", &first]),
        &hidden
    ));
    assert!(has_message(
        &reader.json(&["message", "history", &first]),
        &task
    ));
    reader.json(&["ignore", "add", &author_key]);
    assert!(!has_message(
        &reader.json(&["message", "history", &second]),
        &visible
    ));
}

#[test]
fn an_owner_ignore_holds_across_a_verified_rotation() {
    let (reader, author, channel) = pair(("ignore-owner-reader", "ignore-owner-author"));
    let recovery = Party::new("ignore-owner-recovery");
    let recovery_key = text(&recovery.json(&["identity", "show"]), "identity");
    let mut replacement = Party::new("ignore-owner-replacement");
    let next = replacement.json(&["identity", "show"]);
    let contact = text(&next, "contact");
    let files = tempfile::tempdir().unwrap();
    let path = |name: &str| files.path().join(name).to_str().unwrap().to_owned();
    let enrollment = path("enrollment");
    let owner = text(
        &author.json(&[
            "owner",
            "enroll",
            "--recovery",
            &recovery_key,
            "--threshold",
            "1",
            "--to",
            &enrollment,
        ]),
        "owner",
    );

    let record = |statement: &str, first: &str, second: &str, signer: &Party| {
        let first = path(first);
        let second = path(second);
        author.json(&["owner", "endorse", statement, "--to", &first]);
        signer.json(&["owner", "endorse", statement, "--to", &second]);
        for party in [&author, &reader, &replacement] {
            party.json(&[
                "owner",
                "submit",
                statement,
                "--endorsement",
                &first,
                "--endorsement",
                &second,
            ]);
        }
    };
    record(&enrollment, "old-author", "old-signer", &recovery);
    reader.json(&["ignore", "add", &owner]);
    let old = text(
        &author.json(&["message", "send", &channel, "earlier owner key"]),
        "id",
    );
    reader.until(
        &["message", "history", &channel, "--include-ignored"],
        |page| has_message(page, &old),
    );
    assert!(!has_message(
        &reader.json(&["message", "history", &channel]),
        &old
    ));

    let rotation = path("rotation");
    author.json(&[
        "owner",
        "rotate",
        "--replacement",
        &contact,
        "--to",
        &rotation,
    ]);
    record(
        &rotation,
        "rotating-author",
        "replacement-author",
        &replacement,
    );
    replacement.start();
    invite_writer(&reader, &replacement, &channel);
    let new = text(
        &replacement.json(&["message", "send", &channel, "new owner key"]),
        "id",
    );
    reader.until(
        &["message", "history", &channel, "--include-ignored"],
        |page| has_message(page, &new),
    );
    let page = reader.json(&["message", "history", &channel]);
    assert!(!has_message(&page, &old) && !has_message(&page, &new));
    reader.json(&["ignore", "remove", &owner]);
    assert!(has_message(
        &reader.json(&["message", "history", &channel]),
        &new
    ));
}
