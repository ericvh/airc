//! Datagrams between iroh endpoints on the loopback interface.

use std::time::Duration;

use airc_net::PeerId;
use airc_net::iroh::testing::Relay;
use airc_net::iroh::{Error, MAX_DATAGRAM_BYTES, Transport};
use airc_net::{Config, Limits, PeerAddr, Relays};

const WAIT: Duration = Duration::from_secs(30);

async fn endpoint(relays: Relays, direct: bool) -> Transport {
    endpoint_with_policy(relays, direct, false).await
}

async fn endpoint_with_policy(relays: Relays, direct: bool, require_hybrid: bool) -> Transport {
    let transport = Transport::bind(Config {
        relays,
        direct,
        require_hybrid,
        insecure_relay_certificates: true,
        loopback: true,
        ..Config::default()
    })
    .await
    .unwrap();
    tokio::time::timeout(WAIT, transport.online())
        .await
        .expect("endpoint comes online");
    transport
}

/// The endpoint's address with its socket addresses moved to the loopback
/// interface. The macOS application firewall asks for approval, per test
/// binary, before it lets traffic in on other interfaces.
fn local(transport: &Transport) -> PeerAddr {
    let mut addr = transport.addr();
    for socket in &mut addr.direct {
        socket.set_ip(if socket.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    addr.direct.sort();
    addr.direct.dedup();
    addr
}

async fn next(transport: &Transport) -> (PeerId, Vec<u8>) {
    let datagram = tokio::time::timeout(WAIT, transport.recv())
        .await
        .expect("a datagram arrives")
        .expect("transport is open");
    assert_eq!(datagram.to, transport.peer_id());
    (datagram.from, datagram.bytes)
}

#[tokio::test(flavor = "multi_thread")]
async fn datagrams_travel_through_a_relay_when_no_direct_path_exists() {
    let relay = Relay::spawn().await;
    let relays = Relays::Custom(vec![relay.url.clone()]);
    let a = endpoint_with_policy(relays.clone(), false, true).await;
    let b = endpoint_with_policy(relays, false, true).await;
    assert!(a.addr().direct.is_empty());
    assert_eq!(a.addr().relays.len(), 1);

    // Only A is told where B is. B answers on the connection A opened.
    a.add_peer(&local(&b)).unwrap();
    a.send(&b.peer_id(), b"ping").await.unwrap();
    assert_eq!(next(&b).await, (a.peer_id(), b"ping".to_vec()));
    b.send(&a.peer_id(), b"pong").await.unwrap();
    assert_eq!(next(&a).await, (b.peer_id(), b"pong".to_vec()));
    assert_eq!(a.connected(), [b.peer_id()]);
    assert_hybrid(&a, &b);

    let large = vec![7u8; MAX_DATAGRAM_BYTES];
    a.send(&b.peer_id(), &large).await.unwrap();
    assert_eq!(next(&b).await.1, large);
    assert!(matches!(
        a.send(&b.peer_id(), &vec![0u8; MAX_DATAGRAM_BYTES + 1])
            .await,
        Err(Error::TooLarge)
    ));
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn datagrams_travel_directly_without_a_relay() {
    let a = endpoint(Relays::Disabled, true).await;
    let b = endpoint(Relays::Disabled, true).await;
    assert!(b.addr().relays.is_empty());
    a.add_peer(&local(&b)).unwrap();
    for n in 0..20u8 {
        a.send(&b.peer_id(), &[n]).await.unwrap();
    }
    let mut got = Vec::new();
    for _ in 0..20 {
        got.push(next(&b).await.1[0]);
    }
    got.sort_unstable();
    assert_eq!(got, (0..20).collect::<Vec<_>>());
    assert_hybrid(&a, &b);
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_endpoint_keeps_its_id_with_its_key_and_reconnects_after_a_restart() {
    let a = endpoint(Relays::Disabled, true).await;
    let secret = [9u8; 32];
    let bind = || {
        Transport::bind(Config {
            secret: Some(secret),
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        })
    };
    let b = bind().await.unwrap();
    let id = b.peer_id();
    a.add_peer(&local(&b)).unwrap();
    a.send(&id, b"one").await.unwrap();
    assert_eq!(next(&b).await.1, b"one");
    assert_hybrid(&a, &b);
    b.close().await;
    drop(b);

    let b = bind().await.unwrap();
    assert_eq!(b.peer_id(), id);
    a.add_peer(&local(&b)).unwrap();
    // The held connection is dead. Sending succeeds once it is noticed.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if a.send(&id, b"two").await.is_ok()
            && let Ok(Some(datagram)) =
                tokio::time::timeout(Duration::from_millis(500), b.recv()).await
        {
            assert_eq!(datagram.bytes, b"two");
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "no reconnection");
    }

    assert_hybrid(&a, &b);
    assert!(matches!(
        a.send(&PeerId(vec![1, 2, 3]), b"x").await,
        Err(Error::PeerId)
    ));
    a.close().await;
    b.close().await;
}

async fn limited(limits: Limits) -> Transport {
    Transport::bind(Config {
        relays: Relays::Disabled,
        limits,
        loopback: true,
        ..Config::default()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_beyond_the_limit_are_closed() {
    let a = limited(Limits {
        max_connections: 1,
        ..Limits::default()
    })
    .await;
    let b = endpoint(Relays::Disabled, true).await;
    let c = endpoint(Relays::Disabled, true).await;
    b.add_peer(&local(&a)).unwrap();
    c.add_peer(&local(&a)).unwrap();
    b.send(&a.peer_id(), b"first").await.unwrap();
    assert_eq!(next(&a).await, (b.peer_id(), b"first".to_vec()));

    // The second endpoint is refused: nothing it sends arrives.
    let _ = c.send(&a.peer_id(), b"second").await;
    // The accepting side completes the handshake after the connecting side.
    tokio::time::sleep(Duration::from_millis(500)).await;
    b.send(&a.peer_id(), b"third").await.unwrap();
    assert_eq!(next(&a).await, (b.peer_id(), b"third".to_vec()));
    assert_eq!(a.connected(), [b.peer_id()]);

    // Its place is free once the first connection ends.
    b.close().await;
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if c.send(&a.peer_id(), b"fourth").await.is_ok()
            && let Ok(Some(datagram)) =
                tokio::time::timeout(Duration::from_millis(500), a.recv()).await
        {
            assert_eq!(
                (datagram.from, datagram.bytes),
                (c.peer_id(), b"fourth".to_vec())
            );
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the place was not freed"
        );
    }

    // The one place is taken again. Peers the application names are not
    // refused: one that connects, and one this endpoint connects to.
    let d = endpoint(Relays::Disabled, true).await;
    a.add_peer(&local(&d)).unwrap();
    d.add_peer(&local(&a)).unwrap();
    d.send(&a.peer_id(), b"named").await.unwrap();
    assert_eq!(next(&a).await, (d.peer_id(), b"named".to_vec()));
    let e = endpoint(Relays::Disabled, true).await;
    a.add_peer(&local(&e)).unwrap();
    a.send(&e.peer_id(), b"outbound").await.unwrap();
    assert_eq!(next(&e).await, (a.peer_id(), b"outbound".to_vec()));
    a.close().await;
    c.close().await;
    d.close().await;
    e.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_is_read_at_the_configured_rate() {
    let a = limited(Limits {
        burst_bytes: 150_000,
        bytes_per_second: 100_000,
        ..Limits::default()
    })
    .await;
    let b = endpoint(Relays::Disabled, true).await;
    b.add_peer(&local(&a)).unwrap();
    let started = tokio::time::Instant::now();
    for _ in 0..4 {
        b.send(&a.peer_id(), &vec![1u8; 100_000]).await.unwrap();
    }
    for _ in 0..4 {
        assert_eq!(next(&a).await.1.len(), 100_000);
    }
    // 400 kB against a burst of 150 kB and 100 kB/s: the fourth datagram is
    // read once the first three are paid for, 1.5 s in.
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(1400),
        "read in {elapsed:?}"
    );
    a.close().await;
    b.close().await;
}

fn assert_hybrid(a: &Transport, b: &Transport) {
    for (local, remote) in [(a, b), (b, a)] {
        let connection = local
            .peer_connection(&remote.peer_id())
            .expect("open peer QUIC");
        assert_eq!(connection.key_exchange.as_deref(), Some("X25519MLKEM768"));
    }
}

async fn legacy_endpoint() -> ::iroh::Endpoint {
    ::iroh::Endpoint::builder(::iroh::endpoint::presets::Minimal)
        .relay_mode(::iroh::RelayMode::Disabled)
        .alpns(vec![airc_net::iroh::ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap()
}

fn legacy_address(peer: &::iroh::Endpoint) -> PeerAddr {
    PeerAddr {
        peer: PeerId(peer.id().as_bytes().to_vec()),
        relays: Vec::new(),
        direct: peer.addr().ip_addrs().copied().collect(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn compatibility_mode_uses_and_reports_a_classical_group_for_a_legacy_peer() {
    let peer = legacy_endpoint().await;
    let upgraded = endpoint(Relays::Disabled, true).await;
    let addr = legacy_address(&peer);
    upgraded.add_peer(&addr).unwrap();

    let receive = async {
        let connection = peer.accept().await.unwrap().await.unwrap();
        let handshake = connection
            .handshake_data()
            .unwrap()
            .downcast::<noq::crypto::rustls::HandshakeData>()
            .unwrap();
        let group = handshake.negotiated_key_exchange_group.unwrap();
        assert!(matches!(
            group,
            noq::rustls::NamedGroup::X25519
                | noq::rustls::NamedGroup::secp256r1
                | noq::rustls::NamedGroup::secp384r1
        ));
        let bytes = connection
            .accept_uni()
            .await
            .unwrap()
            .read_to_end(32)
            .await
            .unwrap();
        assert_eq!(bytes, b"still compatible");
        (group, connection)
    };
    let (sent, (legacy_group, _connection)) = tokio::time::timeout(WAIT, async {
        tokio::join!(upgraded.send(&addr.peer, b"still compatible"), receive)
    })
    .await
    .unwrap();
    sent.unwrap();
    assert_eq!(
        upgraded.peer_connection(&addr.peer).unwrap().key_exchange,
        Some(format!("{legacy_group:?}")),
    );
    upgraded.close().await;
    peer.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn required_hybrid_refuses_classical_dials_and_accepts_before_delivery() {
    let legacy = legacy_endpoint().await;
    let strict = endpoint_with_policy(Relays::Disabled, true, true).await;
    let addr = legacy_address(&legacy);
    strict.add_peer(&addr).unwrap();

    let reveal_outbound = async {
        if let Ok(connection) = legacy.accept().await.unwrap().await {
            assert!(connection.accept_uni().await.is_err());
        }
    };
    let (sent, ()) = tokio::time::timeout(WAIT, async {
        tokio::join!(strict.send(&addr.peer, b"never sent"), reveal_outbound)
    })
    .await
    .unwrap();
    assert!(matches!(sent, Err(Error::HybridRequired)));

    let mut strict_addr = ::iroh::EndpointAddr::new(
        ::iroh::EndpointId::from_bytes(strict.peer_id().0.as_slice().try_into().unwrap()).unwrap(),
    );
    for socket in local(&strict).direct {
        strict_addr = strict_addr.with_ip_addr(socket);
    }
    let established = tokio::time::timeout(WAIT, legacy.connect(strict_addr, airc_net::iroh::ALPN))
        .await
        .unwrap();
    if let Ok(connection) = established {
        if let Ok(mut stream) = connection.open_uni().await {
            let _ = stream.write_all(b"never delivered").await;
            let _ = stream.finish();
        }
        let reason = tokio::time::timeout(WAIT, connection.closed())
            .await
            .unwrap();
        assert!(
            reason.to_string().contains("requires X25519MLKEM768"),
            "{reason}"
        );
    }
    assert!(strict.peer_connection(&addr.peer).is_none());
    assert!(strict.connected().is_empty());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), strict.recv())
            .await
            .is_err()
    );
    strict.close().await;
    legacy.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_endpoint_records_when_a_peer_connected_and_when_attempts_began_failing() {
    let a = endpoint(Relays::Disabled, true).await;
    let b = endpoint(Relays::Disabled, true).await;
    assert_eq!(a.contact(&b.peer_id()), Default::default());

    a.add_peer(&local(&b)).unwrap();
    a.send(&b.peer_id(), b"ping").await.unwrap();
    assert_eq!(next(&b).await, (a.peer_id(), b"ping".to_vec()));
    let contact = a.contact(&b.peer_id());
    assert!(contact.connected_ms.is_some());
    assert_eq!((contact.failing_since_ms, contact.failure), (None, None));

    // An endpoint with no route fails at once, and the failures run on
    // from the first one until a new address is given.
    let lost = endpoint(Relays::Disabled, true).await;
    let unreachable = PeerAddr {
        peer: lost.peer_id(),
        relays: Vec::new(),
        direct: Vec::new(),
    };
    lost.close().await;
    a.add_peer(&unreachable).unwrap();
    assert!(a.send(&unreachable.peer, b"lost").await.is_err());
    let first = a.contact(&unreachable.peer);
    assert!(first.failing_since_ms.is_some() && first.failure.is_some());
    assert_eq!(first.connected_ms, None);
    assert!(a.send(&unreachable.peer, b"lost").await.is_err());
    assert_eq!(
        a.contact(&unreachable.peer).failing_since_ms,
        first.failing_since_ms
    );
    a.add_peer(&unreachable).unwrap();
    assert_eq!(a.contact(&unreachable.peer).failing_since_ms, None);
}
