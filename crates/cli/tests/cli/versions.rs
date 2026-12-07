//! A current daemon exchanging version observations with a loopback wire fixture.

use std::num::NonZeroU8;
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
