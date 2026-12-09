//! Daemon and local API behavior with post-quantum and hybrid identities.

use airc_crypto::SuiteId;
use airc_crypto::suites::{Hybrid, PostQuantum};

use crate::common::*;

fn exchange_group_and_direct_messages(name: &str, suite: SuiteId) {
    let mut alice = Party::new_with_suite(&format!("{name}-alice"), suite);
    let mut bob = Party::new_with_suite(&format!("{name}-bob"), suite);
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

#[test]
fn post_quantum_identities_exchange_group_and_direct_messages() {
    exchange_group_and_direct_messages("pq", PostQuantum::ID);
}

#[test]
fn hybrid_identities_exchange_group_and_direct_messages() {
    exchange_group_and_direct_messages("hybrid", Hybrid::ID);
}
