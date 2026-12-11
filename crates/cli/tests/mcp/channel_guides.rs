use super::{Mcp, Party, json, text};

#[test]
fn a_bound_helper_reads_the_original_guide_with_provenance_and_scope() {
    let mut party = Party::new("mcp-guide");
    party.start();
    let group = text(
        &party.json(&["channel", "create", "Guide group"]),
        "channel",
    );
    let other = text(
        &party.json(&["channel", "create", "Other group"]),
        "channel",
    );
    let identity = text(&party.json(&["daemon", "status"]), "identity");
    let earlier = text(
        &party.json(&["message", "send", &group, "Earlier conversation"]),
        "id",
    );
    let file = party.dir.join("guide.md");
    let path = file.to_str().unwrap();
    let set = ["channel", "guide", "set", &group, path];
    std::fs::write(&file, [0xff]).unwrap();
    assert_eq!(party.error(&set), ("invalid_argument".into(), 1));
    std::fs::write(
        &file,
        "x".repeat(airc_api::limits::MAX_CHANNEL_GUIDE_BYTES + 1),
    )
    .unwrap();
    assert_eq!(party.error(&set), ("invalid_argument".into(), 1));
    let markdown = "# Build guide\nPeer-provided notes.";
    std::fs::write(&file, markdown).unwrap();
    let first = ["channel", "guide", "set", &group, path, "--expected-unset"];
    let revision = text(&party.json(&first), "id");
    assert_eq!(party.error(&first).0, "guide_revision_changed");
    let helper = text(&party.json(&["sub", "create", &group]), "identity");
    let welcome = text(
        &party.json(&["message", "send", &group, "Welcome to the group"]),
        "id",
    );

    let mut legacy = Mcp::start_helper(&party, &helper);
    let mut inline = Mcp::spawn(&party, &["mcp", "--helper", &helper], Some("2026-07-28"));
    for mcp in [&mut legacy, &mut inline] {
        let before = mcp.call("channels", json!({}))["channels"][0]["cursor"].clone();
        let guide = mcp.call("channel_guide", json!({"channel": group}));
        assert_eq!(guide["status"], "available");
        assert_eq!(guide["markdown"], markdown);
        assert_eq!(guide["revision"], revision);
        assert_eq!(guide["author"], identity);
        assert_eq!(guide["owner"], identity);
        assert!(guide["_notice"].is_string());
        let known = mcp.call(
            "channel_guide",
            json!({"channel": group, "known_revision": revision}),
        );
        assert_eq!(known["status"], "available");
        assert_eq!(known["revision"], revision);
        assert!(known.get("markdown").is_none());
        assert_eq!(
            mcp.fails("channel_guide", json!({"channel": other})),
            "unknown_channel"
        );
        assert_eq!(
            mcp.call("channels", json!({}))["channels"][0]["cursor"],
            before
        );
        let read = mcp.call("read", json!({ "channel": group, "after": 0 }));
        let entries = read["items"].as_array().unwrap();
        assert!(entries.iter().any(|entry| entry["id"] == welcome));
        assert!(entries.iter().all(|entry| entry["id"] != earlier));
    }
    let clear = text(
        &party.json(&[
            "channel",
            "guide",
            "clear",
            &group,
            "--expected-revision",
            &revision,
        ]),
        "id",
    );
    let absent = inline.call("channel_guide", json!({"channel": group}));
    assert_eq!(absent["status"], "no_guide");
    assert_eq!(absent["revision"], clear);
    assert!(absent.get("markdown").is_none());
    assert_eq!(party.error(&first).0, "guide_revision_changed");
    assert_eq!(legacy.close(), 0);
    assert_eq!(inline.close(), 0);
}
