//! The daemon process: one node, its endpoint, its files, and the socket.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::PeerId;
use airc_net::iroh::{Config, Relays, Transport};
use airc_node::{Item, Node, ReadableStream};
use airc_proto::{
    Body, ChannelId, Content, IdemKey, Mention, MentionTarget, ParticipantKind, TransportKind,
};
use serde_json::Value;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use crate::api::{self, Request};
use crate::identity::{self, Identity};
use crate::local;
use crate::state::{self, Journal, Keys, Paths, Profile, Saved, SubStore};
use crate::text;

mod activity;
mod attachments;
mod channels;
mod connection;
mod cursors;
mod history;
mod later;
mod leases;
mod mentions;
mod messages;
pub(crate) mod owner_contacts;
mod peers;
mod presentation;
mod profile;
mod quorum;
mod reading;
mod requests;
mod rotation;
mod search;
mod social;
mod subchannels;
mod subs;
mod tasks;
mod waiting;

use presentation::message_out;

/// How often the node is advanced.
const TICK: Duration = Duration::from_millis(500);
/// Ticks between sync rounds with every known peer.
const SYNC_EVERY: u32 = 4;
/// Ticks between writes of when peers were last connected: a minute.
const RECORD_CONTACTS_EVERY: u32 = 120;
/// Longest time one datagram may take to send.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait of one `message_read`.
const MAX_WAIT: Duration = Duration::from_millis(api::MAX_WAIT_MS);
/// Entries returned by `message_read` when no limit is given.
const DEFAULT_LIMIT: usize = 100;

/// The number of items a page request asks for: [`DEFAULT_LIMIT`] when it
/// names none, refused when it names zero or more than that.
fn page_limit(limit: Option<usize>) -> Result<usize, api::Error> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if (1..=DEFAULT_LIMIT).contains(&limit) {
        Ok(limit)
    } else {
        Err(api::Error::argument("limit"))
    }
}
/// How long startup waits for a relay connection before serving anyway.
const ONLINE_WAIT: Duration = Duration::from_secs(5);

/// How to run a daemon.
#[derive(Clone, Debug)]
pub struct Options {
    /// The state directory. Must hold keys.
    pub paths: Paths,
    /// Relays to be reachable through.
    pub relays: Relays,
    /// Whether to use IP paths.
    pub direct: bool,
    /// Require X25519MLKEM768 on peer QUIC connections.
    pub require_hybrid: bool,
    /// Serve direct peer hints to endpoints that request them.
    pub share_known_peers: bool,
    /// Advertise and look up endpoints on the local network.
    pub discover_lan: bool,
    /// DNS zone for endpoint lookups.
    pub dns_discovery: Option<String>,
    /// Passphrase of the keys, if they are protected.
    pub passphrase: Option<secrecy::SecretString>,
    /// Listen for direct paths on `127.0.0.1` only.
    pub loopback: bool,
}

