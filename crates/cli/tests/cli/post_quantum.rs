//! Daemon and local API behavior with post-quantum identities.

use airc_crypto::suites::PostQuantum;

use crate::common::*;

#[test]
fn post_quantum_identities_exchange_group_and_direct_messages() {
    let mut alice = Party::new_with_suite("pq-alice", PostQuantum::ID);
    let mut bob = Party::new_with_suite("pq-bob", PostQuantum::ID);
    alice.start();
    bob.start();
    let a = alice.json(&["daemon", "status"]);
    let b = bob.json(&["daemon", "status"]);
    bob.json(&["peer", "add", &text(&a, "addr")]);
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    alice.json(&[
        "channel",
        "grant",
        &channel,
        &text(&b, "contact"),
        "--role",
        "writer",
    ]);
    bob.json(&["channel", "join", &channel]);
    alice.json(&["message", "send", &channel, "group message"]);
    bob.sees(&channel, &["group message"]);
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "direct message"]);
    alice.sees(&text(&dm, "channel"), &["direct message"]);
}
