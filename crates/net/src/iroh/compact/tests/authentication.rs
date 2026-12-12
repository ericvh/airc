use ::iroh::{Endpoint, RelayMode, endpoint::presets};
use noq::rustls::NamedGroup;

use super::*;
use crate::iroh::ALPN_V1;

async fn bare_endpoint(alpn: &[u8], classical: bool) -> Endpoint {
    let mut provider = tls::provider();
    if classical {
        Arc::make_mut(&mut provider)
            .kx_groups
            .retain(|group| group.name() == NamedGroup::X25519);
    }
    Endpoint::builder(presets::Empty)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .relay_mode(RelayMode::Disabled)
        .crypto_provider(provider)
        .alpns(vec![alpn.to_vec()])
        .bind()
        .await
        .unwrap()
}

#[tokio::test]
async fn a_proof_on_an_ordinary_connection_does_not_authorize_another_connection() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    holder.add_peer(&address).unwrap();
    holder.send(&issuer.peer_id(), b"ordinary").await.unwrap();
    assert_eq!(issuer.recv().await.unwrap().bytes.as_ref(), b"ordinary");
    let holder_id = holder.peer_id();
    let holder_key = holder.peer_auth_key();
    tokio::time::timeout(crate::iroh::PEER_AUTH_TIMEOUT, async {
        while issuer.proven_peer_key(&holder_id).as_ref() != Some(&holder_key) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the ordinary connection proved the holder's key");

    // This compact connection finishes TLS, then ends the proof stream without a proof.
    let unverified = holder
        .shared
        .endpoint
        .connect(address.to_iroh().unwrap(), ALPN)
        .await
        .unwrap();
    let (mut empty, _) = unverified.open_bi().await.unwrap();
    empty.finish().unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::select! {
            _ = unverified.closed() => {},
            _ = incoming.recv() => panic!("the unverified connection dispatched a request"),
        }
    })
    .await
    .unwrap();
    assert!(incoming.try_recv().is_err());

    holder
        .send(&issuer.peer_id(), b"ordinary still open")
        .await
        .unwrap();
    assert_eq!(
        issuer.recv().await.unwrap().bytes.as_ref(),
        b"ordinary still open"
    );
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let fresh = holder.compact_exchange(&address, fingerprint, now_ms() + 30_000, lookup());
    let reply = async {
        let request = incoming.recv().await.unwrap();
        request.reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(fresh, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn a_holder_waits_for_issuer_proof_before_opening_the_request_stream() {
    let (holder, issuer) = tokio::join!(endpoint(), bare_endpoint(ALPN, false));
    let address = PeerAddr::from_iroh(&issuer.addr());
    let expected = KeyFingerprint::peer_auth(&holder.peer_auth_key());
    let exchange = holder.compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    let stop_at_the_proof = async {
        let offered = issuer.accept().await.unwrap().await.unwrap();
        let (mut send, mut recv) = offered.accept_bi().await.unwrap();
        let _ = recv
            .read_to_end(1 + airc_proto::MAX_PEER_AUTH_PROOF_BYTES)
            .await
            .unwrap();
        send.finish().unwrap();
        assert!(
            offered.accept_bi().await.is_err(),
            "a compact request stream reached an unverified issuer"
        );
    };
    let (result, ()) =
        tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, stop_at_the_proof) })
            .await
            .unwrap();
    assert!(matches!(result, Err(Error::PeerAuthFailed(_))));
}

