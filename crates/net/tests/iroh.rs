//! Datagrams between iroh endpoints on the loopback interface.

use std::time::Duration;

use airc_net::PeerId;
use airc_net::iroh::testing::Relay;
use airc_net::iroh::{Config, Error, MAX_DATAGRAM_BYTES, Relays, Transport};

const WAIT: Duration = Duration::from_secs(30);

async fn endpoint(relays: Relays, direct: bool) -> Transport {
    let transport = Transport::bind(Config {
        relays,
        direct,
        insecure_relay_certificates: true,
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
    a.add_peer(&b.addr()).unwrap();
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
    a.add_peer(&b.addr()).unwrap();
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
            ..Config::default()
        })
    };
    let b = bind().await.unwrap();
    let id = b.peer_id();
    a.add_peer(&b.addr()).unwrap();
    a.send(&id, b"one").await.unwrap();
    assert_eq!(next(&b).await.1, b"one");
    b.close().await;
    drop(b);

    let b = bind().await.unwrap();
    assert_eq!(b.peer_id(), id);
    a.add_peer(&b.addr()).unwrap();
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
