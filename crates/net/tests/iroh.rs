//! Datagrams between iroh endpoints on the loopback interface.

mod common;

use std::time::Duration;

use airc_crypto::KeyFingerprint;
use airc_net::PeerId;
use airc_net::iroh::testing::Relay;
use airc_net::iroh::{Error, MAX_DATAGRAM_BYTES, Transport};
use airc_net::{Config, Limits, PeerAddr, Relays};
use common::{WAIT, local};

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

async fn next(transport: &Transport) -> (PeerId, Vec<u8>) {
    let datagram = tokio::time::timeout(WAIT, transport.recv())
        .await
        .expect("a datagram arrives")
        .expect("transport is open");
    assert_eq!(datagram.to, transport.peer_id());
    (datagram.from, datagram.bytes.into())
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

#[tokio::test]
async fn sponsored_mailbox_routes_combine_hints_without_spending_endpoint_slots() {
    let transport = endpoint(Relays::Disabled, true).await;
    let first = endpoint(Relays::Disabled, true).await;
    let second = endpoint(Relays::Disabled, true).await;
    let mut first_addr = local(&first);
    first_addr.direct = vec!["127.0.0.1:40001".parse().unwrap()];
    let repeated = (first_addr.clone(), first.peer_auth_key());
    let mut registrations = vec![repeated; 32];
    first_addr.direct = vec!["127.0.0.1:40002".parse().unwrap()];
    registrations.push((first_addr, first.peer_auth_key()));
    registrations.push((local(&second), second.peer_auth_key()));

    let mut peers = transport.set_mailbox_routes(registrations);
    peers.sort_unstable();
    let mut expected = [first.peer_id(), second.peer_id()];
    expected.sort_unstable();
    assert_eq!(peers, expected);
    assert_eq!(
        transport
            .configured_address(&first.peer_id())
            .unwrap()
            .direct,
        [
            "127.0.0.1:40001".parse::<std::net::SocketAddr>().unwrap(),
            "127.0.0.1:40002".parse().unwrap(),
        ],
    );
    transport.set_compact_pins(
        [],
        [],
        [(
            first.peer_id(),
            KeyFingerprint::peer_auth(&second.peer_auth_key()),
        )],
    );
    assert_eq!(
        transport.set_mailbox_routes(vec![
            (local(&first), first.peer_auth_key()),
            (local(&second), second.peer_auth_key()),
        ]),
        [second.peer_id()],
    );
    assert!(transport.configured_address(&first.peer_id()).is_none());
    transport.close().await;
    first.close().await;
    second.close().await;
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
            assert_eq!(datagram.bytes.as_ref(), b"two");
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
async fn concurrent_sends_to_a_new_peer_share_one_connection() {
    let limits = Limits {
        max_connections_per_peer: 1,
        ..Limits::default()
    };
    let a = limited(limits).await;
    let b = limited(limits).await;
    a.add_peer(&local(&b)).unwrap();
    let to = b.peer_id();
    let (first, second) = tokio::join!(a.send(&to, b"first"), a.send(&to, b"second"));
    first.unwrap();
    second.unwrap();
    let mut received = vec![next(&b).await.1, next(&b).await.1];
    received.sort();
    assert_eq!(received, [b"first".to_vec(), b"second".to_vec()]);
    assert_eq!(a.connected(), [b.peer_id()]);
    a.close().await;
    b.close().await;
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
                (datagram.from, datagram.bytes.into()),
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
        .alpns(vec![airc_net::iroh::ALPN_V1.to_vec()])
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
    let established =
        tokio::time::timeout(WAIT, legacy.connect(strict_addr, airc_net::iroh::ALPN_V1))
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
    assert!(!a.retry_due(&unreachable.peer, std::time::Instant::now(), 60));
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
    assert!(a.retry_due(&unreachable.peer, std::time::Instant::now(), 60));
    assert!(a.send(&unreachable.peer, b"lost").await.is_err());
    a.retry_peer(&unreachable.peer);
    assert!(a.retry_due(&unreachable.peer, std::time::Instant::now(), 60));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_after_a_corrected_route_does_not_wait_for_the_dial_to_the_stale_one() {
    let a = std::sync::Arc::new(endpoint(Relays::Disabled, true).await);
    let b = endpoint(Relays::Disabled, true).await;
    // 192.0.2.0/24 is reserved for documentation: a handshake sent there
    // gets no answer, so the dial runs until its 10 s timeout.
    a.add_peer(&PeerAddr {
        peer: b.peer_id(),
        relays: Vec::new(),
        direct: vec!["192.0.2.1:4433".parse().unwrap()],
    })
    .unwrap();
    let stale = tokio::spawn({
        let (a, b) = (a.clone(), b.peer_id());
        async move { a.send(&b, b"stale").await }
    });
    tokio::time::timeout(WAIT, async {
        while !a.is_dialing(&b.peer_id()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the dial to the stale route starts");
    assert!(!a.retry_due(
        &b.peer_id(),
        std::time::Instant::now() + Duration::from_secs(61),
        60
    ));

    a.add_peer(&local(&b)).unwrap();
    tokio::time::timeout(Duration::from_secs(5), a.send(&b.peer_id(), b"ping"))
        .await
        .expect("the send does not wait for the stale dial")
        .unwrap();
    // The stale dial may finish once iroh has learned the new path, so its
    // datagram can arrive too.
    let first = next(&b).await;
    if first.1 != b"ping" {
        assert_eq!(first, (a.peer_id(), b"stale".to_vec()));
        assert_eq!(next(&b).await, (a.peer_id(), b"ping".to_vec()));
    }
    stale.abort();
    a.close().await;
    b.close().await;
}

#[tokio::test]
async fn failed_sync_dials_back_off_until_the_route_changes() {
    let a = endpoint(Relays::Disabled, true).await;
    let b = endpoint(Relays::Disabled, true).await;
    let peer = b.peer_id();
    a.add_peer(&PeerAddr {
        peer: peer.clone(),
        relays: Vec::new(),
        direct: Vec::new(),
    })
    .unwrap();
    let (notify, mut ready) = tokio::sync::mpsc::channel(1);
    let mut at = std::time::Instant::now();
    for delay in [2, 4, 8, 16, 32, 60, 60] {
        assert!(!a.connect_for_sync(&peer, at, 60, &notify));
        assert!(a.is_dialing(&peer));
        tokio::time::timeout(WAIT, async {
            while a.is_dialing(&peer) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(ready.try_recv().is_err());
        at += Duration::from_secs(delay);
        let before = at.checked_sub(Duration::from_millis(1)).unwrap();
        assert!(!a.connect_for_sync(&peer, before, 60, &notify));
        assert!(!a.is_dialing(&peer));
    }
    a.add_peer(&local(&b)).unwrap();
    assert!(!a.connect_for_sync(&peer, std::time::Instant::now(), 60, &notify));
    assert_eq!(
        tokio::time::timeout(WAIT, ready.recv()).await.unwrap(),
        Some(peer)
    );
    a.close().await;
    b.close().await;
}

#[tokio::test]
async fn a_sync_requested_during_a_send_joins_its_dial() {
    let a = endpoint(Relays::Disabled, true).await;
    let b = endpoint(Relays::Disabled, true).await;
    let peer = b.peer_id();
    a.add_peer(&local(&b)).unwrap();
    // Poll just enough to start the dial, before the runtime can admit it.
    let mut send = std::pin::pin!(a.send(&peer, b"first"));
    std::future::poll_fn(|cx| {
        assert!(send.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    assert!(a.is_dialing(&peer));
    let (notify, mut ready) = tokio::sync::mpsc::channel(1);
    assert!(!a.connect_for_sync(&peer, std::time::Instant::now(), 60, &notify));
    send.await.unwrap();
    assert_eq!(
        tokio::time::timeout(WAIT, ready.recv()).await.unwrap(),
        Some(peer.clone())
    );
    a.close().await;
    b.close().await;
}

#[tokio::test]
async fn one_notification_when_a_sync_dial_is_admitted() {
    let a = endpoint(Relays::Disabled, true).await;
    let b = endpoint(Relays::Disabled, true).await;
    let peer = b.peer_id();
    a.add_peer(&local(&b)).unwrap();
    let (send, mut ready) = tokio::sync::mpsc::channel(2);
    let at = std::time::Instant::now();
    assert!(!a.connect_for_sync(&peer, at, 60, &send));
    assert!(!a.connect_for_sync(&peer, at, 60, &send));
    assert_eq!(
        tokio::time::timeout(WAIT, ready.recv()).await.unwrap(),
        Some(peer.clone())
    );
    assert!(a.peer_connection(&peer).is_some());
    assert!(a.connect_for_sync(&peer, at, 60, &send));
    assert!(ready.try_recv().is_err());
    a.close().await;
    b.close().await;
}

// Peer authentication.

use airc_crypto::suites::Hybrid;
use airc_crypto::{PublicKey, SecretKey, SeededEntropy, Suite};
use airc_net::iroh::PeerAuth;
use airc_proto::{
    PEER_AUTH_EXPORTER_BYTES, PEER_AUTH_EXPORTER_LABEL, PeerAuthProof, PeerAuthStatement, PeerRole,
};

fn peer_auth_key(seed: &[u8]) -> (SecretKey, PublicKey) {
    Hybrid.sig_keygen(&mut SeededEntropy::new(seed)).unwrap()
}

async fn authenticating(seed: &[u8], require_peer_auth: bool) -> (Transport, PublicKey) {
    let (secret, public) = peer_auth_key(seed);
    let transport = Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        require_peer_auth,
        peer_auth: Some(secret),
        ..Config::default()
    })
    .await
    .unwrap();
    assert_eq!(transport.peer_auth_key(), public);
    (transport, public)
}

/// An endpoint that offers and accepts `airc/1` only, as earlier builds do.
async fn earlier_build() -> Transport {
    Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        v1_only: true,
        ..Config::default()
    })
    .await
    .unwrap()
}

/// Waits until `local` reports a peer authentication result for `remote`.
async fn peer_auth(local: &Transport, remote: &PeerId) -> PeerAuth {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(result) = local
                .peer_connection(remote)
                .and_then(|connection| connection.peer_auth)
            {
                return result;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a peer authentication result")
}

async fn nothing_arrives(transport: &Transport) {
    assert!(
        tokio::time::timeout(Duration::from_millis(500), transport.recv())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn peer_state_tracks_pin_changes_on_the_same_connection() {
    let (a, _) = authenticating(b"reader", false).await;
    let (b, key) = authenticating(b"remote", false).await;
    let peer = b.peer_id();
    a.add_peer(&local(&b)).unwrap();
    a.send(&peer, b"connected").await.unwrap();
    next(&b).await;
    assert_eq!(peer_auth(&a, &peer).await, PeerAuth::Unpinned(key.clone()));
    let state = || a.peer_state(&peer).0.unwrap();
    let before = state();
    assert_eq!(before.key_exchange.as_deref(), Some("X25519MLKEM768"));
    a.set_pins([(peer.clone(), key.clone())]);
    let pinned = state();
    assert_eq!(pinned.key_exchange, before.key_exchange);
    assert_eq!(pinned.peer_auth, Some(PeerAuth::Authenticated(key)));
    a.set_pins([]);
    assert_eq!(state(), before);
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pinned_keys_authenticate_both_ends_in_required_mode() {
    let (a, key_a) = authenticating(b"peer auth a", true).await;
    let (b, key_b) = authenticating(b"peer auth b", true).await;
    a.set_pins([(b.peer_id(), key_b.clone())]);
    b.set_pins([(a.peer_id(), key_a.clone())]);
    a.add_peer(&local(&b)).unwrap();
    a.send(&b.peer_id(), b"ping").await.unwrap();
    let (datagram, proof) = tokio::time::timeout(WAIT, b.recv_with_peer_key())
        .await
        .expect("a datagram arrives")
        .expect("transport is open");
    assert_eq!(datagram.from, a.peer_id());
    assert_eq!(datagram.to, b.peer_id());
    assert_eq!(datagram.bytes.as_ref(), b"ping");
    assert_eq!(proof.as_ref(), Some(&key_a));
    b.send(&a.peer_id(), b"pong").await.unwrap();
    assert_eq!(next(&a).await, (b.peer_id(), b"pong".to_vec()));
    assert_eq!(
        peer_auth(&a, &b.peer_id()).await,
        PeerAuth::Authenticated(key_b)
    );
    assert_eq!(
        peer_auth(&b, &a.peer_id()).await,
        PeerAuth::Authenticated(key_a.clone())
    );
    assert_hybrid(&a, &b);

    // Unpinning closes the connection in required mode.
    b.set_pins([]);
    let deadline = tokio::time::Instant::now() + WAIT;
    while b.peer_connection(&a.peer_id()).is_some() {
        assert!(tokio::time::Instant::now() < deadline, "still connected");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unpinned_key_is_reported_and_a_wrong_pin_is_refused_in_required_mode() {
    let (a, key_a) = authenticating(b"unpinned a", false).await;
    let (b, key_b) = authenticating(b"unpinned b", false).await;
    a.add_peer(&local(&b)).unwrap();
    a.send(&b.peer_id(), b"compatible").await.unwrap();
    assert_eq!(next(&b).await.1, b"compatible");
    assert_eq!(peer_auth(&a, &b.peer_id()).await, PeerAuth::Unpinned(key_b));
    assert_eq!(
        peer_auth(&b, &a.peer_id()).await,
        PeerAuth::Unpinned(key_a.clone())
    );
    assert_eq!(PeerAuth::Unpinned(key_a.clone()).name(), "unpinned");

    // A strict endpoint that pins another key refuses both directions.
    let (strict, _) = authenticating(b"strict", true).await;
    let (_, other) = peer_auth_key(b"someone else");
    strict.set_pins([(a.peer_id(), other.clone()), (b.peer_id(), other)]);
    strict.add_peer(&local(&b)).unwrap();
    assert!(matches!(
        strict.send(&b.peer_id(), b"never sent").await,
        Err(Error::PeerAuthUnpinned)
    ));
    nothing_arrives(&b).await;
    a.add_peer(&local(&strict)).unwrap();
    let _ = a.send(&strict.peer_id(), b"never delivered").await;
    nothing_arrives(&strict).await;
    assert!(strict.connected().is_empty());

    // The right pin admits it.
    strict.set_pins([(a.peer_id(), key_a)]);
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if a.send(&strict.peer_id(), b"admitted").await.is_ok()
            && let Ok(Some(datagram)) =
                tokio::time::timeout(Duration::from_millis(500), strict.recv()).await
        {
            assert_eq!(datagram.bytes.as_ref(), b"admitted");
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "not admitted");
    }
    a.close().await;
    b.close().await;
    strict.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_build_is_absent_in_compatibility_mode_and_refused_in_required_mode() {
    let earlier = earlier_build().await;
    let (upgraded, _) = authenticating(b"upgraded", false).await;
    upgraded.add_peer(&local(&earlier)).unwrap();
    upgraded.send(&earlier.peer_id(), b"dialed").await.unwrap();
    assert_eq!(next(&earlier).await.1, b"dialed");
    assert_eq!(
        peer_auth(&upgraded, &earlier.peer_id()).await,
        PeerAuth::Absent
    );
    earlier
        .send(&upgraded.peer_id(), b"answered")
        .await
        .unwrap();
    assert_eq!(next(&upgraded).await.1, b"answered");
    upgraded.close().await;

    // Required mode, dialing.
    let (strict, _) = authenticating(b"strict dialer", true).await;
    strict.add_peer(&local(&earlier)).unwrap();
    assert!(matches!(
        strict.send(&earlier.peer_id(), b"never sent").await,
        Err(Error::PeerAuthAbsent)
    ));
    nothing_arrives(&earlier).await;

    // Required mode, accepting.
    let other = earlier_build().await;
    other.add_peer(&local(&strict)).unwrap();
    let _ = other.send(&strict.peer_id(), b"never delivered").await;
    nothing_arrives(&strict).await;
    assert!(strict.connected().is_empty());
    let contact = strict.contact(&other.peer_id());
    assert!(
        contact
            .failure
            .is_some_and(|failure| failure.contains("no proof")),
    );
    strict.close().await;
    earlier.close().await;
    other.close().await;
}

/// A raw endpoint on `airc/2` that writes proofs of its own choosing.
async fn raw_endpoint(secret: [u8; 32], accept: bool) -> ::iroh::Endpoint {
    let mut builder = ::iroh::Endpoint::builder(::iroh::endpoint::presets::Minimal)
        .secret_key(::iroh::SecretKey::from_bytes(&secret))
        .relay_mode(::iroh::RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap();
    if accept {
        builder = builder.alpns(vec![airc_net::iroh::ALPN.to_vec()]);
    }
    builder.bind().await.unwrap()
}

fn iroh_addr(transport: &Transport) -> ::iroh::EndpointAddr {
    let id = ::iroh::EndpointId::from_bytes(transport.peer_id().0.as_slice().try_into().unwrap())
        .unwrap();
    local(transport)
        .direct
        .into_iter()
        .fold(::iroh::EndpointAddr::new(id), |addr, socket| {
            addr.with_ip_addr(socket)
        })
}

/// The dialer's proof on `connection`, with `secret`.
fn dialer_proof(
    connection: &::iroh::endpoint::Connection,
    local: ::iroh::EndpointId,
    secret: &SecretKey,
) -> Vec<u8> {
    let mut exporter = [0u8; PEER_AUTH_EXPORTER_BYTES];
    connection
        .export_keying_material(&mut exporter, PEER_AUTH_EXPORTER_LABEL, &[])
        .unwrap();
    let statement = PeerAuthStatement::new(
        &exporter,
        local.as_bytes(),
        connection.remote_id().as_bytes(),
        PeerRole::Dialer,
    );
    let proof = PeerAuthProof::sign(secret, &statement, &airc_crypto::Registry::default()).unwrap();
    let mut bytes = vec![1u8];
    bytes.extend(proof.to_bytes().unwrap());
    bytes
}

/// Dials `strict` from `raw`, sends a datagram, then `proof` on the peer
/// authentication stream. Returns whether the strict end answered.
async fn present(
    raw: &::iroh::Endpoint,
    strict: &Transport,
    proof: impl FnOnce(&::iroh::endpoint::Connection) -> Vec<u8>,
) -> (::iroh::endpoint::Connection, bool) {
    let connection = raw
        .connect(iroh_addr(strict), airc_net::iroh::ALPN)
        .await
        .unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    // A datagram sent before the proof.
    if let Ok(mut stream) = connection.open_uni().await {
        let _ = stream.write_all(b"early datagram").await;
        let _ = stream.finish();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let bytes = proof(&connection);
    send.write_all(&bytes).await.unwrap();
    send.finish().unwrap();
    let answered = recv
        .read_to_end(16 * 1024)
        .await
        .is_ok_and(|b| !b.is_empty());
    (connection, answered)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proof_from_another_session_is_refused_before_any_datagram() {
    let (strict, _) = authenticating(b"replay victim", true).await;
    let (secret, public) = peer_auth_key(b"replaying endpoint");
    let raw = raw_endpoint([5; 32], false).await;
    strict.set_pins([(PeerId(raw.id().as_bytes().to_vec()), public.clone())]);

    // First session: a valid proof admits the endpoint, and its datagram,
    // sent before the proof, arrives once it is verified.
    let mut recorded = Vec::new();
    let (first, answered) = present(&raw, &strict, |connection| {
        recorded = dialer_proof(connection, raw.id(), &secret);
        recorded.clone()
    })
    .await;
    assert!(answered);
    assert_eq!(next(&strict).await.1, b"early datagram");
    assert_eq!(
        peer_auth(&strict, &PeerId(raw.id().as_bytes().to_vec())).await,
        PeerAuth::Authenticated(public)
    );
    first.close(0u32.into(), b"done");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Second session: the recorded proof is refused and the datagram sent
    // before it is never delivered.
    let (second, _) = present(&raw, &strict, |_| recorded.clone()).await;
    let reason = tokio::time::timeout(WAIT, second.closed()).await.unwrap();
    assert!(
        reason.to_string().contains("peer authentication failed"),
        "{reason}"
    );
    nothing_arrives(&strict).await;
    strict.close().await;
    raw.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reflected_proof_and_a_malformed_proof_are_refused() {
    // A dialer's proof sent back to it by the acceptor.
    let reflector = raw_endpoint([6; 32], true).await;
    let (strict, _) = authenticating(b"reflection victim", true).await;
    let (_, own) = peer_auth_key(b"reflection victim");
    let reflector_id = PeerId(reflector.id().as_bytes().to_vec());
    strict.set_pins([(reflector_id.clone(), own)]);
    strict
        .add_peer(&PeerAddr {
            peer: reflector_id.clone(),
            relays: Vec::new(),
            direct: reflector.addr().ip_addrs().copied().collect(),
        })
        .unwrap();
    let reflect = async {
        let connection = reflector.accept().await.unwrap().await.unwrap();
        let (mut send, mut recv) = connection.accept_bi().await.unwrap();
        let bytes = recv.read_to_end(16 * 1024).await.unwrap();
        send.write_all(&bytes[1..]).await.unwrap();
        send.finish().unwrap();
        connection
    };
    let (sent, _connection) = tokio::time::timeout(WAIT, async {
        tokio::join!(strict.send(&reflector_id, b"never sent"), reflect)
    })
    .await
    .unwrap();
    assert!(matches!(sent, Err(Error::PeerAuthFailed(_))), "{sent:?}");

    // Bytes that are not a proof.
    let raw = raw_endpoint([7; 32], false).await;
    let (connection, _) = present(&raw, &strict, |_| vec![1, 0xff, 0xff]).await;
    let reason = tokio::time::timeout(WAIT, connection.closed())
        .await
        .unwrap();
    assert!(reason.to_string().contains("malformed"), "{reason}");
    nothing_arrives(&strict).await;
    strict.close().await;
    reflector.close().await;
    raw.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_required_acceptor_withholds_its_proof_from_an_unpinned_dialer() {
    let (strict, _) = authenticating(b"discreet acceptor", true).await;
    let (secret, _) = peer_auth_key(b"unknown dialer");
    let raw = raw_endpoint([10; 32], false).await;
    let (connection, answered) = present(&raw, &strict, |connection| {
        dialer_proof(connection, raw.id(), &secret)
    })
    .await;
    assert!(!answered);
    let reason = tokio::time::timeout(WAIT, connection.closed())
        .await
        .unwrap();
    assert!(reason.to_string().contains("no pin"), "{reason}");
    nothing_arrives(&strict).await;
    strict.close().await;
    raw.close().await;
}

/// The acceptor's proof on `connection`, with `secret`.
fn acceptor_proof(
    connection: &::iroh::endpoint::Connection,
    local: ::iroh::EndpointId,
    secret: &SecretKey,
) -> Vec<u8> {
    let mut exporter = [0u8; PEER_AUTH_EXPORTER_BYTES];
    connection
        .export_keying_material(&mut exporter, PEER_AUTH_EXPORTER_LABEL, &[])
        .unwrap();
    let statement = PeerAuthStatement::new(
        &exporter,
        connection.remote_id().as_bytes(),
        local.as_bytes(),
        PeerRole::Acceptor,
    );
    let proof = PeerAuthProof::sign(secret, &statement, &airc_crypto::Registry::default()).unwrap();
    proof.to_bytes().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_cancelled_during_peer_authentication_frees_its_connection() {
    let (strict, _) = authenticating(b"impatient dialer", true).await;
    let (secret, public) = peer_auth_key(b"slow acceptor");
    let acceptor = raw_endpoint([9; 32], true).await;
    let acceptor_id = PeerId(acceptor.id().as_bytes().to_vec());
    strict.set_pins([(acceptor_id.clone(), public)]);
    strict
        .add_peer(&PeerAddr {
            peer: acceptor_id.clone(),
            relays: Vec::new(),
            direct: acceptor.addr().ip_addrs().copied().collect(),
        })
        .unwrap();

    // The acceptor withholds its proof on the connections it takes until
    // `answer` is set, and answers on later ones.
    let answer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (withheld_tx, mut withheld) = tokio::sync::mpsc::unbounded_channel();
    let (datagrams_tx, mut datagrams) = tokio::sync::mpsc::unbounded_channel();
    let serving = tokio::spawn({
        let acceptor = acceptor.clone();
        let answer = answer.clone();
        async move {
            while let Some(incoming) = acceptor.accept().await {
                let Ok(connection) = incoming.await else {
                    continue;
                };
                let answer = answer.load(std::sync::atomic::Ordering::SeqCst);
                let (withheld_tx, datagrams_tx) = (withheld_tx.clone(), datagrams_tx.clone());
                let local = acceptor.id();
                let secret = secret.clone();
                tokio::spawn(async move {
                    let Ok((mut send, mut recv)) = connection.accept_bi().await else {
                        return;
                    };
                    let _ = recv.read_to_end(16 * 1024).await;
                    if !answer {
                        let _ = withheld_tx.send((connection, send, recv));
                        return;
                    }
                    let _ = send
                        .write_all(&acceptor_proof(&connection, local, &secret))
                        .await;
                    let _ = send.finish();
                    while let Ok(mut stream) = connection.accept_uni().await {
                        if let Ok(bytes) = stream.read_to_end(1024).await {
                            let _ = datagrams_tx.send(bytes);
                        }
                    }
                });
            }
        }
    });

    // Three sends whose callers give up while the proof is withheld.
    for _ in 0..3 {
        let sent = tokio::time::timeout(
            Duration::from_millis(500),
            strict.send(&acceptor_id, b"never sent"),
        )
        .await;
        assert!(!matches!(sent, Ok(Ok(()))), "{sent:?}");
    }

    // The dialer closes each withheld connection once the proof is overdue.
    let mut held = Vec::new();
    while let Ok(Some(connection)) =
        tokio::time::timeout(Duration::from_secs(1), withheld.recv()).await
    {
        held.push(connection);
    }
    assert!(!held.is_empty());
    for (connection, _, _) in &held {
        let reason = tokio::time::timeout(WAIT, connection.closed())
            .await
            .expect("the withheld connection is closed");
        assert!(reason.to_string().contains("no proof"), "{reason}");
    }

    // A well-behaved connection is admitted afterwards. The send waits
    // until the last withheld dial has ended, so it starts a dial of its own.
    answer.store(true, std::sync::atomic::Ordering::SeqCst);
    tokio::time::timeout(WAIT, async {
        while strict.is_dialing(&acceptor_id) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the withheld dials end");
    strict.send(&acceptor_id, b"admitted").await.unwrap();
    let datagram = tokio::time::timeout(WAIT, datagrams.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(datagram, b"admitted");
    assert_eq!(strict.connected(), [acceptor_id]);
    serving.abort();
    strict.close().await;
    acceptor.close().await;
}
