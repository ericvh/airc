//! Process contracts for scoped batch writes.

use crate::common::{Party, items, text};
use serde_json::{Value, json};

#[test]
fn a_batch_uses_the_subchannel_given_on_the_command_line() {
    let mut party = Party::new("batched-subchannel");
    party.start();
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    let sub = text(
        &party.json(&["subchannel", "create", &channel, "build"]),
        "id",
    );
    let input = json!({ "text": "in the build stream", "sub": "wrong sub-channel" });
    let (out, err, exit) = party.plain(
        &[
            "--json", "message", "send", &channel, "--sub", &sub, "--batch",
        ],
        Some(&input.to_string()),
    );
    assert_eq!((exit, err.as_str()), (0, ""));
    let response: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(response["ok"], true);
    let message = &items(
        &party.json(&["message", "read", &channel, "--sub", &sub, "--after", "0"]),
        "items",
    )[0];
    assert_eq!(message["id"], response["result"]["id"]);
    assert_eq!(message["sub"], sub);
    assert_eq!(message["text"], "in the build stream");
}

#[test]
fn task_batches_report_failures_and_continue_with_the_next_record() {
    let mut party = Party::new("batched-task");
    party.start();
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    let task = text(
        &party.json(&["task", "request", &channel, "check the build"]),
        "id",
    );
    let progress = json!({
        "op": "stop", "channel": "wrong channel", "task": task, "text": "checking"
    });
    let (out, err, exit) = party.plain(
        &["--json", "task", "progress", &channel, "--batch"],
        Some(&format!("{{}}\n{progress}\n")),
    );
    assert_eq!((exit, err.as_str()), (1, ""));
    let records: Vec<Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["error"]["code"], "invalid_argument");
    assert_eq!(records[1]["ok"], true);
    assert_eq!(records[1]["result"]["channel"], channel);

    let result = json!({ "task": task, "success": true, "text": "passed" });
    let (out, err, exit) = party.plain(
        &["--plain", "task", "result", &channel, "--batch"],
        Some(&format!("\n[]\n{result}\n")),
    );
    let tasks = items(&party.json(&["task", "list", &channel]), "tasks");
    let written = text(&tasks[0]["ended_by"], "id");
    assert_eq!(exit, 1);
    assert_eq!(out, format!("-\n{written}\n"));
    assert_eq!(err, "airc: record 2: not a record of this command\n");
    assert_eq!(tasks[0]["state"], "succeeded");
    assert_eq!(tasks[0]["progress"], 1);
}

#[test]
fn jsonl_batch_skips_blank_lines_and_keeps_record_order() {
    let mut party = Party::new("batch-records");
    party.start();
    let channel = text(&party.json(&["channel", "create", "records"]), "channel");
    let command = ["--json", "message", "send", &channel, "--batch"];
    assert_eq!(
        party.plain(&command, Some("\n\n")),
        (String::new(), String::new(), 0)
    );

    let (out, err, exit) = party.plain(
        &command,
        Some(include_str!("../fixtures/mixed-batch.jsonl")),
    );
    assert_eq!((err.as_str(), exit), ("", 1));
    let records: Vec<Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let outcomes: Vec<bool> = records
        .iter()
        .map(|line| line["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(outcomes, [true, false, true, false, true]);
    for index in [1, 3] {
        assert_eq!(records[index]["error"]["code"], "invalid_argument");
    }
    for index in [0, 2, 4] {
        assert_eq!(records[index]["result"]["channel"], channel);
    }
    assert_eq!(party.chats(&channel), ["first", "second", "third"]);
}
