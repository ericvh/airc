//! Peer discovery between three daemons, with relay paths disabled.

use serde_json::json;

mod common;
use common::*;

#[test]
fn one_bootstrap_address_leads_to_a_direct_connection() {
    let mut first = Party::new("first");
    let mut bootstrap = Party::new("bootstrap");
    let mut third = Party::new("third");
    first.start();
    bootstrap.start_with(&["--share-known-peers"]);
    third.start();

    let bootstrap_addr = text(&bootstrap.json(&["daemon", "status"]), "addr");
    let third_status = third.json(&["daemon", "status"]);
    let third_addr = text(&third_status, "addr");
    let discover = ["peer", "discover", &bootstrap_addr];
    let plain_discover = ["--plain", "peer", "discover", &bootstrap_addr];
    assert_eq!(first.json(&discover), json!({ "peers": [] }));
    first
        .assert(&discover, None)
        .success()
        .stdout("No direct peer addresses shared.\n")
        .stderr("");
    assert_eq!(
        first.plain(&plain_discover, None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        first.error(&["peer", "discover", "invalid"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        first.error(&["peer", "discover", &third_addr]),
        ("peer_sharing_disabled".into(), 1)
    );

    let third_peer = bootstrap.json(&["peer", "add", &third_addr]);
    let id = text(&third_peer, "peer");
    let expected = json!({ "peers": [{ "peer": id, "addr": third_addr }] });
    assert_eq!(first.json(&discover), expected);
    assert_eq!(first.json(&discover), expected);
    first
        .assert(&discover, None)
        .success()
        .stdout(format!("{id}  {third_addr}\n"))
        .stderr("");
    assert_eq!(
        first.plain(&plain_discover, None),
        (format!("{id}\t{third_addr}\n"), String::new(), 0)
    );
    let hint = text(&first.json(&discover)["peers"][0], "addr");
    assert!(
        first.json(&["peer", "list"])["peers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|peer| peer["addr"] != hint)
    );

    bootstrap.stop();
    first.json(&["peer", "add", &hint]);
    let contact = text(&third_status, "contact");
    let message = first.json(&["message", "dm", &contact, "reached directly"]);
    third.sees(&text(&message, "channel"), &["reached directly"]);
}

#[test]
#[ignore = "requires local multicast support"]
fn lan_lookup_by_endpoint_key_finds_a_direct_address() {
    let mut reader = Party::new("lan-reader");
    let mut target = Party::new("lan-target");
    reader.start_with(&["--discover-lan"]);
    target.start_with(&["--discover-lan"]);
    let status = target.json(&["daemon", "status"]);
    let endpoint = text(&status, "endpoint");

    let hint = reader.json(&["peer", "lookup", &endpoint]);
    assert_eq!(hint["peer"], endpoint);
    reader.json(&["peer", "add", &text(&hint, "addr")]);
    let message = reader.json(&[
        "message",
        "dm",
        &text(&status, "contact"),
        "found on the local network",
    ]);
    target.sees(&text(&message, "channel"), &["found on the local network"]);
}
