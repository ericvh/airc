//! Release benchmarks of local API requests on loopback daemons: reading
//! pages of edited and retracted messages, and `peer_list` with named
//! peers, unconnected peers, and many channels. Each prints one line per
//! request with the mean, median, and 99th percentile in microseconds.
//! `benchmark_busy_ingress` measures a member's delivery and local
//! requests while other endpoints send input that costs verification.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use airc_api::{api::Request, client, text};
use airc_daemon::{Options, state::Keys};
use airc_net::{PeerAddr, PeerId};
use airc_state::Paths;
use common::{Daemon, directory};
use serde_json::{Value, json};
use tokio::time;

const DEADLINE: Duration = Duration::from_secs(60);

fn count(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// Whether the switch `name` is on: unset or anything but `0`.
fn switch(name: &str) -> bool {
    std::env::var(name).map_or(true, |value| value != "0")
}

impl Daemon {
    /// Creates keys at `paths` and starts a daemon there.
    async fn create(paths: &Paths, advertise_name: bool) -> Self {
        Keys::create(paths, None).unwrap();
        Self::start_with(Options {
            advertise_name,
            ..common::options(paths)
        })
        .await
    }

    async fn try_call(&self, request: Value) -> Result<Value, client::Error> {
        let request: Request = serde_json::from_value(request).unwrap();
        client::call(&self.paths, &request).await
    }

    async fn call(&self, request: Value) -> Value {
        self.try_call(request).await.unwrap()
    }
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
    let edits = switch("AIRC_BENCH_EDITS");
    let samples = count("AIRC_BENCH_SAMPLES", 300);
    let root = directory("airc-bench-");
    let daemon = Daemon::create(&Paths::at(root.path().join("reader")), false).await;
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
    let root = directory("airc-bench-");
    let advertise = switch("AIRC_BENCH_ADVERTISE");
    let hub = Daemon::create(&Paths::at(root.path().join("hub")), advertise).await;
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
        let daemon = Daemon::create(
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
            .is_ok()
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

/// A datagram of eight envelopes signed with the hybrid suite for a
/// channel the receiver does not track: each costs eight signature
/// verifications before the node drops it.
fn flood_datagram(seed: &[u8]) -> Vec<u8> {
    use airc_crypto::{Registry, SeededEntropy, Suite, suites::Hybrid};
    use airc_proto::{Body, Chain, ChannelId, Envelope, MsgId, Sealed, Wire};
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(seed);
    let (secret, author) = Hybrid.sig_keygen(&mut entropy).unwrap();
    let channel = ChannelId::Group(Hybrid.hash(&[seed]));
    let body = Body::Sealed(Sealed {
        chain: Chain::Content,
        epoch: MsgId(Hybrid.hash(&[b"epoch", seed])),
        ciphertext: vec![0; 272],
    });
    let envelope = Envelope {
        auth: vec![MsgId(Hybrid.hash(&[b"membership", seed]))],
        ..Envelope::new(channel, author, 0, None, body)
    };
    let signed = envelope.seal(&secret, &registry).unwrap();
    Wire::Envelopes(vec![signed; airc_proto::limits::MAX_BATCH])
        .to_bytes()
        .unwrap()
}

/// An endpoint that sends one datagram to a peer from several concurrent
/// senders until dropped.
struct Flooder {
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Flooder {
    async fn start(to: &PeerAddr, datagram: Arc<Vec<u8>>, streams: usize) -> Self {
        use airc_net::{Config, Relays, iroh::Transport};
        let transport = Arc::new(
            Transport::bind(Config {
                relays: Relays::Disabled,
                loopback: true,
                ..Config::default()
            })
            .await
            .unwrap(),
        );
        transport.add_peer(to).unwrap();
        let tasks = (0..streams)
            .map(|_| {
                let transport = Arc::clone(&transport);
                let datagram = Arc::clone(&datagram);
                let peer = to.peer.clone();
                tokio::spawn(async move {
                    loop {
                        if transport.send(&peer, &datagram).await.is_err() {
                            time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                })
            })
            .collect();
        Self { tasks }
    }
}

impl Drop for Flooder {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Median, 99th percentile, and maximum of `times`, in milliseconds.
fn percentiles(times: &mut [Duration]) -> (f64, f64, f64) {
    times.sort();
    let millis = |duration: Duration| duration.as_secs_f64() * 1_000.0;
    (
        millis(times[times.len() / 2]),
        millis(times[times.len() * 99 / 100]),
        millis(times[times.len() - 1]),
    )
}

/// Sends `messages` messages from `member`, one at a time, and measures how
/// long each takes to be readable at `hub`; then measures `samples` local
/// requests at `hub`, alternately `status` and a page of 20 messages.
async fn sync_and_requests(
    phase: &str,
    hub: &Daemon,
    member: &Daemon,
    channel: &str,
    messages: usize,
    samples: usize,
) {
    let mut delivery = Vec::with_capacity(messages);
    let mut after = 0;
    for number in 0..messages {
        let text = format!("{phase} probe {number}");
        let start = Instant::now();
        member
            .call(json!({ "op": "message_send", "channel": channel, "text": text }))
            .await;
        time::timeout(DEADLINE, async {
            loop {
                let page = hub
                    .call(json!({
                        "op": "message_read",
                        "channel": channel,
                        "after": after,
                        "wait_ms": 10_000,
                    }))
                    .await;
                for item in page["items"].as_array().unwrap() {
                    after = after.max(item["position"].as_u64().unwrap());
                    if item["text"] == text.as_str() {
                        return;
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{phase}: message {number} did not arrive"));
        delivery.push(start.elapsed());
    }
    let status: Request = serde_json::from_value(json!({ "op": "status" })).unwrap();
    let read: Request = serde_json::from_value(
        json!({ "op": "message_read", "channel": channel, "after": 0, "limit": 20 }),
    )
    .unwrap();
    let mut requests = Vec::with_capacity(samples);
    for number in 0..samples {
        let request = if number % 2 == 0 { &status } else { &read };
        let start = Instant::now();
        client::call(&hub.paths, request).await.unwrap();
        requests.push(start.elapsed());
        time::sleep(Duration::from_millis(5)).await;
    }
    let (p50, p99, max) = percentiles(&mut delivery);
    println!(
        "phase={phase} measure=delivery samples={messages} p50_ms={p50:.1} p99_ms={p99:.1} max_ms={max:.1}"
    );
    let (p50, p99, max) = percentiles(&mut requests);
    println!(
        "phase={phase} measure=local_request samples={samples} p50_ms={p50:.2} p99_ms={p99:.2} max_ms={max:.2}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release benchmark of sync and local requests while other connections are busy"]
async fn benchmark_busy_ingress() {
    let flooders = count("AIRC_BENCH_FLOODERS", 32);
    let streams = count("AIRC_BENCH_FLOOD_STREAMS", 4);
    let messages = count("AIRC_BENCH_MESSAGES", 40);
    let samples = count("AIRC_BENCH_SAMPLES", 200);
    let root = directory("airc-bench-");
    let hub = Daemon::create(&Paths::at(root.path().join("hub")), false).await;
    let member = Daemon::create(&Paths::at(root.path().join("member")), false).await;
    let channel = hub
        .call(json!({ "op": "channel_create", "name": "busy" }))
        .await["channel"]
        .as_str()
        .unwrap()
        .to_owned();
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
    member
        .call(json!({ "op": "channel_join", "channel": invitation["invite"] }))
        .await;
    if switch("AIRC_BENCH_ADD_MEMBER") {
        let member_addr = member.call(json!({ "op": "status" })).await["addr"].clone();
        hub.call(json!({ "op": "peer_add", "addr": member_addr }))
            .await;
    }
    time::timeout(DEADLINE, async {
        while member
            .try_call(json!({ "op": "message_send", "channel": channel, "text": "admitted" }))
            .await
            .is_err()
        {
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the member was not admitted");
    sync_and_requests("idle", &hub, &member, &channel, messages, samples).await;

    let hub_addr = hub.call(json!({ "op": "status" })).await["addr"]
        .as_str()
        .and_then(text::parse_peer_addr)
        .unwrap();
    let mut flood = Vec::with_capacity(flooders);
    for number in 0..flooders {
        let datagram = Arc::new(flood_datagram(format!("flooder {number}").as_bytes()));
        flood.push(Flooder::start(&hub_addr, datagram, streams).await);
    }
    time::sleep(Duration::from_secs(3)).await;
    let before = cpu_seconds();
    let started = Instant::now();
    sync_and_requests("busy", &hub, &member, &channel, messages, samples).await;
    println!(
        "flooders={flooders} streams={streams} datagram_bytes={} process_cpu_percent={:.0}",
        flood_datagram(b"size").len(),
        (cpu_seconds() - before) * 100.0 / started.elapsed().as_secs_f64()
    );
    drop(flood);
}
