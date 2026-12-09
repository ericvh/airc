//! Peer authentication keys: showing, pinning, rotating, and requiring them.

use airc_daemon::state::Keys;
use airc_state::Paths;
use serde_json::{Value, json};

use crate::common::*;

/// The peer list entry of `endpoint` once it reports a peer authentication
/// result.
fn authenticated_as(party: &Party, endpoint: &str, result: &str) -> Value {
    peer_entry(party, endpoint, |peer| peer["peer_auth"] == result)
}

#[test]
fn keys_are_shown_pinned_unpinned_and_rotated() {
    let mut alice = Party::new("auth-alice");
    let mut bob = Party::new("auth-bob");
    alice.start();
    bob.start();
    let a = alice.json(&["daemon", "status"]);
    let endpoint = text(&a, "endpoint");

    // Show: JSON, text, and plain name the same key, which keys.json holds.
    let shown = alice.json(&["peer", "auth", "show"]);
    let key = text(&shown, "key");
    assert_eq!(shown, json!({ "endpoint": endpoint, "key": key }));
    assert!(key.starts_with("0003:"), "{key}");
    let public = Keys::public(&Paths::at(&alice.dir)).unwrap();
    assert_eq!(
        public.peer_auth.map(|key| key.to_string()),
        Some(key.clone())
    );
    alice
        .assert(&["peer", "auth", "show"], None)
        .success()
        .stdout(format!("{key}\n"))
        .stderr("");
    assert_eq!(
        alice.plain(&["--plain", "peer", "auth", "show"], None),
        (format!("{key}\n"), String::new(), 0)
    );

    // An unpinned peer is reported with the key it proved.
    bob.json(&["peer", "add", &text(&a, "addr")]);
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "hello"]);
    alice.sees(&text(&dm, "channel"), &["hello"]);
    let peer = authenticated_as(&bob, &endpoint, "unpinned");
    assert_eq!(peer["peer_auth_key"], key.as_str());
    assert_eq!(peer["key_exchange"], "X25519MLKEM768");
    bob.assert(&["peer", "list"], None)
        .success()
        .stdout(predicates::str::contains(format!(
            "{endpoint}  connected (X25519MLKEM768)  peer authentication unpinned"
        )))
        .stderr("");

    // Pin, with a retry that changes nothing, then the result is
    // authenticated.
    let pin = ["peer", "pin", endpoint.as_str(), key.as_str()];
    let pinned = json!({ "peer": endpoint, "key": key });
    assert_eq!(bob.json(&pin), pinned);
    assert_eq!(bob.json(&pin), pinned);
    bob.assert(&pin, None)
        .success()
        .stdout(format!("Pinned a peer authentication key for {endpoint}\n"))
        .stderr("");
    authenticated_as(&bob, &endpoint, "authenticated");
    for wrong in [
        ["peer", "pin", "00", key.as_str()],
        ["peer", "pin", endpoint.as_str(), "0003:00"],
        [
            "peer",
            "pin",
            endpoint.as_str(),
            text(&a, "identity").as_str(),
        ],
    ] {
        assert_eq!(bob.error(&wrong), ("invalid_argument".to_owned(), 1));
    }

    // Unpin, and unpin again.
    let unpin = ["peer", "unpin", endpoint.as_str()];
    assert_eq!(
        bob.json(&unpin),
        json!({ "peer": endpoint, "removed": true })
    );
    authenticated_as(&bob, &endpoint, "unpinned");
    assert_eq!(
        bob.json(&unpin),
        json!({ "peer": endpoint, "removed": false })
    );
    bob.assert(&unpin, None)
        .success()
        .stdout(format!("No pin of {endpoint} to remove\n"))
        .stderr("");
    assert_eq!(
        bob.error(&["peer", "unpin", "xyz"]),
        ("invalid_argument".to_owned(), 1)
    );

    // Rotation replaces the key, in the daemon and in keys.json, and
    // keeps it across a restart.
    let rotated = alice.json(&["peer", "auth", "rotate"]);
    let new_key = text(&rotated, "key");
    assert_ne!(new_key, key);
    assert_eq!(rotated, json!({ "endpoint": endpoint, "key": new_key }));
    assert_eq!(text(&alice.json(&["peer", "auth", "show"]), "key"), new_key);
    let (stdout, _, code) = alice.plain(&["--plain", "peer", "auth", "rotate"], None);
    assert_eq!(code, 0);
    let newest = stdout.trim().to_owned();
    assert!(newest.starts_with("0003:") && newest != new_key);
    alice.stop();
    alice.start();
    assert_eq!(text(&alice.json(&["peer", "auth", "show"]), "key"), newest);
}

