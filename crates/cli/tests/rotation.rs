//! Identity rotation through the daemon and command line.

mod common;
use common::*;

#[test]
fn an_observer_can_roll_over_its_keys_and_keep_its_history() {
    let mut admin = Party::new("rotation-admin");
    let mut old = Party::new("rotation-old");
    let mut new = Party::new("rotation-new");
    admin.start();
    old.start();
    new.start();
    let address = text(&admin.json(&["daemon", "status"]), "addr");
    let observer = old.json(&["identity", "show"]);
    let former = text(&observer, "identity");
    let channel = text(
        &admin.json(&[
            "channel",
            "create",
            "private",
            "--observer",
            &text(&observer, "contact"),
        ]),
        "channel",
    );
    old.json(&["peer", "add", &address]);
    old.json(&["channel", "join", &channel]);
    admin.json(&["message", "send", &channel, "before"]);
    old.sees(&channel, &["before"]);

    let proof = text(
        &new.json(&["identity", "rotation-proof", &channel, &former]),
        "rotation",
    );
    let replacement = text(&new.json(&["identity", "show"]), "identity");
    new.json(&["peer", "add", &address]);
    new.json(&["channel", "join", &channel]);
    let rotate = [
        "channel",
        "rotate",
        &channel,
        &proof,
        "--idem",
        "00000000000000000000000000000063",
    ];
    let written = old.json(&rotate);
    assert_eq!(old.json(&rotate), written);
    let members = admin.until(&["channel", "members", &channel], |result| {
        result["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["identity"] == replacement)
    });
    let members = items(&members, "members");
    assert!(members.iter().all(|member| member["identity"] != former));
    let successor = members
        .iter()
        .find(|member| member["identity"] == replacement)
        .unwrap();
    assert_eq!(successor["role"], "reader");
    assert_eq!(successor["permanent"], true);
    new.sees(&channel, &["before"]);
    admin.json(&["message", "send", &channel, "after"]);
    new.sees(&channel, &["before", "after"]);
    assert_eq!(old.chats(&channel), ["before"]);
}
