//! Compares the old broadcast-and-scan path with indexed, identity-specific waits.

use std::hint::black_box;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airc_crypto::{PublicKey, Registry, SeededEntropy, suites::Classic};
use airc_net::PeerId;
use airc_node::{Node, Result};
use airc_proto::{ChannelId, Content, IdemKey, TransportKind};
use tokio::sync::{Barrier, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

use super::Watches;

const BACKLOG: u64 = 10_000;
const PUBLICATIONS: u64 = 100;
const QUERY_SAMPLES: u32 = 5;

#[derive(Clone, Copy)]
enum Mode {
    Broadcast,
    Indexed,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Broadcast => "broadcast",
            Self::Indexed => "indexed",
        }
    }
}

struct Replica {
    node: Node,
    reader: PublicKey,
    channel: ChannelId,
}

impl Replica {
    fn with_backlog(messages: u64) -> Self {
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let mut entropy = SeededEntropy::new(b"waiting benchmark");
        let (signing, _) = suite.sig_keygen(&mut entropy).unwrap();
        let (encryption, _) = suite.kem_keygen(&mut entropy).unwrap();
        let mut node = Node::new(
            registry,
            PeerId(b"bench".to_vec()),
            TransportKind::InMemory,
            Box::new(entropy),
        );
        let reader = node.add_identity(signing, encryption, &[], 1).unwrap();
        let channel = node
            .create_channel(&reader, "waiting benchmark", &[], retry(0), 1)
            .unwrap();
        let mut replica = Self {
            node,
            reader,
            channel,
        };
        for number in 1..=messages {
            replica.author(number).unwrap();
        }
        replica.node.prepare_addressing();
        replica
    }

    fn author(&mut self, number: u64) -> Result<()> {
        self.node.send(
            &self.reader,
            &self.channel,
            Content::text("unaddressed"),
            None,
            retry(number),
            1 + number,
        )?;
        self.node.take_stored();
        self.node.take_readable_streams();
        Ok(())
    }

    fn query(&mut self, mode: Mode, mut after: u64) -> u64 {
        match mode {
            Mode::Indexed => {
                assert!(
                    self.node
                        .read_addressed(&self.reader, &self.channel, after, 100)
                        .unwrap()
                        .is_empty()
                );
                after
            }
            Mode::Broadcast => loop {
                let items = self
                    .node
                    .read(&self.reader, &self.channel, after, 256)
                    .unwrap();
                assert!(items.iter().all(|item| !item.addressed));
                if let Some(last) = items.last() {
                    after = last.position;
                }
                if items.len() < 256 {
                    return after;
                }
            },
        }
    }
}

fn retry(number: u64) -> IdemKey {
    let mut key = [0; 16];
    key[..8].copy_from_slice(&number.to_le_bytes());
    IdemKey(key)
}

async fn publish(replica: Replica, waiters: usize, mode: Mode) {
    let reader = replica.reader.clone();
    let core = Arc::new(Mutex::new(replica));
    let ready = Arc::new(Barrier::new(waiters + 1));
    let (wide, _) = watch::channel(0u64);
    let mut addresses = Watches::default();
    let mut tasks = JoinSet::new();
    for _ in 0..waiters {
        let mut changes = match mode {
            Mode::Broadcast => wide.subscribe(),
            Mode::Indexed => addresses.subscribe(reader.clone()),
        };
        let core = Arc::clone(&core);
        let ready = Arc::clone(&ready);
        tasks.spawn(async move {
            let mut after = core.lock().unwrap().query(mode, 0);
            ready.wait().await;
            let mut wakes = 0;
            while changes.changed().await.is_ok() {
                after = core.lock().unwrap().query(mode, after);
                wakes += 1;
            }
            wakes
        });
    }
    ready.wait().await;
    let mut lock_wait = Duration::ZERO;
    for number in 1..=PUBLICATIONS {
        let changed = {
            let request = Instant::now();
            let mut replica = core.lock().unwrap();
            lock_wait += request.elapsed();
            replica.author(BACKLOG + number).unwrap();
            replica.node.take_addressed_changes()
        };
        match mode {
            Mode::Broadcast => wide.send_modify(|revision| *revision += 1),
            Mode::Indexed => addresses.publish(changed),
        }
        // Pace publications so the subscribers normally observe each revision.
        sleep(Duration::from_millis(1)).await;
    }
    sleep(Duration::from_millis(20)).await;
    drop(wide);
    drop(addresses);
    let mut wakes = 0;
    while let Some(result) = tasks.join_next().await {
        wakes += result.unwrap();
    }
    if matches!(mode, Mode::Indexed) {
        assert_eq!(wakes, 0);
    }
    println!(
        "mode={} waiters={waiters} entries={PUBLICATIONS} wakes_per_entry={:.3} ingest_lock_us={:.3}",
        mode.label(),
        wakes as f64 / PUBLICATIONS as f64,
        lock_wait.as_secs_f64() * 1_000_000.0 / PUBLICATIONS as f64
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release benchmark of waiting with unrelated traffic and unread history"]
async fn benchmark_addressed_waits() {
    for count in [0, BACKLOG] {
        let mut replica = Replica::with_backlog(count);
        for mode in [Mode::Broadcast, Mode::Indexed] {
            let start = Instant::now();
            for _ in 0..QUERY_SAMPLES {
                black_box(replica.query(mode, 0));
            }
            println!(
                "mode={} unread_messages={count} query_us={:.3}",
                mode.label(),
                start.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(QUERY_SAMPLES)
            );
        }
    }
    for waiters in [1, 8, 64] {
        for mode in [Mode::Broadcast, Mode::Indexed] {
            publish(Replica::with_backlog(BACKLOG), waiters, mode).await;
        }
    }
}
