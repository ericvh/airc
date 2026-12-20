//! Release benchmarks for connection setup and established peer traffic
//! on the loopback interface.

mod common;

use std::time::{Duration, Instant};

use airc_crypto::suites::Hybrid;
use airc_crypto::{SeededEntropy, Suite};
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use common::{WAIT, local};

#[derive(Clone, Copy)]
enum Mode {
    /// `airc/1` only, as earlier builds offer.
    V1,
    /// `airc/2` with peer authentication keys and no pins.
    Unpinned,
    /// `airc/2` with peer authentication required and both keys pinned.
    Pinned,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::V1 => "airc/1",
            Self::Unpinned => "airc/2-unpinned",
            Self::Pinned => "airc/2-pinned-required",
        }
    }
}

async fn bind(mode: Mode, seed: u64) -> Transport {
    let peer_auth = match mode {
        Mode::V1 => None,
        Mode::Unpinned | Mode::Pinned => {
            let (secret, _) = Hybrid
                .sig_keygen(&mut SeededEntropy::new(&seed.to_le_bytes()))
                .unwrap();
            Some(secret)
        }
    };
    Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        v1_only: matches!(mode, Mode::V1),
        require_peer_auth: matches!(mode, Mode::Pinned),
        peer_auth,
        ..Config::default()
    })
    .await
    .unwrap()
}

async fn receive(transport: &Transport) {
    tokio::time::timeout(WAIT, transport.recv())
        .await
        .expect("a datagram arrives")
        .expect("transport is open");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "release benchmark of connection setup"]
