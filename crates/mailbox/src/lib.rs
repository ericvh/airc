//! Headless store-and-forward peer for signed channel ciphertext.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_crypto::{Entropy, OsEntropy, Registry};
use airc_daemon::state::{self, Journal, Paths};
use airc_net::iroh::{Config, PeerAddr, Relays, Transport};
use airc_node::Node;
use airc_proto::{ChannelId, TransportKind};
use tokio::task::JoinSet;

const KEY_VERSION: u8 = 1;
const MAX_SENDS: usize = 64;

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

fn claim_directory(paths: &Paths) -> Result<File, Error> {
    state::create_state_dir(&paths.dir)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let lock = options.open(paths.dir.join("mailbox.lock"))?;
    lock.try_lock()
        .map_err(|_| Error::Options("mailbox state directory is already in use"))?;
    if paths.keys().exists() {
        return Err(Error::Options(
            "mailbox requires a state directory without identity keys",
        ));
    }
    Ok(lock)
}

fn endpoint_key(path: &Path) -> Result<[u8; 32], Error> {
    match fs::read(path) {
        Ok(bytes) => {
            let (version, key) = bytes.split_first().ok_or(Error::EndpointKey)?;
            if *version != KEY_VERSION {
                return Err(Error::EndpointKey);
            }
            key.try_into().map_err(|_| Error::EndpointKey)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut key = [0; 32];
            OsEntropy.fill(&mut key)?;
            let mut material = [KEY_VERSION; 33];
            material[1..].copy_from_slice(&key);
            state::replace(path, &material)?;
            Ok(key)
        }
        Err(error) => Err(error.into()),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Runs until SIGINT or SIGTERM. Calls `ready` with the mailbox's address
/// after loading its journal and binding the endpoint.
pub async fn run(options: Options, ready: impl FnOnce(PeerAddr)) -> Result<(), Error> {
    if options.channels.is_empty() || options.channels.iter().any(ChannelId::is_direct) {
        return Err(Error::Options("mailbox needs at least one group channel"));
    }
    let _lock = claim_directory(&options.paths)?;
    let secret = endpoint_key(&options.paths.dir.join("endpoint.key"))?;
    let (mut journal, contents) = Journal::open(&options.paths)?;
    let transport = Arc::new(
        Transport::bind(Config {
            secret: Some(secret),
            relays: options.relays,
            direct: options.direct,
            require_hybrid: options.require_hybrid,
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
    if let Some(checkpoint) = contents.checkpoint {
        node.restore_checkpoint(&checkpoint)?;
    }
    for record in contents.records {
        node.restore(record)?;
    }
    node.restored();
    node.set_mailbox_scope(options.channels.into_iter().collect())?;
    let _ = tokio::time::timeout(Duration::from_secs(5), transport.online()).await;
    ready(transport.addr());

    let dial: BTreeSet<_> = options.peers.into_iter().map(|addr| addr.peer).collect();
    let mut ticks = tokio::time::interval(Duration::from_secs(2));
    let mut releases = tokio::time::interval(Duration::from_secs(6));
    let shutdown = airc_daemon::shutdown_signal()?;
    tokio::pin!(shutdown);
    let mut sends = JoinSet::new();
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                let now = now();
                node.expire_version_observations(now);
                let mut peers = dial.clone();
                peers.extend(transport.connected());
                for peer in peers {
                    node.sync(&peer, now)?;
                }
            }
            _ = releases.tick() => {
                for peer in transport.connected() {
                    node.announce_release(&peer);
                }
            }
            datagram = transport.recv() => {
                let Some(datagram) = datagram else { break; };
                node.handle_with_address_check(&datagram, now(), || {
                    transport.has_address(&datagram.from)
                });
            }
            _ = &mut shutdown => break,
        }
        journal.append(&node.take_stored())?;
        journal.checkpoint_if_due(&mut node)?;
        journal.compact_if_due();

        while sends.try_join_next().is_some() {}
        for datagram in node.take_outbox() {
            if sends.len() >= MAX_SENDS {
                break;
            }
            let transport = Arc::clone(&transport);
            sends.spawn(async move {
                let send = transport.send(&datagram.to, &datagram.bytes);
                let _ = tokio::time::timeout(Duration::from_secs(10), send).await;
            });
        }
    }
    journal.append(&node.take_stored())?;
    journal.checkpoint(&mut node)?;
    journal.compact_or_warn();
    Ok(())
}