#[tokio::test]
async fn both_sides_refuse_a_classical_handshake_on_the_compact_protocol() {
    let (hybrid, classical) = tokio::join!(endpoint(), bare_endpoint(ALPN, true));
    let classical_addr = PeerAddr::from_iroh(&classical.addr());
    let issuer_fingerprint = KeyFingerprint::peer_auth(&hybrid.peer_auth_key());
    let outgoing = hybrid.compact_exchange(
        &classical_addr,
        issuer_fingerprint,
        now_ms() + 30_000,
        lookup(),
    );
    let observe = async {
        let connection = classical.accept().await.unwrap().await.unwrap();
        assert_eq!(tls::group(&connection), Some(NamedGroup::X25519));
        assert!(
            connection.accept_bi().await.is_err(),
            "the holder attempted peer proof on classical TLS"
        );
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(outgoing, observe) })
        .await
        .unwrap();
    assert!(matches!(result, Err(Error::HybridRequired)));

    let mut incoming = hybrid.compact_requests();
    let closed_by_issuer = async {
        let conn = classical
            .connect(hybrid.addr().to_iroh().unwrap(), ALPN)
            .await
            .unwrap();
        assert_eq!(tls::group(&conn), Some(NamedGroup::X25519));
        conn.closed().await
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::select! {
            _ = closed_by_issuer => {},
            _ = incoming.recv() => panic!("the classical connection dispatched a request"),
        }
    })
    .await
    .unwrap();
    assert!(incoming.try_recv().is_err());
}

#[tokio::test]
async fn an_issuer_that_unpins_a_holder_closes_its_queued_request() {
    let strict = Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        require_peer_auth: true,
        ..Config::default()
    });
    let (holder, issuer) = tokio::join!(endpoint(), strict);
    let issuer = issuer.unwrap();
    let holder_pin = (
        holder.peer_id(),
        KeyFingerprint::peer_auth(&holder.peer_auth_key()),
    );
    issuer.set_compact_pins([], [], [holder_pin.clone()]);
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;
    let exchange = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    let while_queued = async {
        let queued = incoming.recv().await.unwrap();
        assert!(queued.is_open());
        issuer.set_compact_pins([], [], []);
        assert!(!queued.is_open());
        queued.reply(ExchangeReply::Refused);
    };
    let (result, ()) =
        tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, while_queued) })
            .await
            .unwrap();
    assert!(matches!(result, Err(Error::CompactExchange)));

    issuer.set_compact_pins([], [], [holder_pin]);
    let fresh = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(fresh, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn airc_tls_declines_early_data_after_a_completed_connection() {
    // A classical peer gives a resumption control independent of its support for hybrid QUIC.
    // The test inspects the negotiated mode without sending early data on either connection.
    let (client, issuer, control) = tokio::join!(
        bare_endpoint(ALPN_V1, true),
        endpoint(),
        bare_endpoint(ALPN_V1, true)
    );
    let receive_control = async {
        for _ in 0..2 {
            let connection = control.accept().await.unwrap().await.unwrap();
            let mut message = connection.accept_uni().await.unwrap();
            assert_eq!(message.read_to_end(16).await.unwrap(), b"hello");
            connection.closed().await;
        }
    };
    let check = async {
        assert!(second_connection_accepts_early_data(&client, control.addr()).await);
        assert!(
            !second_connection_accepts_early_data(&client, issuer.shared.endpoint.addr()).await
        );
    };
    tokio::time::timeout(TIMEOUT, async { tokio::join!(receive_control, check) })
        .await
        .unwrap();
}

async fn second_connection_accepts_early_data(client: &Endpoint, address: EndpointAddr) -> bool {
    use ::iroh::endpoint::{ConnectOptions, ZeroRttStatus};

    let first = client.connect(address.clone(), ALPN_V1).await.unwrap();
    announce(&first).await;
    let next = client
        .connect_with_opts(address, ALPN_V1, ConnectOptions::new())
        .await
        .unwrap();
    let (connection, available) = match next.into_0rtt() {
        Ok(next) => match next.handshake_completed().await.unwrap() {
            ZeroRttStatus::Accepted(connection) => (connection, true),
            ZeroRttStatus::Rejected(connection) => (connection, false),
        },
        Err(next) => (next.await.unwrap(), false),
    };
    announce(&connection).await;
    available
}

async fn announce(connection: &Connection) {
    let mut message = connection.open_uni().await.unwrap();
    message.write_all(b"hello").await.unwrap();
    message.finish().unwrap();
    let _ = message.stopped().await.unwrap();
    connection.close(0u32.into(), b"test complete");
}