async fn benchmark_connection_setup() {
    let runs: usize = std::env::var("AIRC_BENCH_RUNS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(40);
    let modes = [Mode::V1, Mode::Unpinned, Mode::Pinned];
    let mut first = vec![Vec::with_capacity(runs); modes.len()];
    let mut later = vec![Vec::with_capacity(runs); modes.len()];
    // Modes alternate within each round so that drift affects all alike.
    for run in 0..runs {
        for (index, mode) in modes.iter().enumerate() {
            let seed = (run * modes.len() + index) as u64 * 2;
            let a = bind(*mode, seed).await;
            let b = bind(*mode, seed + 1).await;
            if matches!(mode, Mode::Pinned) {
                a.set_pins([(b.peer_id(), b.peer_auth_key())]);
                b.set_pins([(a.peer_id(), a.peer_auth_key())]);
            }
            a.add_peer(&local(&b)).unwrap();
            let start = Instant::now();
            a.send(&b.peer_id(), b"first").await.unwrap();
            receive(&b).await;
            first[index].push(start.elapsed());
            let start = Instant::now();
            a.send(&b.peer_id(), b"later").await.unwrap();
            receive(&b).await;
            later[index].push(start.elapsed());
            a.close().await;
            b.close().await;
        }
    }
    let millis = |duration: Duration| duration.as_secs_f64() * 1000.0;
    // The signature work of one exchange: each end signs once and verifies
    // once.
    let (secret, public) = Hybrid
        .sig_keygen(&mut SeededEntropy::new(b"proof"))
        .unwrap();
    let message = [7u8; 64];
    let (mut signing, mut verifying) = (Duration::ZERO, Duration::ZERO);
    for _ in 0..runs {
        let start = Instant::now();
        let signature = Hybrid.sign(&secret, &message).unwrap();
        signing += start.elapsed();
        let start = Instant::now();
        Hybrid.verify(&public, &message, &signature).unwrap();
        verifying += start.elapsed();
    }
    println!(
        "suite=0x0003 sign_ms={:.3} verify_ms={:.3}",
        millis(signing) / runs as f64,
        millis(verifying) / runs as f64
    );
    for (index, mode) in modes.iter().enumerate() {
        first[index].sort();
        later[index].sort();
        println!(
            "mode={} runs={runs} first_p50_ms={:.2} first_p90_ms={:.2} later_p50_ms={:.3}",
            mode.label(),
            millis(first[index][runs / 2]),
            millis(first[index][runs * 9 / 10]),
            millis(later[index][runs / 2]),
        );
    }
}

/// Measures connected peers after setup. The phase markers let an external
/// sampler read process counters without instrumenting the transport.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "release benchmark of established connections"]
async fn benchmark_connected_transport() {
    let count = 16;
    let hub = bind(Mode::Unpinned, 0).await;
    let mut peers = Vec::new();
    for seed in 1..=count {
        let peer = bind(Mode::Unpinned, seed).await;
        let addr = local(&peer);
        hub.add_peer(&addr).unwrap();
        hub.send(&addr.peer, b"ready").await.unwrap();
        receive(&peer).await;
        peers.push((addr.peer, peer));
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(hub.proven_peer_keys().len(), peers.len());
    let seconds: u64 = std::env::var("AIRC_BENCH_IDLE_SECONDS").map_or(12, |s| s.parse().unwrap());
    println!("phase=idle peers={count}");
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    assert_eq!(hub.connected().len(), peers.len());

    // Model periodic traffic separately from QUIC keep-alives. Both ends
    // send one small frame per round, with no node or journal work.
    println!("phase=periodic");
    let start = tokio::time::Instant::now();
    let hub_id = hub.peer_id();
    for second in (0..seconds).step_by(6) {
        tokio::time::sleep_until(start + Duration::from_secs(second)).await;
        for (id, peer) in &peers {
            hub.send(id, &[1; 512]).await.unwrap();
            receive(peer).await;
            peer.send(&hub_id, &[2; 512]).await.unwrap();
            receive(&hub).await;
        }
    }
    tokio::time::sleep_until(start + Duration::from_secs(seconds)).await;

    // A counter reader can acknowledge each boundary on stdin. Keep
    // sampler startup and the wait for acknowledgement out of latency.
    let wait = std::env::var_os("AIRC_BENCH_WAIT").is_some();
    let boundary = |phase: &str| {
        println!("phase={phase}");
        if wait {
            assert!(std::io::stdin().read_line(&mut String::new()).unwrap() > 0);
        }
    };
    boundary("state");
    let start = Instant::now();
    let rounds = 5000;
    for _ in 0..rounds {
        for (id, _) in &peers {
            let (connection, contact) = hub.peer_state(id);
            assert!(connection.unwrap().peer_auth.is_some());
            assert!(contact.connected_ms.is_some());
        }
    }
    println!(
        "state_calls={} elapsed_us={}",
        rounds * count,
        start.elapsed().as_micros()
    );

    let payload = [42; 512];
    let mut latency = Vec::with_capacity(8192);
    boundary("delivery");
    let start = Instant::now();
    tokio::time::timeout(WAIT, async {
        for (id, peer) in peers.iter().cycle().take(8192) {
            let sent = Instant::now();
            hub.send(id, &payload).await.unwrap();
            let (frame, key) = peer.recv_with_peer_key().await.unwrap();
            assert_eq!(frame.bytes.as_ref(), payload);
            assert!(key.is_some());
            peer.charge(&frame.from, Duration::from_micros(10));
            latency.push(sent.elapsed());
        }
    })
    .await
    .expect("all datagrams arrive");
    let elapsed = start.elapsed();
    boundary("done");
    latency.sort_unstable();
    println!(
        "datagrams={} elapsed_us={} p50_ns={} p99_ns={}",
        latency.len(),
        elapsed.as_micros(),
        latency[latency.len() / 2].as_nanos(),
        latency[latency.len() * 99 / 100].as_nanos(),
    );
    hub.close().await;
    for (_, peer) in peers {
        peer.close().await;
    }
}

/// Model one cached hybrid binding reused for four sync pages, then measure
/// delivery separately so that QUIC scheduling cannot hide encoding costs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "release benchmark of sync encoding and delivery"]
async fn benchmark_sync_buffers() {
    use airc_crypto::Registry;
    use airc_net::{Datagram, DatagramPermit};
    use airc_proto::{Signed, TransportBinding, TransportKind, Wire};

    let hub = bind(Mode::Unpinned, 101).await;
    let peer = bind(Mode::Unpinned, 102).await;
    let to = local(&peer);
    hub.add_peer(&to).unwrap();
    hub.send(&to.peer, b"ready").await.unwrap();
    receive(&peer).await;
    let (secret, identity) = Hybrid
        .sig_keygen(&mut SeededEntropy::new(b"sync buffers"))
        .unwrap();
    let binding = TransportBinding {
        identity,
        transport: TransportKind::Iroh,
        node_id: vec![1; 32],
        not_after_ms: 1_800_000_000_000,
    };
    let cached = Signed::seal(&binding, &secret, &Registry::default()).unwrap();
    let encode = || {
        let bindings = [cached.clone()];
        std::array::from_fn::<_, 4, _>(|index| {
            Wire::Sync {
                bindings: bindings.to_vec(),
                summaries: Vec::new(),
                reply: index != 0,
            }
            .to_bytes()
            .unwrap()
        })
    };
    let [payload, ..] = encode();
    let boundary = |phase: &str| {
        println!("phase={phase}");
        if std::env::var_os("AIRC_BENCH_WAIT").is_some() {
            assert!(std::io::stdin().read_line(&mut String::new()).unwrap() > 0);
        }
    };
    let permit = DatagramPermit::default();
    boundary("encode");
    for _ in 0..50_000 {
        std::hint::black_box(encode());
    }
    for (phase, bytes) in [("small", vec![42; 512]), ("hybrid", payload)] {
        let frame = Datagram {
            from: hub.peer_id(),
            to: to.peer.clone(),
            bytes: bytes.into(),
        };
        println!("bytes={}", frame.bytes.len());
        boundary(phase);
        for _ in 0..4096 {
            hub.send_datagram(&frame, None, &permit).await.unwrap();
            let received = peer.recv().await.unwrap();
            assert_eq!(received.bytes, frame.bytes);
        }
    }
    boundary("done");
    hub.close().await;
    peer.close().await;
}
