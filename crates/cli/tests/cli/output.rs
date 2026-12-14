use crate::common::{Party, is_chat, items, pair, text};
use predicates::prelude::*;
use serde_json::Value;

#[test]
fn usage_errors_hide_compact_bearers_in_arguments() {
    let party = Party::new("compact-usage");
    let bearer = "contact:v3.synthetic_bearer";
    let (out, err, status) = party.plain(&["contact", "resolve", bearer], None);
    assert_eq!(status, 2);
    assert!(out.is_empty());
    assert!(err.contains("[redacted compact token]"));
    assert!(!err.contains("synthetic_bearer"));

    let (out, err, status) = party.plain(&["--json", "contact", "resolve", bearer], None);
    assert_eq!(status, 2);
    assert!(err.is_empty());
    assert!(!out.contains("synthetic_bearer"));
    let result: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(result["error"]["code"], "usage");
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("[redacted compact token]")
    );
}

#[test]
fn compact_bearers_stay_out_of_daemon_diagnostics() {
    use airc_crypto::suites::Hybrid;

    let mut issuer = Party::new_with_suite("compact-issuer-log", Hybrid::ID);
    let mut holder = Party::new_with_suite("compact-holder-log", Hybrid::ID);
    for daemon in [&mut issuer, &mut holder] {
        daemon.start_daemon_with(
            &assert_cmd::cargo::cargo_bin("airc"),
            &["--no-relay", "--loopback"],
            &[("AIRC_LOG", "trace")],
        );
    }
    let issued = issuer.json(&["contact", "issue"]);
    let token = text(&issued, "contact");
    let (out, err, status) = holder.plain(&["--json", "contact", "resolve"], Some(&token));
    assert_eq!(status, 0);
    assert!(err.is_empty());
    assert!(!out.contains(&token));

    let malformed = "invite:v4.synthetic_bearer";
    let (out, err, status) = holder.plain(&["--json", "channel", "join", "-"], Some(malformed));
    assert_eq!(status, 1);
    assert!(err.is_empty());
    assert!(!out.contains(malformed));
    for daemon in [&mut issuer, &mut holder] {
        daemon.stop();
        let log = daemon.daemon_log();
        assert!(log.contains("TRACE"), "trace logging was not enabled");
        assert!(!log.contains(&token));
        assert!(!log.contains(malformed));
    }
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
    let first_chat = all.iter().position(is_chat).unwrap();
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
    // Fields at their default, as an owner that is the author, no asserted
    // kind and no hops, are absent.
    assert!(
        all.iter()
            .all(|i| i.get("owner").is_none_or(Value::is_string)
                && i.get("author_kind").is_none_or(Value::is_string)
                && i.get("hops").is_none_or(Value::is_u64))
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
    assert!(out.lines().count() == 1 && out.split('\t').count() == 7);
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
        snapshot_path => concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs"),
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
