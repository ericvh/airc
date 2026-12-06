//! Datagrams between iroh endpoints on the loopback interface.

use std::time::Duration;

use airc_net::PeerId;
use airc_net::iroh::testing::Relay;
use airc_net::iroh::{Config, Error, Limits, MAX_DATAGRAM_BYTES, PeerAddr, Relays, Transport};

const WAIT: Duration = Duration::from_secs(30);

async fn endpoint(relays: Relays, direct: bool) -> Transport {
    let transport = Transport::bind(Config {
        relays,
        direct,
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
    let a = endpoint(relays.clone(), false).await;
    let b = endpoint(relays, false).await;
    assert!(a.addr().direct.is_empty());
    assert_eq!(a.addr().relays.len(), 1);

    // Only A is told where B is. B answers on the connection A opened.
    a.add_peer(&local(&b)).unwrap();
    a.send(&b.peer_id(), b"ping").await.unwrap();
    assert_eq!(next(&b).await, (a.peer_id(), b"ping".to_vec()));
    b.send(&a.peer_id(), b"pong").await.unwrap();
    assert_eq!(next(&a).await, (b.peer_id(), b"pong".to_vec()));
    assert_eq!(a.connected(), [b.peer_id()]);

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
