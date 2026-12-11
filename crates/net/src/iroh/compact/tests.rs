use airc_crypto::CompactSecret;

use super::super::{Config, Relays, now_ms};
use super::*;

async fn endpoint() -> Transport {
    Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        ..Config::default()
    })
    .await
    .unwrap()
}

fn lookup() -> ExchangeRequest {
    ExchangeRequest::Contact(CompactSecret::generate().unwrap())
}

#[tokio::test]
async fn removing_a_pin_invalidates_an_exchange_queued_before_connecting() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;
    holder.set_compact_pins([], [], [(issuer.peer_id(), fingerprint)]);
    let queued = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    holder.set_compact_pins([], [], []);

    tokio::select! {
        result = queued => assert!(matches!(result, Err(Error::PeerAuthUnpinned))),
        _ = incoming.recv() => panic!("an invalidated request reached the issuer"),
    }

    // A fresh lookup survives a change to a different endpoint's policy.
    let fresh = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    holder.set_compact_pins([], [], [(holder.peer_id(), fingerprint)]);
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(fresh, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn a_reply_received_after_expiry_is_refused() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 2_000;
    let reply = async {
        let exchange = incoming.recv().await.unwrap();
        while !expired(expires_ms) {
            tokio::time::sleep(Duration::from_millis(expires_ms.saturating_sub(now_ms()))).await;
        }
        assert!(exchange.is_open());
        exchange.reply(ExchangeReply::Refused);
    };
    let exchange = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Err(Error::CompactExchange)));
}
