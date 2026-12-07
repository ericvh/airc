//! A current daemon exchanging version observations with a loopback wire fixture.

use std::num::NonZeroU8;
use std::path::PathBuf;
use std::time::Duration;

use airc_daemon::text::{parse_peer_addr, peer_addr};
use airc_net::iroh::{Config, Relays, Transport};
use airc_proto::{VersionNotice, WIRE_VERSION};
use predicates::prelude::PredicateBooleanExt;

use crate::common::{Party, text};

#[test]
fn known_loopback_peer_can_exchange_version_notices() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut party = Party::new("version-notices");
    party.start();
    let status = party.json(&["daemon", "status"]);
    assert!(status.get("version_notices").is_none());
    let daemon_addr = parse_peer_addr(&text(&status, "addr")).unwrap();
    let peer = runtime
        .block_on(Transport::bind(Config {
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        }))
        .unwrap();
    peer.add_peer(&daemon_addr).unwrap();
    let added = party.json(&["peer", "add", &peer_addr(&peer.addr())]);
    let peer_id = text(&added, "peer");
    let generation = party.json(&["daemon", "changes"])["generation"]
        .as_u64()
        .unwrap();

    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), async {
            // The older empty Sync contains its enum tag, two empty lists,
            // and the reply flag.
            peer.send(&daemon_addr.peer, &[WIRE_VERSION - 1, 0, 0, 0, 1])
                .await
                .unwrap();
            loop {
                let received = peer.recv().await.unwrap();
                if VersionNotice::from_bytes(&received.bytes) == Some(VersionNotice::CURRENT) {
                    assert_eq!(received.from, daemon_addr.peer);
                    break;
                }
            }
        })
        .await
        .expect("the older datagram must receive the fixed version notice");
    });
    assert_eq!(
        party.json(&["daemon", "status"])["version_notices"][0],
        serde_json::json!({
            "count": 1,
            "layer": "sync",
            "peer": peer_id,
            "supported": WIRE_VERSION,
            "version": WIRE_VERSION - 1,
        })
    );
    let changed = party.json(&["daemon", "changes"])["generation"]
        .as_u64()
        .unwrap();
    assert!(changed > generation);

    runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            peer.send(
                &daemon_addr.peer,
                &VersionNotice(NonZeroU8::new(WIRE_VERSION + 1).unwrap()).to_bytes(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
    });
    party.json(&[
        "daemon",
        "changes",
        "--after",
        &changed.to_string(),
        "--wait",
        "5",
    ]);
    assert_eq!(
        party.json(&["daemon", "status"])["version_notices"][0]["version"],
        WIRE_VERSION + 1
    );
    party.assert(&["daemon", "status"], None).success().stdout(
        predicates::str::contains("Update AiRC: a peer uses a newer version")
            .and(predicates::str::contains(peer_id)),
    );
    runtime.block_on(peer.close());
}

#[test]
#[ignore = "requires AIRC_TEST_NEXT_WIRE pointing at a daemon with the next sync version"]
fn two_daemon_builds_warn_and_keep_channels_across_restart() {
    let next =
        PathBuf::from(std::env::var_os("AIRC_TEST_NEXT_WIRE").expect("supply the next-wire build"));
    let mut alice = Party::new("version-alice");
    let mut bob = Party::new("version-bob");
    alice.start();
    bob.start();

    let initial_alice = alice.json(&["daemon", "status"]);
    let initial_bob = bob.json(&["daemon", "status"]);
    alice.json(&["peer", "add", &text(&initial_bob, "addr")]);
    let channel = text(&alice.json(&["channel", "create", "versioned"]), "channel");
    let invite = text(
        &alice.json(&["channel", "invite", &channel, "--history", "full"]),
        "invite",
    );
    alice.json(&["message", "send", &channel, "before upgrade"]);
    bob.json(&["channel", "join", &invite]);
    bob.sees(&channel, &["before upgrade"]);
    bob.json(&["message", "send", &channel, "received before upgrade"]);
    let previous = ["before upgrade", "received before upgrade"];
    alice.sees(&channel, &previous);

    bob.stop();
    bob.start_daemon_using(&next, &["--no-relay", "--loopback"]);
    let upgraded_bob = bob.json(&["daemon", "status"]);
    assert_eq!(upgraded_bob["identity"], initial_bob["identity"]);
    assert_eq!(upgraded_bob["endpoint"], initial_bob["endpoint"]);
    for (party, peer, supported, version) in [
        (
            &alice,
            &upgraded_bob["endpoint"],
            WIRE_VERSION,
            WIRE_VERSION + 1,
        ),
        (
            &bob,
            &initial_alice["endpoint"],
            WIRE_VERSION + 1,
            WIRE_VERSION,
        ),
    ] {
        party.until(&["daemon", "status"], |status| {
            status["version_notices"].as_array().is_some_and(|notices| {
                notices.iter().any(|notice| {
                    &notice["peer"] == peer
                        && notice["layer"] == "sync"
                        && notice["supported"] == supported
                        && notice["version"] == version
                })
            })
        });
    }
    assert_eq!(alice.chats(&channel), previous);
    assert_eq!(bob.chats(&channel), previous);
    alice.json(&["message", "send", &channel, "written during version split"]);
    assert_eq!(bob.chats(&channel), previous);

    alice.stop();
    alice.start_daemon_using(&next, &["--no-relay", "--loopback"]);
    alice.json(&[
        "peer",
        "add",
        &text(&bob.json(&["daemon", "status"]), "addr"),
    ]);
    bob.sees(
        &channel,
        &[
            "before upgrade",
            "received before upgrade",
            "written during version split",
        ],
    );
    alice.json(&["message", "send", &channel, "after both upgrades"]);
    bob.sees(
        &channel,
        &[
            "before upgrade",
            "received before upgrade",
            "written during version split",
            "after both upgrades",
        ],
    );
    bob.until(&["daemon", "status"], |status| {
        status.get("version_notices").is_none()
    });
}
