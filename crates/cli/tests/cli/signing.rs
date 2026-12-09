//! The signing hold after a restore and `daemon release-signing` (ADR 0037).

use serde_json::{Value, json};

use crate::common::{Party, text};

/// Rewrites `signing.json` as if the journal had been another file, as a
/// restored or moved state directory has.
fn mark_moved(party: &Party) {
    let path = party.dir.join("signing.json");
    let mut marker: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(marker["version"], 1);
    marker["journal"] = json!({"device": 0, "inode": 0});
    std::fs::write(&path, serde_json::to_vec(&marker).unwrap()).unwrap();
}

#[test]
fn a_restored_state_directory_holds_signing_until_the_owner_releases_it() {
    let mut party = Party::new("signing-hold");
    party.start();
    // Without a hold, a release changes nothing and reports the end.
    let release = ["daemon", "release-signing"];
    assert_eq!(party.json(&release), json!({"released": [], "ended": true}));
    assert_eq!(
        party.plain(&release, None),
        ("Signing hold ended\n".to_owned(), String::new(), 0)
    );
    assert_eq!(
        party.plain(&["--plain", "daemon", "release-signing"], None),
        ("ended\n".to_owned(), String::new(), 0)
    );
    let channel = text(&party.json(&["channel", "create", "work"]), "channel");
    party.json(&["message", "send", &channel, "one"]);
    let status = party.json(&["daemon", "status"]);
    assert!(status.get("signing_hold").is_none());
    let identity = text(&status, "identity");
    party.stop();

    // The next start finds another journal file than the marker names.
    mark_moved(&party);
    party.start();
    let hold = party.json(&["daemon", "status"])["signing_hold"].clone();
    assert_eq!(hold["reason"], "moved");
    assert_eq!(
        hold["held"],
        json!([{"identity": identity, "channel": channel}])
    );
    assert!(
        party
            .plain(&["daemon", "status"], None)
            .0
            .contains("\nSigning:   held (moved) in 1 channels until peers show the latest entries; see `airc daemon release-signing`\n")
    );
    assert_eq!(
        party.error(&["message", "send", &channel, "two"]),
        ("signing_held".to_owned(), 1)
    );
    let (value, _) = party.raw(&["message", "send", &channel, "two"]);
    assert_eq!(value["error"]["retryable"], true);
    assert_eq!(
        party.error(&["daemon", "release-signing", "--channel", "elsewhere"]),
        ("unknown_channel".to_owned(), 1)
    );

    // Releasing the channel lets it write; the hold stays for votes.
    let by_channel = ["daemon", "release-signing", "--channel", "work"];
    assert_eq!(
        party.plain(&by_channel, None),
        (
            format!(
                "Signing hold continues for other channels and migration votes\nReleased:  {identity} in {channel}\n"
            ),
            String::new(),
            0
        )
    );
    assert_eq!(
        party.json(&by_channel),
        json!({"released": [], "ended": false})
    );
    party.json(&["message", "send", &channel, "two"]);
    assert_eq!(
        party.json(&["daemon", "status"])["signing_hold"]["held"],
        json!([])
    );
    assert_eq!(party.json(&release), json!({"released": [], "ended": true}));
    assert!(
        party
            .json(&["daemon", "status"])
            .get("signing_hold")
            .is_none()
    );

    // The release is journaled: a restart places no new hold.
    party.stop();
    party.start();
    assert!(
        party
            .json(&["daemon", "status"])
            .get("signing_hold")
            .is_none()
    );
    party.json(&["message", "send", &channel, "three"]);
}
