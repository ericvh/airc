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

#[tokio::test]
async fn a_configured_private_route_can_carry_a_compact_exchange() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let mut hint = address.clone();
    hint.direct = vec!["192.0.2.1:443".parse().unwrap()];
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;

    let refused = holder.compact_exchange(&hint, fingerprint, expires_ms, lookup());
    assert!(matches!(refused.await, Err(Error::CompactRoute)));
    assert!(!holder.has_address(&address.peer));

    holder.add_private_peer(&address).unwrap();
    let exchange = holder.compact_exchange(&hint, fingerprint, expires_ms, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
    assert_eq!(
        holder.configured_address(&address.peer),
        Some(address.clone())
    );
    assert!(!holder.has_public_address(&address.peer));
}

#[tokio::test]
async fn a_peer_with_only_the_ordinary_protocol_cannot_receive_a_compact_request() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    issuer
        .shared
        .endpoint
        .set_alpns(vec![super::super::ALPN.to_vec()]);
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let exchange = holder.compact_exchange(&address, fingerprint, now_ms() + 30_000, lookup());

    tokio::select! {
        result = exchange => assert!(matches!(result, Err(Error::CompactExchange))),
        _ = incoming.recv() => panic!("the compact request reached the issuer"),
    }
}

#[tokio::test]
async fn cancellation_closes_only_the_selected_exchange() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;
    let (cancellation, cancelled) =
        holder.prepare_compact_exchange(&address, fingerprint, expires_ms, lookup());
    let cancellation = cancellation.unwrap();
    let respond = async {
        let request = incoming.recv().await.unwrap();
        assert!(request.is_open());
        cancellation.cancel();
        request.reply(ExchangeReply::Refused);

        let request = incoming.recv().await.unwrap();
        assert!(request.is_open());
        request.reply(ExchangeReply::Refused);
    };
    let client = async {
        assert!(matches!(cancelled.await, Err(Error::PeerAuthUnpinned)));
        let fresh = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
        cancellation.cancel();
        assert!(matches!(fresh.await, Ok(ExchangeReply::Refused)));
    };
    tokio::time::timeout(TIMEOUT, async { tokio::join!(client, respond) })
        .await
        .unwrap();
}
