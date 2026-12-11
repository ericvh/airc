use serde_json::json;

use crate::common::{Party, text};

#[test]
fn notification_mute_commands_converge_and_preserve_their_output_contract() {
    let mut party = Party::new("notification-mutes");
    assert_eq!(
        party.error(&["mute", "list"]),
        ("daemon_not_running".to_owned(), 3)
    );
    party.start();
    party
        .assert(&["mute", "list"], None)
        .success()
        .stdout("No active mutes\n")
        .stderr("");
    party
        .assert(&["mute", "add"], None)
        .code(2)
        .stdout("")
        .stderr(predicates::str::contains("Usage:"));
    assert_eq!(
        party.error(&["mute", "add", "unknown"]),
        ("unknown_channel".to_owned(), 1)
    );
    let channel = text(&party.json(&["channel", "create", "team"]), "channel");
    let junk = text(&party.json(&["message", "send", &channel, "chat"]), "id");
    assert_eq!(
        party.error(&["mute", "add", &channel, "--sub", &junk]),
        ("not_found".to_owned(), 1)
    );
    assert_eq!(
        party.error(&["mute", "add", &channel, "--sub", "bad"]),
        ("invalid_argument".to_owned(), 1)
    );
    party
        .assert(&["mute", "add", "team"], None)
        .success()
        .stdout(format!("Mute saved\n{channel}\n"))
        .stderr("");
    party
        .assert(&["--quiet", "mute", "add", &channel], None)
        .success()
        .stdout("")
        .stderr("");
    let expected = json!({"items":[{"channel": channel}]});
    assert_eq!(party.json(&["mute", "add", &channel]), expected);
    let identity = text(&party.json(&["identity", "show"]), "identity");
    assert_eq!(
        party.json(&["activity", "--include-mutes"])["notification_mutes"],
        json!({"identity":identity,"mutes":expected}),
    );
    assert!(
        party
            .json(&["activity"])
            .get("notification_mutes")
            .is_none()
    );
    assert_eq!(
        party.plain(&["--plain", "mute", "list"], None),
        (format!("{channel}\t-\n"), String::new(), 0),
    );
    party.stop();
    party.start();
    assert_eq!(party.json(&["mute", "list"]), expected);
    let mut restored = Party::uninitialized("restored-mutes");
    party.json(&["daemon", "backup", "--to", restored.dir.to_str().unwrap()]);
    restored.start();
    assert_eq!(restored.json(&["mute", "list"]), expected);
    restored.stop();
    for _ in 0..2 {
        assert_eq!(
            party.json(&["mute", "remove", &channel]),
            json!({"items":[]})
        );
    }
    party.stop();
}

#[test]
fn startup_removes_the_mutes_of_a_helper_that_expired_while_stopped() {
    let mut party = Party::new("expired-helper-mutes");
    party.start();
    let channel = text(&party.json(&["channel", "create", "team"]), "channel");
    let grant = party.json(&["sub", "create", &channel, "--ttl", "5"]);
    let helper = text(&grant, "identity");
    let expiry = grant["expires_ms"].as_u64().unwrap();
    let rule = json!({"items":[{"channel":channel}]});
    assert_eq!(party.json(&["mute", "add", &channel]), rule);
    assert_eq!(
        party.json(&["--as", &helper, "mute", "add", &channel]),
        rule
    );
    party.stop();

    let saved = |party: &Party| {
        let file = std::fs::read(party.dir.join("state.json")).unwrap();
        serde_json::from_slice::<serde_json::Value>(&file).unwrap()
    };
    assert_eq!(saved(&party)["mutes"][&helper], rule["items"]);
    std::thread::sleep(std::time::Duration::from_millis(
        expiry.saturating_sub(airc_api::text::now_ms()) + 15,
    ));
    party.start();
    assert_eq!(party.json(&["mute", "list"]), rule);
    assert_eq!(
        party.error(&["--as", &helper, "mute", "list"]),
        ("unknown_identity".to_owned(), 1),
    );
    assert!(saved(&party)["mutes"].get(&helper).is_none());
    party.stop();
}
