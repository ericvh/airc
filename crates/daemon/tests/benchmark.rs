//! Release benchmarks of local API requests on loopback daemons: reading
//! pages of edited and retracted messages, and `peer_list` with named
//! peers, unconnected peers, and many channels. Each prints one line per
//! request with the mean, median, and 99th percentile in microseconds.

use std::time::{Duration, Instant};

use airc_api::{api::Request, client, text};
use airc_daemon::{Options, run, state::Keys};
use airc_net::{PeerAddr, PeerId, Relays};
use airc_state::Paths;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle, time};

const DEADLINE: Duration = Duration::from_secs(60);

fn count(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

struct Daemon {
    task: JoinHandle<Result<airc_daemon::Ended, airc_daemon::Error>>,
    paths: Paths,
}

impl Daemon {
    async fn start(paths: &Paths, advertise_name: bool) -> Self {
        Keys::create(paths, None).unwrap();
        let options = Options {
            paths: paths.clone(),
            relays: Relays::Disabled,
            direct: true,
            require_hybrid: false,
            require_peer_auth: false,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
            passphrase: None,
            loopback: true,
            advertise_name,
            program_check: None,
        };
        let (ready, started) = oneshot::channel();
        let task = tokio::spawn(run(options, move || {
            let _ = ready.send(());
        }));
        time::timeout(DEADLINE, started).await.unwrap().unwrap();
        Self {
            task,
            paths: paths.clone(),
        }
    }

    async fn call(&self, request: Value) -> Value {
        let request: Request = serde_json::from_value(request).unwrap();
        client::call(&self.paths, &request).await.unwrap()
    }

    async fn try_call(&self, request: Value) -> Option<Value> {
        let request: Request = serde_json::from_value(request).unwrap();
        client::call(&self.paths, &request).await.ok()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn directory() -> TempDir {
    tempfile::Builder::new()
        .prefix("airc-bench-")
        .tempdir_in("/tmp")
        .unwrap()
}

/// Runs `request` `samples` times and prints its latency.
async fn measure(daemon: &Daemon, label: &str, samples: usize, request: Value) -> Value {
    let request: Request = serde_json::from_value(request).unwrap();
    let mut last = client::call(&daemon.paths, &request).await.unwrap();
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = Instant::now();
        last = client::call(&daemon.paths, &request).await.unwrap();
        times.push(start.elapsed());
    }
    times.sort();
    let mean = times.iter().sum::<Duration>() / samples as u32;
    let micros = |duration: Duration| duration.as_secs_f64() * 1_000_000.0;
    println!(
        "request={label} samples={samples} mean_us={:.0} p50_us={:.0} p99_us={:.0}",
        micros(mean),
        micros(times[samples / 2]),
        micros(times[samples * 99 / 100]),
    );
    last
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release benchmark of reading edited and retracted messages"]
async fn benchmark_reads() {
    let messages = count("AIRC_BENCH_MESSAGES", 800);
    let edits = std::env::var("AIRC_BENCH_EDITS").map_or(true, |value| value != "0");
    let samples = count("AIRC_BENCH_SAMPLES", 300);
    let root = directory();
    let daemon = Daemon::start(&Paths::at(root.path().join("reader")), false).await;
    let channel = daemon
        .call(json!({ "op": "channel_create", "name": "reads" }))
        .await["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut ids = Vec::with_capacity(messages);
    for number in 0..messages {
        let written = daemon
            .call(json!({
                "op": "message_send",
                "channel": channel,
                "text": format!("message {number} with a few words of ordinary length"),
            }))
            .await;
        ids.push(written["id"].as_str().unwrap().to_owned());
    }
    if edits {
        // A quarter edited, an eighth retracted.
        for (number, id) in ids.iter().enumerate() {
            if number % 4 == 1 {
                daemon
                    .call(json!({
                        "op": "message_edit",
                        "channel": channel,
                        "message": id,
                        "text": format!("message {number}, edited"),
                    }))
                    .await;
            }
            if number % 8 == 3 {
                daemon
                    .call(json!({ "op": "message_retract", "channel": channel, "message": id }))
                    .await;
            }
        }
    }
    println!("messages={messages} edits={edits}");
    measure(
        &daemon,
        "message_read_first_80",
        samples,
        json!({ "op": "message_read", "channel": channel, "after": 0, "limit": 80 }),
    )
    .await;
    measure(
        &daemon,
        "message_read_last_80",
        samples,
        json!({
            "op": "message_read",
            "channel": channel,
            "after": messages.saturating_sub(80),
            "limit": 80,
        }),
    )
    .await;
    measure(
        &daemon,
        "message_history_80",
        samples,
        json!({ "op": "message_history", "channel": channel, "limit": 80 }),
    )
    .await;
    measure(
        &daemon,
        "message_timeline_80",
        samples,
        json!({ "op": "message_timeline", "channel": channel, "limit": 80 }),
    )
    .await;
    if edits {
        measure(
            &daemon,
            "message_revisions",
            samples,
            json!({ "op": "message_revisions", "channel": channel, "message": ids[1] }),
        )
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release benchmark of peer_list with named peers and many channels"]
async fn benchmark_peer_list() {
    let channels = count("AIRC_BENCH_CHANNELS", 40);
    let named = count("AIRC_BENCH_NAMED_PEERS", 8);
    let unconnected = count("AIRC_BENCH_UNCONNECTED_PEERS", 200);
    let traffic = count("AIRC_BENCH_MESSAGES", 50);
    let samples = count("AIRC_BENCH_SAMPLES", 200);
    let root = directory();
    let advertise = std::env::var("AIRC_BENCH_ADVERTISE").map_or(true, |value| value != "0");
    let hub = Daemon::start(&Paths::at(root.path().join("hub")), advertise).await;
    hub.call(json!({ "op": "profile_set", "display_name": "hub" }))
        .await;
    let mut tokens = Vec::with_capacity(channels);
    for number in 0..channels {
        let channel = hub
            .call(json!({ "op": "channel_create", "name": format!("channel {number}") }))
            .await["channel"]
            .as_str()
            .unwrap()
            .to_owned();
        tokens.push(channel);
    }
    let mut peers = Vec::with_capacity(named);
    for number in 0..named {
        let daemon = Daemon::start(
            &Paths::at(root.path().join(format!("peer{number}"))),
            advertise,
        )
        .await;
        daemon
            .call(json!({ "op": "profile_set", "display_name": format!("peer {number}") }))
            .await;
        // Each named peer joins two channels and writes in them, so its
        // card is found among the hub's messages.
        for channel in [&tokens[number % channels], &tokens[(number + 1) % channels]] {
            let invitation = hub
                .call(json!({
                    "op": "channel_invite",
                    "channel": channel,
                    "role": "writer",
                    "history": "full",
                    "ttl_ms": 3_600_000,
                    "uses": 1,
                }))
                .await;
            let token = invitation["invite"].as_str().unwrap().to_owned();
            daemon
                .call(json!({ "op": "channel_join", "channel": token }))
                .await;
        }
        peers.push(daemon);
    }
    // Traffic from the hub in every channel.
    for channel in &tokens {
        for number in 0..traffic {
            hub.call(json!({ "op": "message_send", "channel": channel, "text": format!("note {number}") }))
                .await;
        }
    }
    let mut added = 0;
    let mut seed = 0u64;
    while added < unconnected {
        seed += 1;
        let bytes: Vec<u8> = (0..32u64)
            .map(|index| {
                (seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(index.wrapping_mul(1442695040888963407))
                    >> 24) as u8
            })
            .collect();
        let addr = PeerAddr {
            peer: PeerId(bytes),
            relays: Vec::new(),
            direct: vec!["127.0.0.1:9".parse().unwrap()],
        };
        if hub
            .try_call(json!({ "op": "peer_add", "addr": text::peer_addr(&addr) }))
            .await
            .is_some()
        {
            added += 1;
        }
    }
    // Wait for the named peers' names.
    time::timeout(DEADLINE, async {
        loop {
            let list = hub.call(json!({ "op": "peer_list" })).await;
            let named_now = list["peers"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|peer| peer["name"].is_string())
                .count();
            if named_now >= named {
                break;
            }
            if std::env::var("AIRC_BENCH_DEBUG").is_ok() {
                println!("{list}");
            }
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("named peers were not named"));
    let list = measure(&hub, "peer_list", samples, json!({ "op": "peer_list" })).await;
    let peers_listed = list["peers"].as_array().unwrap();
    let cards = peers_listed
        .iter()
        .filter(|peer| peer["name_source"] == "card")
        .count();
    println!(
        "channels={channels} named={named} unconnected={unconnected} listed={} named_by_card={cards}",
        peers_listed.len()
    );
    let idle = count("AIRC_BENCH_IDLE_SECONDS", 0);
    if idle > 0 {
        let before = cpu_seconds();
        time::sleep(Duration::from_secs(idle as u64)).await;
        println!(
            "idle_seconds={idle} daemons={} process_cpu_percent={:.2}",
            named + 1,
            (cpu_seconds() - before) * 100.0 / idle as f64
        );
    }
    drop(peers);
}

/// User and system time of this process, from `ps`.
fn cpu_seconds() -> f64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.trim().split(':').fold(0.0, |total, part| {
        total * 60.0 + part.parse::<f64>().unwrap()
    })
}
