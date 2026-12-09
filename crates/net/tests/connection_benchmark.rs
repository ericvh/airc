//! Release benchmark of connection setup on the loopback interface: the
//! time from the first send to a new endpoint until the datagram arrives,
//! with `airc/1` and with `airc/2` peer authentication. Prints one line per
//! mode with the median and 90th percentile in milliseconds.

use std::time::{Duration, Instant};

use airc_crypto::suites::Hybrid;
use airc_crypto::{SeededEntropy, Suite};
use airc_net::iroh::Transport;
use airc_net::{Config, PeerAddr, Relays};

const WAIT: Duration = Duration::from_secs(30);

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