#[test]
fn an_invitation_pins_the_inviters_key_at_the_invitee() {
    let (alice, bob, channel) = pair(("invite-alice", "invite-bob"));
    let a = alice.json(&["daemon", "status"]);
    let endpoint = text(&a, "endpoint");
    let key = text(&alice.json(&["peer", "auth", "show"]), "key");
    let peer = authenticated_as(&bob, &endpoint, "authenticated");
    assert_eq!(peer["peer_auth_key"], key.as_str());
    alice.json(&["message", "send", &channel, "after the join"]);
    bob.sees(&channel, &["after the join"]);
}

#[test]
fn an_invitation_naming_another_key_for_a_pinned_endpoint_is_refused() {
    let mut alice = Party::new("pinned-inviter");
    let mut bob = Party::new("pinned-invitee");
    let mut mallory = Party::new("pin-forger");
    alice.start();
    bob.start();
    mallory.start();
    let a = alice.json(&["daemon", "status"]);
    let endpoint = text(&a, "endpoint");
    let key = text(&alice.json(&["peer", "auth", "show"]), "key");
    let forged_key = text(&mallory.json(&["peer", "auth", "show"]), "key");
    bob.json(&["peer", "pin", &endpoint, &key]);

    // An invitation of alice's channel with its key replaced.
    let created = alice.json(&["channel", "create", "work"]);
    let invite = alice.json(&["channel", "invite", &text(&created, "channel")]);
    let mut token = airc_api::text::parse_invite(&text(&invite, "invite")).unwrap();
    token.peer_auth = airc_api::text::parse_peer_auth_key(&forged_key);
    assert!(token.peer_auth.is_some());
    let forged = airc_api::text::invite(&token);
    assert_eq!(
        bob.error(&["channel", "join", &forged]),
        ("peer_pin_conflict".to_owned(), 1)
    );

    // The pin still names alice's key.
    bob.json(&["peer", "add", &text(&a, "addr")]);
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "still pinned"]);
    alice.sees(&text(&dm, "channel"), &["still pinned"]);
    let peer = authenticated_as(&bob, &endpoint, "authenticated");
    assert_eq!(peer["peer_auth_key"], key.as_str());
}

#[test]
fn required_peer_authentication_admits_only_pinned_peers() {
    let mut strict = Party::new("strict");
    let mut pinned = Party::new("pinned");
    let mut stranger = Party::new("stranger");
    strict.start_with(&["--require-peer-auth"]);
    pinned.start();
    stranger.start();
    let s = strict.json(&["daemon", "status"]);
    let strict_key = text(&strict.json(&["peer", "auth", "show"]), "key");
    let p = pinned.json(&["daemon", "status"]);
    let pinned_key = text(&pinned.json(&["peer", "auth", "show"]), "key");
    strict.json(&["peer", "pin", &text(&p, "endpoint"), &pinned_key]);
    pinned.json(&["peer", "pin", &text(&s, "endpoint"), &strict_key]);

    pinned.json(&["peer", "add", &text(&s, "addr")]);
    let dm = pinned.json(&["message", "dm", &text(&s, "contact"), "admitted"]);
    strict.sees(&text(&dm, "channel"), &["admitted"]);
    authenticated_as(&strict, &text(&p, "endpoint"), "authenticated");
    authenticated_as(&pinned, &text(&s, "endpoint"), "authenticated");

    // A stranger's connection is closed before its entries reach the node.
    stranger.json(&["peer", "add", &text(&s, "addr")]);
    stranger.json(&["message", "dm", &text(&s, "contact"), "refused"]);
    std::thread::sleep(std::time::Duration::from_secs(2));
    let channels = strict.json(&["channel", "list"]);
    assert_eq!(channels["channels"].as_array().unwrap().len(), 1);
    let peers = strict.json(&["peer", "list"]);
    assert!(
        peers["peers"]
            .as_array()
            .unwrap()
            .iter()
            .all(
                |peer| peer["peer"] != text(&stranger.json(&["daemon", "status"]), "endpoint")
                    || peer["connected"] == false
            )
    );
}