/// Why the daemon could not start or had to stop.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The state directory is unusable.
    #[error(transparent)]
    State(#[from] state::Error),
    /// An owner-contact setting could not be used.
    #[error(transparent)]
    OwnerContacts(state::Error),
    /// Another daemon serves this state directory.
    #[error("a daemon is already running for {0}")]
    Running(std::path::PathBuf),
    /// The socket could not be created.
    #[error("socket: {0}")]
    Socket(std::io::Error),
    /// The endpoint could not be created.
    #[error(transparent)]
    Transport(#[from] airc_net::iroh::Error),
    /// The stored keys or envelopes were refused by the node.
    #[error(transparent)]
    Node(#[from] airc_node::Error),
}

/// A sub-identity whose keys this daemon holds.
struct Held {
    /// Its keys, chain, owner, and kind.
    identity: Identity,
    /// The channel it was admitted to.
    channel: ChannelId,
    /// The local identity that created it.
    issuer: PublicKey,
    /// The grant that first admitted this helper, as resolved by the ACL.
    generation: Option<airc_proto::MsgId>,
    /// End of its latest sub-delegation, Unix milliseconds. Bound connections
    /// follow renewal and close when this sender is dropped on removal.
    admission: watch::Sender<u64>,
    /// Length of that sub-delegation's validity window, in milliseconds.
    window_ms: u64,
    /// Whether a `message_wait` has reported that the end is near.
    warned: bool,
}

struct Core {
    node: Node,
    /// The identity's delegation chain, owner, and kind.
    identity: Identity,
    /// The sub-identities held, by identity.
    subs: BTreeMap<PublicKey, Held>,
    /// Their secret keys on disk.
    store: SubStore,
    saved: Saved,
    owner_routes: BTreeSet<PeerId>,
    /// The card and status published in every channel.
    profile: Profile,
    journal: Journal,
    /// Set when a journal write failed. Nothing is sent afterwards.
    journal_failed: bool,
}

impl Core {
    /// Applies `edit` to a copy of the saved state and writes the copy.
    /// The state in memory changes only once the write succeeded, so a
    /// failed write leaves memory and `state.json` alike.
    fn update_saved<R>(
        &mut self,
        paths: &Paths,
        edit: impl FnOnce(&mut Saved) -> R,
    ) -> Result<R, state::Error> {
        let mut saved = self.saved.clone();
        let result = edit(&mut saved);
        saved.store(paths)?;
        self.saved = saved;
        Ok(result)
    }

    /// Writes the saved state from a background task, where a failure can
    /// only be logged: the state in memory is already in effect.
    fn store_saved_or_warn(&self, paths: &Paths, what: &str) {
        if let Err(error) = self.saved.store(paths) {
            tracing::warn!(%error, "{what} not saved");
        }
    }
}

/// What every request and the daemon's own loop share.
struct Inner {
    core: Mutex<Core>,
    transport: Transport,
    paths: Paths,
    /// The daemon's own identity.
    main: PublicKey,
    /// Counts changes of what clients read: stored entries and local state
    /// such as read cursors. Reported by `changes`.
    changed: watch::Sender<u64>,
    stream_watches: Mutex<waiting::Watches<ReadableStream>>,
    address_watches: Mutex<waiting::Watches<PublicKey>>,
    stop: Notify,
}

/// The daemon as one identity acts in it: its own, or a sub-identity it
/// holds.
struct Shared {
    /// The acting identity.
    me: PublicKey,
    inner: Arc<Inner>,
}

impl std::ops::Deref for Shared {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.inner
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl From<airc_node::Error> for api::Error {
    fn from(error: airc_node::Error) -> Self {
        use airc_node::Error as E;
        let (code, retryable) = match &error {
            E::UnknownChannel => ("unknown_channel", false),
            E::Rejected(airc_node::Reject::Chain) | E::UnavailableSigner => ("delegation", false),
            E::Rejected(_) | E::ArchivedSubchannel | E::MemberRoleChanged => ("rejected", false),
            // Both clear once more of the channel has arrived.
            E::NotSynced => ("not_synced", true),
            // The member's first entry in a shared channel clears it.
            E::NoKey | E::UnconfirmedKey => ("no_key", true),
            E::WrongKey => ("wrong_key", false),
            E::HopLimit => ("hop_limit", false),
            E::SubLimit(_) => ("sub_limit", false),
            E::UnknownContract
            | E::NoLease
            | E::UnknownSubchannel
            | E::UnknownAttachment
            | E::UnknownMessage => ("not_found", false),
            E::Proto(airc_proto::Error::Chain(_)) => ("delegation", false),
            E::Proto(_) => ("invalid_argument", false),
            E::UnknownIdentity | E::Crypto(_) => ("internal", false),
            E::Succeeded(_) | E::SuccessionDisputed => ("channel_succeeded", false),
        };
        let message = match &error {
            E::Succeeded(successor) => format!(
                "the channel was succeeded by {}; write there",
                text::channel(successor)
            ),
            _ => error.to_string(),
        };
        Self {
            code: code.to_owned(),
            message,
            retryable,
        }
    }
}

impl From<state::Error> for api::Error {
    fn from(error: state::Error) -> Self {
        let code = match error {
            state::Error::Delegation(_) => "delegation",
            _ => "internal",
        };
        Self::new(code, error.to_string())
    }
}

fn idem(given: Option<&str>) -> Result<IdemKey, api::Error> {
    match given {
        Some(text) => text::parse_idem(text).ok_or_else(|| api::Error::argument("retry key")),
        None => {
            let mut bytes = [0u8; 16];
            OsEntropy.fill(&mut bytes).map_err(api::Error::internal)?;
            Ok(IdemKey(bytes))
        }
    }
}

fn channel(text: &str) -> Result<ChannelId, api::Error> {
    text::parse_channel(text).ok_or_else(|| api::Error::argument("channel"))
}

fn kind_out(kind: Option<ParticipantKind>) -> Option<String> {
    kind.map(|kind| {
        match kind {
            ParticipantKind::Human => "human",
            ParticipantKind::Agent => "agent",
        }
        .to_owned()
    })
}

fn contact(text: &str) -> Result<text::Contact, api::Error> {
    text::parse_contact(text).ok_or_else(|| api::Error::argument("contact"))
}

fn role_in(role: api::Role) -> airc_proto::Role {
    match role {
        api::Role::Reader => airc_proto::Role::Reader,
        api::Role::Writer => airc_proto::Role::Writer,
        api::Role::Operator => airc_proto::Role::Operator,
        api::Role::Admin => airc_proto::Role::Admin,
    }
}

fn role_out(role: airc_proto::Role) -> api::Role {
    match role {
        airc_proto::Role::Reader => api::Role::Reader,
        airc_proto::Role::Writer => api::Role::Writer,
        airc_proto::Role::Operator => api::Role::Operator,
        airc_proto::Role::Admin => api::Role::Admin,
    }
}

fn result<T: serde::Serialize>(value: T) -> Result<Value, api::Error> {
    serde_json::to_value(value).map_err(api::Error::internal)
}

/// Text and mentions as message content.
fn content(text: String, mentions: &[String]) -> Result<Content, api::Error> {
    let mut content = Content::text(text);
    for mention in mentions {
        let target =
            text::parse_identity(mention).ok_or_else(|| api::Error::argument("mention"))?;
        content.mentions.push(Mention {
            target: MentionTarget::Identity(target),
            span: None,
        });
    }
    Ok(content)
}

fn message(text: &str) -> Result<airc_proto::MsgId, api::Error> {
    text::parse_message(text).ok_or_else(|| api::Error::argument("message"))
}

impl Inner {
    /// Records a change of what clients read and wakes those waiting.
    fn touch(&self) {
        self.changed
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }
}

impl Shared {
    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().expect("lock")
    }

    fn stream_key(&self, channel: &ChannelId, sub: Option<&airc_proto::MsgId>) -> ReadableStream {
        ReadableStream {
            reader: self.me.clone(),
            channel: channel.clone(),
            sub: sub.cloned(),
        }
    }

    fn stream_watch(
        &self,
        channel: &ChannelId,
        sub: Option<&airc_proto::MsgId>,
    ) -> watch::Receiver<u64> {
        self.stream_watches
            .lock()
            .expect("stream watches")
            .subscribe(self.stream_key(channel, sub))
    }

    fn publish_streams(&self, streams: impl IntoIterator<Item = ReadableStream>) {
        self.stream_watches
            .lock()
            .expect("stream watches")
            .publish(streams);
    }

    fn invalidate_streams(&self, matches: impl Fn(&ReadableStream) -> bool) {
        self.stream_watches
            .lock()
            .expect("stream watches")
            .publish_where(matches);
    }

    fn address_watch(&self) -> watch::Receiver<u64> {
        self.address_watches
            .lock()
            .expect("address watches")
            .subscribe(self.me.clone())
    }

    fn publish_addresses(&self, identities: impl IntoIterator<Item = PublicKey>) {
        self.address_watches
            .lock()
            .expect("address watches")
            .publish(identities);
    }

    /// Writes what the node stored to the journal and sends what it queued.
    /// False if the journal cannot be written: nothing is sent then, and
    /// what the node stored since the last call is lost with the process.
    fn flush(self: &Arc<Self>) -> bool {
        let outbox = {
            let mut core = self.core();
            let stored = core.node.take_stored();
            let streams = core.node.take_readable_streams();
            let addresses = core.node.take_addressed_changes();
            let invalidated = core.node.take_stream_invalidations();
            if core.journal_failed {
                // Nothing leaves a node that cannot record what it wrote.
                core.node.take_outbox();
                return false;
            }
            let Core { node, journal, .. } = &mut *core;
            let retention_changed = stored
                .iter()
                .any(|entry| matches!(entry, airc_node::Stored::Retention { .. }));
            let pruned = node.take_compaction_request() || retention_changed;
            let written = if pruned {
                journal.checkpoint(node)
            } else {
                journal
                    .append(&stored)
                    .and_then(|()| journal.checkpoint_if_due(node))
            };
            if let Err(error) = written {
                // An entry sent and not recorded would be written again
                // at the same log position after a restart: a fork.
                tracing::error!(%error, "the journal cannot be written; stopping");
                core.journal_failed = true;
                core.node.take_outbox();
                self.stop.notify_one();
                return false;
            }
            journal.compact_if_due();
            if !stored.is_empty() {
                self.touch();
            }
            if !streams.is_empty() {
                self.publish_streams(
                    streams
                        .into_iter()
                        .filter(|stream| !invalidated.contains(&stream.channel)),
                );
            }
            if !invalidated.is_empty() {
                self.invalidate_streams(|stream| invalidated.contains(&stream.channel));
                self.forget_removed_subs(&mut core, |channel| invalidated.contains(channel));
            }
            if !addresses.is_empty() {
                self.publish_addresses(addresses);
            }
            core.node.take_outbox()
        };
        for datagram in outbox {
            let shared = Arc::clone(self);
            tokio::spawn(async move {
                let send = shared.transport.send(&datagram.to, &datagram.bytes);
                let _ = tokio::time::timeout(SEND_TIMEOUT, send).await;
            });
        }
        true
    }

    fn written(id: &airc_proto::MsgId, channel: &ChannelId) -> Result<Value, api::Error> {
        result(api::Written {
            id: text::message(id),
            channel: text::channel(channel),
        })
    }

    /// Writes a body that is neither chat nor membership.
    fn author(&self, id: &ChannelId, body: Body, key: Option<&str>) -> Result<Value, api::Error> {
        let key = idem(key)?;
        let mut core = self.core();
        if let Some(task) = body.task() {
            let token = text::message(task);
            if !self
                .tasks(&mut core, id)?
                .iter()
                .any(|held| held.task == token)
            {
                return Err(api::Error::new(
                    "not_found",
                    "no task with that token in the channel",
                ));
            }
        }
        let written = core.node.author(&self.me, id, body, Some(key), now())?;
        Self::written(&written, id)
    }
}

/// Checks the owner-contact file's structure and any supplied signed paths.
pub fn check_owner_contacts(paths: &Paths) -> Result<(), state::Error> {
    owner_contacts::Pairings::load(paths)?.verify_paths(&Registry::default())
}

/// Runs a daemon until it is asked to stop, by `stop` on the API or by
/// SIGINT or SIGTERM. `ready` is called once the socket accepts requests.
pub async fn run(options: Options, ready: impl FnOnce()) -> Result<(), Error> {
    let paths = options.paths;
    let keys = Keys::load(&paths, options.passphrase.as_ref())?;
    let pairings = owner_contacts::Pairings::load(&paths).map_err(Error::OwnerContacts)?;
    let registry = Registry::default();
    pairings
        .verify_paths(&registry)
        .map_err(Error::OwnerContacts)?;

    let listener = local::Listener::bind(&paths).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AddrInUse {
            Error::Running(paths.dir.clone())
        } else {
            Error::Socket(error)
        }
    })?;
    let profile = Profile::load(&paths)?;
    let mut store = SubStore::open(&paths, &keys.identity)?;
    let identity = identity::load(&paths, now())?;
    let saved = Saved::prepare(&paths)?;
    let (mut journal, contents) = Journal::open(&paths)?;

    let transport = Transport::bind(Config {
        secret: Some(keys.endpoint),
        relays: options.relays,
        direct: options.direct,
        require_hybrid: options.require_hybrid,
        share_known_peers: options.share_known_peers,
        discover_lan: options.discover_lan,
        dns_discovery: options.dns_discovery,
        loopback: options.loopback,
        ..Config::default()
    })
    .await?;
    let prepared = (|| -> Result<_, Error> {
        let mut node = Node::new(
            registry,
            transport.peer_id(),
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        let me = node.add_identity(keys.identity, keys.kem, &identity.chain, now())?;
        // The sub-identities held: those whose keys open and whose
        // sub-delegation has not ended. The others are dropped from the file;
        // the node removes from its channel what it issued and has ended.
        let mut held = BTreeMap::new();
        for record in &store.records {
            let Some((secret, kem)) = store.keys(record) else {
                continue;
            };
            let Some((public, sub)) = subs::held(record, &secret, &kem, now()) else {
                continue;
            };
            if node
                .add_identity(secret, kem, &sub.identity.chain, now())
                .is_ok()
            {
                held.insert(public, sub);
            }
        }
        for token in &saved.current().channels {
            if let Some(id) = text::parse_channel(token) {
                node.join(&id);
            }
        }
        if let Some(checkpoint) = contents.checkpoint {
            node.restore_checkpoint(&checkpoint)?;
        }
        for record in contents.records {
            node.restore(record)?;
        }
        node.restored();
        held.retain(|identity, helper| {
            if let Some((generation, end)) = helper.effective_admission(&mut node, identity)
                && end > now()
            {
                helper.generation = Some(generation);
                helper.admission.send_replace(end);
                return true;
            }
            node.remove_identity(identity);
            false
        });
        let owner_routes = pairings
            .install(&mut node, &transport)
            .map_err(Error::OwnerContacts)?;
        let saved = saved.finish()?;
        Keys::upgrade(&paths)?;
        store.remove(&paths, |token| {
            !text::parse_identity(token).is_some_and(|identity| held.contains_key(&identity))
        })?;
        for (identity, channels) in &saved.thread_watches {
            let Some(identity) = text::parse_identity(identity) else {
                continue;
            };
            for (token, threads) in channels {
                let Some(id) = text::parse_channel(token) else {
                    continue;
                };
                for (root, choice) in threads {
                    if let Some(root) = text::parse_message(root) {
                        node.restore_thread_choice(&identity, &id, root, *choice);
                    }
                }
            }
        }
        for (token, position) in &saved.cursors {
            if let Some(id) = text::parse_channel(token) {
                node.ack(&me, &id, *position);
            }
        }
        for (token, cursors) in &saved.sub_cursors {
            if let Some(id) = text::parse_channel(token) {
                for (sub, position) in cursors {
                    if let Some(sub) = text::parse_message(sub) {
                        node.ack_in(&me, &id, Some(&sub), *position);
                    }
                }
            }
        }
        for (identity, reads) in &saved.subs {
            let Some(identity) = text::parse_identity(identity).filter(|i| held.contains_key(i))
            else {
                continue;
            };
            for (token, position) in &reads.cursors {
                if let Some(id) = text::parse_channel(token) {
                    node.ack(&identity, &id, *position);
                }
            }
            for (token, cursors) in &reads.sub_cursors {
                if let Some(id) = text::parse_channel(token) {
                    for (sub, position) in cursors {
                        if let Some(sub) = text::parse_message(sub) {
                            node.ack_in(&identity, &id, Some(&sub), *position);
                        }
                    }
                }
            }
        }
        for token in &saved.peers {
            if let Some(addr) = text::parse_peer_addr(token) {
                let _ = transport.add_peer(&addr);
            }
        }

        journal.append(&node.take_stored())?;
        node.prepare_addressing();
        Ok((
            me,
            Core {
                node,
                identity,
                subs: held,
                store,
                saved,
                owner_routes,
                profile,
                journal,
                journal_failed: false,
            },
        ))
    })();
    let (me, core) = match prepared {
        Ok(ready) => ready,
        Err(error) => {
            transport.close().await;
            return Err(error);
        }
    };
    let _ = tokio::time::timeout(ONLINE_WAIT, transport.online()).await;
    let shared = Arc::new(Shared {
        me: me.clone(),
        inner: Arc::new(Inner {
            core: Mutex::new(core),
            transport,
            paths,
            main: me,
            changed: watch::Sender::new(1),
            stream_watches: Mutex::new(waiting::Watches::default()),
            address_watches: Mutex::new(waiting::Watches::default()),
            stop: Notify::new(),
        }),
    });
    let _registration = crate::discovery::register(&shared.paths, &text::identity(&shared.me))
        .inspect_err(|error| tracing::debug!(%error, "local daemon registration unavailable"))
        .ok();
    ready();

    let mut timer = tokio::time::interval(TICK);
    let mut ticks = 0u32;
    let shutdown = crate::shutdown_signal().map_err(Error::Socket)?;
    let mut connections = JoinSet::new();
    tokio::pin!(shutdown);
    loop {
        let mut sweep_helpers = false;
        tokio::select! {
            datagram = shared.transport.recv() => match datagram {
                Some(datagram) => {
                    let mut core = shared.core();
                    let revision = core.node.version_revision();
                    if shared.owner_only(&core, &datagram.from) {
                        core.node.handle_owner_contact(&datagram, now());
                    } else {
                        core.node.handle_with_address_check(&datagram, now(), || {
                            shared.transport.has_address(&datagram.from)
                        });
                    }
                    if core.node.version_revision() != revision {
                        shared.touch();
                    }
                }
                None => break,
            },
            _ = timer.tick() => {
                let mut core = shared.core();
                let revision = core.node.version_revision();
                core.node.tick(now());
                if core.node.version_revision() != revision {
                    shared.touch();
                }
                ticks += 1;
                if ticks.is_multiple_of(SYNC_EVERY) {
                    let peers = shared.peers(&core);
                    for peer in &peers {
                        let _ = core.node.sync(peer, now());
                    }
                    let Core { node, owner_routes, .. } = &mut *core;
                    for peer in owner_routes.difference(&peers) {
                        let _ = node.sync_owner_contact(peer, now());
                    }
                    shared.rejoin(&mut core);
                    sweep_helpers = true;
                }
                if ticks.is_multiple_of(SYNC_EVERY * 3) {
                    for peer in shared.transport.connected() {
                        core.node.announce_release(&peer);
                    }
                    shared.tend_successions(&mut core);
                }
                if ticks.is_multiple_of(profile::PUBLISH_EVERY) {
                    shared.publish_profile(&mut core, true);
                }
                if ticks.is_multiple_of(RECORD_CONTACTS_EVERY) && shared.record_contacts(&mut core) {
                    core.store_saved_or_warn(&shared.paths, "peer history");
                }
            }
            connection = listener.accept() => {
                if let Ok(stream) = connection {
                    connections.spawn(Arc::clone(&shared).serve(stream));
                }
            }
            _ = connections.join_next(), if !connections.is_empty() => continue,
            _ = shared.stop.notified() => break,
            _ = &mut shutdown => break,
        }
        shared.admit();
        if shared.flush() && sweep_helpers {
            shared.forget_removed_subs(&mut shared.core(), |_| true);
        }
    }
    connections.shutdown().await;
    {
        let mut core = shared.core();
        if shared.record_contacts(&mut core) {
            core.store_saved_or_warn(&shared.paths, "peer history");
        }
    }
    shared.flush();
    shared.transport.close().await;
    drop(shared);
    drop(listener);
    Ok(())
}
