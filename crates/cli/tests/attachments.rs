//! Attachment transfer and local file behavior.

use std::fs;

mod common;
use common::*;

#[test]
fn a_multichunk_attachment_survives_sync_and_restart() {
    let (alice, mut bob, channel) = pair(("attachments-alice", "attachments-bob"));
    let bytes: Vec<_> = (0..77_031).map(|index| (index % 251) as u8).collect();
    let input = alice.dir.join("report.bin");
    fs::write(&input, &bytes).unwrap();
    let attach = [
        "message",
        "attach",
        &channel,
        input.to_str().unwrap(),
        "--text",
        "report attached",
        "--idem",
        "00000000000000000000000000000055",
    ];
    let id = text(&alice.json(&attach), "id");
    assert_eq!(text(&alice.json(&attach), "id"), id);
    let read = bob.until(&["message", "read", &channel, "--after", "0"], |value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id)
    });
    let messages = items(&read, "items");
    assert!(
        messages
            .iter()
            .all(|item| item["kind"] != "attachment_piece")
    );
    let item = messages.iter().find(|item| item["id"] == id).unwrap();
    let reference = &item["attachments"][0];
    assert_eq!(reference["name"], "report.bin");
    assert_eq!(reference["size"], bytes.len());
    let blob = text(reference, "blob");
    let output = bob.dir.join("download.bin");
    let download = [
        "message",
        "download",
        &channel,
        &id,
        &blob,
        output.to_str().unwrap(),
    ];
    bob.json(&download);
    assert_eq!(fs::read(&output).unwrap(), bytes);
    assert_eq!(bob.error(&download), ("invalid_argument".into(), 1));
    assert_eq!(fs::read(&output).unwrap(), bytes);

    bob.stop();
    fs::remove_file(&output).unwrap();
    bob.start();
    bob.json(&download);
    assert_eq!(fs::read(&output).unwrap(), bytes);
}
