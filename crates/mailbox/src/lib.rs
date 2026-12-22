//! Headless store-and-forward peer for signed channel ciphertext.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_net::Datagram;
use airc_net::iroh::Transport;
use airc_net::{Config, PeerAddr, PeerId, Relays};
use airc_node::{Node, OutboundDatagram};
use airc_proto::{Body, ChannelId, Envelope, Signed, TransportKind, Wire};
use airc_runtime::Journal;
use airc_runtime::driver::{self, PeerOutbox, now_ms as now};
use airc_state::{self as state, Paths};

mod credentials;
mod metrics;
mod push;
mod storage;

pub use storage::DEFAULT_MAX_STORAGE;

const MAX_SENDS: usize = 64;
/// Ticks of two seconds between sync rounds while new entries are refused:
/// peers would answer a round with entries the mailbox does not store.
const STALLED_SYNC_EVERY: u32 = 15;

/// How to start a mailbox process.
pub struct Options {
    /// Dedicated state directory.
    pub paths: Paths,
    /// Group channels the mailbox is willing to store.
    pub channels: Vec<ChannelId>,
    /// Peer addresses to dial.
    pub peers: Vec<PeerAddr>,
    /// Configured relays.
    pub relays: Relays,
    /// Whether to use direct QUIC paths.
    pub direct: bool,
    /// Require X25519MLKEM768 on peer QUIC connections.
    pub require_hybrid: bool,
    /// Journal bytes, write-ahead log included, at which new entries are
    /// refused: the storage ceiling. [`DEFAULT_MAX_STORAGE`] by default.
    pub max_storage: u64,
    /// Optional Prometheus listener for process-wide storage gauges.
    pub metrics_listen: Option<SocketAddr>,
    /// Push gateway to ask when a registered device is away. Without one,
    /// push registrations are ignored.
    pub push_gateway: Option<String>,
}

/// What [`run`] reports once the mailbox is ready.
#[derive(Clone, Debug)]
pub struct Ready {
    /// How peers reach the mailbox.
    pub addr: PeerAddr,
    /// The verification key of the mailbox's peer authentication key,
    /// which members pin for the mailbox's endpoint.
    pub peer_auth_key: PublicKey,
}

/// A mailbox state directory as `airc mailbox status` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The endpoint ID.
    pub endpoint: PeerId,
    /// The verification key of the peer authentication key.
    pub peer_auth_key: PublicKey,
    /// Whether a mailbox runs in the directory.
    pub running: bool,
    /// Bytes the journal holds now, with its write-ahead log.
    pub storage_bytes: u64,
    /// The storage ceiling of the running mailbox, or of the last run.
    /// None before the first run of a build that records it.
    pub max_storage_bytes: Option<u64>,
    /// Since when the running mailbox refuses new entries, in Unix
    /// milliseconds. None while it stores them or does not run.
    pub stalled_since_ms: Option<u64>,
}

/// Why a mailbox could not start or keep storing entries.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The mailbox was given invalid settings.
    #[error("{0}")]
    Options(&'static str),
    /// The directory's endpoint key is corrupt or from another version.
    #[error("invalid mailbox endpoint key")]
    EndpointKey,
    /// The directory's peer authentication key is corrupt or from another
    /// version.
    #[error("invalid mailbox peer authentication key")]
    PeerAuthKey,
    /// The directory's status file is corrupt or from another version.
    #[error("invalid mailbox status file")]
    Status,
    /// The journal's push registrations are corrupt.
    #[error("invalid mailbox push registrations")]
    PushRegistrations,
    /// A state or process operation failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The endpoint or its configuration failed.
    #[error(transparent)]
    Transport(#[from] airc_net::iroh::Error),
    /// The journal failed.
    #[error(transparent)]
    State(#[from] state::Error),
    /// The node could not load its replicas.
    #[error(transparent)]
    Node(#[from] airc_node::Error),
    /// Failed to generate a transport secret.
    #[error(transparent)]
    Entropy(#[from] airc_crypto::Error),
}

/// The lock of the directory, or `None` if a mailbox holds it.
fn try_claim(paths: &Paths) -> Result<Option<File>, Error> {
    state::create_state_dir(&paths.dir)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let lock = options.open(paths.dir.join("mailbox.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(None);
    }
    if paths.keys().exists() {
        return Err(Error::Options(
            "mailbox requires a state directory without identity keys",
        ));
    }
    Ok(Some(lock))
}

fn claim_directory(paths: &Paths) -> Result<File, Error> {
    try_claim(paths)?.ok_or(Error::Options("mailbox state directory is already in use"))
}

/// Reports the mailbox of the state directory: its endpoint and peer
/// authentication key, which members pin, whether it runs, and its
/// storage. Unless a mailbox runs there, it creates the state directory and
/// the keys it lacks, as the first `run` would, so the key can be pinned
/// before the mailbox first runs.
pub fn status(paths: &Paths) -> Result<Status, Error> {
    let lock = try_claim(paths)?;
    let running = lock.is_none();
    let create = !running;
    let endpoint_path = paths.dir.join(credentials::ENDPOINT_KEY);
    let peer_auth_path = paths.dir.join(credentials::PEER_AUTH_KEY);
    let missing = Error::Options("the mailbox state directory has no keys yet");
    let endpoint = credentials::endpoint_key(&endpoint_path, create)?.ok_or(missing)?;
    let (_, peer_auth_key) = credentials::peer_auth_key(&peer_auth_path, create)?.ok_or(
        Error::Options("the mailbox state directory has no peer authentication key yet"),
    )?;
    let recorded = storage::Recorded::read(paths)?;
    drop(lock);
    Ok(Status {
        endpoint: airc_net::iroh::endpoint_of(&endpoint),
        peer_auth_key,
        running,
        storage_bytes: storage::used(paths),
        max_storage_bytes: recorded.as_ref().map(|recorded| recorded.max_storage_bytes),
        stalled_since_ms: recorded
            .and_then(|recorded| recorded.stalled_since_ms)
            .filter(|_| running),
    })
}

/// Whether a mailbox at its storage ceiling stores `signed`: an ACL
/// operation, which can change what the mailbox serves, or a retraction,
/// which can shrink the journal. Both are read from fields a keyless peer
/// sees; the node still checks them as always.
fn control_entry(signed: &Signed<Envelope>, registry: &Registry) -> bool {
    signed.peek(registry).is_ok_and(|peeked| {
        let body = &peeked.value().body;
        matches!(body, Body::Acl(_)) || body.retracts().is_some()
    })
}

/// What a mailbox at its storage ceiling hands to the node of `datagram`:
/// all of it unless it carries envelopes, else only its control entries,
/// or nothing.
fn admitted_while_stalled(datagram: Datagram, registry: &Registry) -> Option<Datagram> {
    let Ok(Wire::Envelopes(items)) = Wire::from_bytes(&datagram.bytes) else {
        return Some(datagram);
    };
    let count = items.len();
    let kept: Vec<_> = items
        .into_iter()
        .filter(|signed| control_entry(signed, registry))
        .collect();
    if kept.is_empty() {
        return None;
    }
    if kept.len() == count {
        return Some(datagram);
    }
    let bytes = Wire::Envelopes(kept).to_bytes_as(datagram.bytes[0]).ok()?;
    Some(Datagram {
        bytes: bytes.into(),
        ..datagram
    })
}

/// Runs until SIGINT or SIGTERM. Calls `ready` with the mailbox's address
/// and peer authentication key after loading its journal and binding the
/// endpoint.
///
/// At the storage ceiling the mailbox stores only ACL operations and
/// retractions, keeps serving the entries it holds, and syncs less often;
/// peers keep the refused entries and offer them again. It stores again
/// once the journal holds less than nine tenths of the ceiling, or after a
/// restart with a higher one.
pub async fn run(options: Options, ready: impl FnOnce(Ready)) -> Result<(), Error> {
    if options.channels.iter().any(ChannelId::is_direct)
        || (options.channels.is_empty() && options.peers.is_empty())
    {
        return Err(Error::Options(
            "mailbox needs a group channel or a sponsor peer",
        ));
    }
    if options.max_storage == 0 {
        return Err(Error::Options("the storage ceiling must be above zero"));
    }
    let paths = options.paths;
    let _lock = claim_directory(&paths)?;
    let secret = credentials::endpoint_key(&paths.dir.join(credentials::ENDPOINT_KEY), true)?
        .expect("created");
    let (peer_auth, peer_auth_key) =
        credentials::peer_auth_key(&paths.dir.join(credentials::PEER_AUTH_KEY), true)?
            .expect("created");
    let (mut journal, contents) = Journal::open(&paths)?;
    // A status file of another version stays, and the mailbox does not start.
    storage::Recorded::read(&paths)?;
    let transport = Arc::new(
        Transport::bind(Config {
            secret: Some(secret),
            relays: options.relays,
            direct: options.direct,
            require_hybrid: options.require_hybrid,
            peer_auth: Some(peer_auth),
            ..Config::default()
        })
        .await?,
    );
    for addr in &options.peers {
        transport.add_peer(addr)?;
    }

    let mut node = Node::new_mailbox(
        Registry::default(),
        transport.peer_id(),
        TransportKind::Iroh,
        Box::new(OsEntropy),
    );
    contents.restore(&mut node)?;
    node.set_mailbox_key(peer_auth_key.clone());
    if options.channels.is_empty() {
        node.set_mailbox_seeds(options.peers.iter().map(|addr| addr.peer.clone()).collect());
    } else {
        node.set_mailbox_scope(options.channels.into_iter().collect())?;
    }
    let mut ceiling = storage::Ceiling::new(&paths, options.max_storage)?;
    let mut pusher = options
        .push_gateway
        .as_deref()
        .map(|gateway| push::Pusher::open(gateway, &journal))
        .transpose()?;
    let mut last_commit = None;
    let bytes = ceiling.check(&paths, now())?;
    let exporter = if let Some(address) = options.metrics_listen {
        Some(
            metrics::Exporter::bind(address, ceiling.snapshot(bytes, last_commit))
                .await
                .map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("could not listen for mailbox metrics on {address}: {error}"),
                    )
                })?,
        )
    } else {
        None
    };
    let _ = tokio::time::timeout(driver::ONLINE_WAIT, transport.online()).await;
    ready(Ready {
        addr: transport.addr(),
        peer_auth_key,
    });

    let registry = Registry::default();
    let dial: BTreeSet<_> = options.peers.into_iter().map(|addr| addr.peer).collect();
    let mut ticks = tokio::time::interval(Duration::from_secs(2));
    let mut tick = 0u32;
    let mut releases = tokio::time::interval(Duration::from_secs(6));
    let shutdown = airc_runtime::shutdown_signal()?;
    tokio::pin!(shutdown);
    // Peers share the sends in turn, so one member's catch-up cannot hold
    // the others back (ADR 0086).
    let mut outbox = PeerOutbox::new(MAX_SENDS, driver::BYTES_PER_PEER);
    let completions = outbox.completions();
    let send = |outbound: OutboundDatagram| {
        let transport = Arc::clone(&transport);
        async move {
            let _ = transport
                .send_datagram(
                    &outbound.datagram,
                    outbound.required_proof,
                    outbound.permit(),
                )
                .await;
        }
    };
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                let now = now();
                tick = tick.wrapping_add(1);
                let bytes = ceiling.check(&paths, now)?;
                if let Some(exporter) = &exporter {
                    exporter.update(ceiling.snapshot(bytes, last_commit));
                }
                node.expire_version_observations(now);
                node.set_mailbox_peer_keys(transport.proven_peer_keys());
                if !ceiling.stalled() || tick.is_multiple_of(STALLED_SYNC_EVERY) {
                    let mut peers = dial.clone();
                    peers.extend(transport.connected());
                    for peer in peers {
                        node.sync(&peer, now)?;
                    }
                }
                if let Some(pusher) = &mut pusher {
                    pusher.tick(&mut journal, now)?;
                }
            }
            _ = releases.tick() => {
                for peer in transport.connected() {
                    node.announce_release(&peer);
                }
            }
            datagram = transport.recv_with_peer_key() => {
                let Some((datagram, peer_key)) = datagram else { break; };
                let started = Instant::now();
                let from = datagram.from.clone();
                node.set_mailbox_stalled(ceiling.stalled());
                let admitted = if ceiling.stalled() {
                    admitted_while_stalled(datagram, &registry)
                } else {
                    Some(datagram)
                };
                node.set_bulk_waiting(&from, outbox.bulk_waiting(&from));
                if let Some(datagram) = admitted {
                    node.handle_with_peer_key(&datagram, peer_key, now(), || {
                        transport.has_address(&datagram.from)
                    });
                }
                match &mut pusher {
                    Some(pusher) => pusher.received(&mut node, &mut journal, &from, now())?,
                    None => drop(node.take_push_requests()),
                }
                transport.charge(&from, started.elapsed());
            }
            () = completions.notified(), if outbox.is_busy() => {
                outbox.pump(send);
            }
            _ = &mut shutdown => break,
        }
        let (stored, ids) = node.take_stored_with_ids();
        driver::record_with_ids(&mut journal, &mut node, &stored, &ids)?;
        if !stored.is_empty() {
            let committed = now();
            last_commit = Some(committed);
            if let Some(pusher) = &mut pusher {
                pusher.stored(&mut node, &stored, &registry, committed);
            }
            let bytes = ceiling.check(&paths, committed)?;
            if let Some(exporter) = &exporter {
                exporter.update(ceiling.snapshot(bytes, last_commit));
            }
        }
        outbox.send(node.take_outbound(), send);
        let drained = outbox.take_drained();
        if !drained.is_empty() {
            for peer in &drained {
                node.responses_sent(peer, now());
            }
            outbox.send(node.take_outbound(), send);
        }
    }
    outbox.clear();
    let stored = node.take_stored();
    journal.append(&stored)?;
    journal.checkpoint(&mut node)?;
    journal.compact_or_warn();
    transport.close().await;
    Ok(())
}
