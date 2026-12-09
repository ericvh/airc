//! The daemon process: one node, its endpoint, its files, and the socket.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::PeerId;
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use airc_node::{Item, Node, ReadableStream};
use airc_proto::{
    Body, ChannelId, Content, IdemKey, Mention, MentionTarget, ParticipantKind, TransportKind,
};
use serde_json::Value;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use crate::driver::{self, Outbox};

use crate::api::{self, Request};
use crate::identity::Identity;
use crate::local;
use crate::state::{self, Journal, Keys, Paths, Profile, Saved, SubStore};
use crate::text;

mod activity;
mod attachments;
mod background;
mod channels;
mod connection;
mod cursors;
mod history;
mod identity;
mod later;
mod leases;
mod mentions;
mod messages;
mod migration;
mod names;
mod owners;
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
    /// Use a peer connection only after the peer proved possession of a
    /// pinned peer authentication key. Implies `require_hybrid`.
    pub require_peer_auth: bool,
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
    /// Send the name advertisement frame with the profile card's display
    /// name to each connected endpoint: `advertise_name` in `daemon.yaml`
    /// or `--advertise-name`.
    pub advertise_name: bool,
    /// Follow the program file and restart when it is replaced. `None`
    /// for a daemon embedded in another process.
    pub program_check: Option<crate::program::ProgramCheck>,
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

impl Error {
    /// The stable error code of the failure, from the error code table of
    /// `docs/daemon.md`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Running(_) => "daemon_already_running",
            Self::OwnerContacts(_) => "invalid_settings",
            Self::State(state::Error::Uninitialized(_)) => "not_initialized",
            Self::State(state::Error::CredentialStore(_)) => "keyring",
            Self::State(state::Error::Passphrase) => "wrong_passphrase",
            Self::State(state::Error::Locked(_)) => "keys_locked",
            _ => "daemon_failed",
        }
    }

    /// The failure as a client reports it: a node's refusal with the code
    /// a request would get, a state directory failure with its own code.
    pub fn api(self) -> api::Error {
        match self {
            Self::Node(error) => node_error(error),
            Self::State(error) => api::Error::new(error.code(), error.to_string()),
            error => api::Error::new(error.code(), error.to_string()),
        }
    }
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
    /// Peer authentication keys pinned by `owner-contacts.yaml`.
    owner_pins: Vec<(PeerId, PublicKey)>,
    /// The card and status published in every channel.
    profile: Profile,
    /// The profile name as last signed for tokens.
    token_name: Option<airc_proto::SignedName>,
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

    /// As [`Self::update_saved`], but writes only when `edit` changed the
    /// saved state.
    fn try_update_saved<R>(
        &mut self,
        paths: &Paths,
        edit: impl FnOnce(&mut Saved) -> R,
    ) -> Result<R, state::Error> {
        let mut saved = self.saved.clone();
        let result = edit(&mut saved);
        if saved != self.saved {
            saved.store(paths)?;
            self.saved = saved;
        }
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
    /// Passphrase of the keys, kept to write the key file when the peer
    /// authentication key is rotated.
    passphrase: Option<secrecy::SecretString>,
    /// The daemon's own identity.
    main: PublicKey,
    /// Whether to send the name advertisement frame to connected endpoints.
    advertise_name: bool,
    /// Counts changes of what clients read: stored entries and local state
    /// such as read cursors. Reported by `changes`.
    changed: watch::Sender<u64>,
    stream_watches: Mutex<waiting::Watches<ReadableStream>>,
    address_watches: Mutex<waiting::Watches<PublicKey>>,
    /// Datagrams on their way out. The daemon starts every send at once.
    outbox: Mutex<Outbox>,
    stop: Notify,
    /// The requests in progress that do not wait for an entry, which a
    /// restart lets finish, and whether a restart stopped taking new ones.
    requests: watch::Sender<Requests>,
    /// The replaced program file a restart would run, once the program
    /// check accepted one.
    restart_needed: watch::Receiver<Option<api::RestartNeeded>>,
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
    driver::now_ms()
}

/// The API error a node failure is reported as.
fn node_error(error: airc_node::Error) -> api::Error {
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
        E::NotEditable(_) => ("not_editable", false),
        E::NotRetractable(_) => ("not_retractable", false),
        E::Succeeded(_) | E::SuccessionDisputed => ("channel_succeeded", false),
    };
    let message = match &error {
        E::Succeeded(successor) => format!(
            "the channel was succeeded by {}; write there",
            text::channel(successor)
        ),
        _ => error.to_string(),
    };
    api::Error {
        code: code.to_owned(),
        message,
        retryable,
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

/// A participant kind as its API name, `human` or `agent`.
fn kind_out(kind: Option<ParticipantKind>) -> Option<String> {
    kind.map(|kind| api::name(&api::Kind::from(kind)))
}

fn contact(text: &str) -> Result<text::Contact, api::Error> {
    text::parse_contact(text).ok_or_else(|| api::Error::argument("contact"))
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

/// An optional message token, such as a sub-channel or a reply target.
fn optional_message(text: Option<&str>) -> Result<Option<airc_proto::MsgId>, api::Error> {
    text.map(message).transpose()
}

/// An identity token; `what` names the argument in the error.
fn identity_arg(text: &str, what: &str) -> Result<PublicKey, api::Error> {
    text::parse_identity(text).ok_or_else(|| api::Error::argument(what))
}

/// Sub-channel subscription patterns: a `msg:` token names one sub-channel,
/// anything else is a path pattern.
fn subscriptions<C>(patterns: impl IntoIterator<Item = String>) -> Result<C, api::Error>
where
    C: FromIterator<airc_node::Subscription>,
{
    patterns
        .into_iter()
        .map(|pattern| {
            if pattern.starts_with("msg:") {
                message(&pattern).map(airc_node::Subscription::Exact)
            } else {
                Ok(airc_node::Subscription::Pattern(pattern))
            }
        })
        .collect()
}

/// The failure of a request whose effects could not be journaled.
fn journal_failed() -> api::Error {
    api::Error::new(
        "internal",
        "the journal cannot be written; the daemon is stopping",
    )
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
            if let Err(error) = driver::record(journal, node, &stored) {
                // An entry sent and not recorded would be written again
                // at the same log position after a restart: a fork.
                tracing::error!(%error, "the journal cannot be written; stopping");
                core.journal_failed = true;
                core.node.take_outbox();
                self.stop.notify_one();
                return false;
            }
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
        self.outbox
            .lock()
            .expect("outbox")
            .send(outbox, |datagram| {
                let shared = Arc::clone(self);
                async move {
                    let _ = shared.transport.send(&datagram.to, &datagram.bytes).await;
                }
            });
        true
    }

    fn written(id: &airc_proto::MsgId, channel: &ChannelId) -> Result<Value, api::Error> {
        result(api::Written {
            id: text::message(id),
            channel: text::channel(channel),
        })
    }

    /// Runs the node write `op` as the acting identity in the channel
    /// `token` names, with the request's retry key or a fresh one, and
    /// answers with the entry written. The channel is checked first, then
    /// the key, then what `op` parses.
    fn write(
        &self,
        token: &str,
        key: Option<&str>,
        op: impl FnOnce(
            &mut Node,
            &PublicKey,
            &ChannelId,
            IdemKey,
            u64,
        ) -> Result<airc_proto::MsgId, api::Error>,
    ) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let key = idem(key)?;
        let written = op(&mut self.core().node, &self.me, &id, key, now())?;
        Self::written(&written, &id)
    }

    /// Writes a body that is neither chat nor membership.
    fn author(&self, id: &ChannelId, body: Body, key: Option<&str>) -> Result<Value, api::Error> {
        let key = idem(key)?;
        let mut core = self.core();
        if let Some(task) = body.task()
            && self.find_task(&mut core, id, task)?.is_none()
        {
            return Err(api::Error::new(
                "not_found",
                "no task with that token in the channel",
            ));
        }
        let written = core
            .node
            .author(&self.me, id, body, Some(key), now())
            .map_err(node_error)?;
        Self::written(&written, id)
    }
}

/// What `run` reads from the state directory before the node exists.
struct Loaded {
    profile: Profile,
    store: SubStore,
    identity: Identity,
    saved: state::PreparedSaved,
    journal: (Journal, state::JournalContents),
    pairings: crate::owner_contacts::Pairings,
}

/// Builds the node from the keys and the journal, restores the
/// sub-identities still admitted and the saved local state, and finishes
/// the upgrades of the state files.
fn prepare_core(
    paths: &Paths,
    transport: &Transport,
    registry: Registry,
    keys: Keys,
    loaded: Loaded,
) -> Result<(PublicKey, Core), Error> {
    let Loaded {
        profile,
        mut store,
        identity,
        saved,
        journal: (mut journal, contents),
        pairings,
    } = loaded;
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
    channels::restore_history_archives(paths, &mut node);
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
        .install(&mut node, transport)
        .map_err(Error::OwnerContacts)?;
    let owner_pins = pairings.peer_auth_pins();
    let saved = state::finish_upgrades(paths, saved, &mut store, |identity| {
        held.contains_key(identity)
    })?;
    restore_thread_watches(&mut node, &saved.thread_watches);
    restore_reads(&mut node, &me, &saved.cursors, &saved.sub_cursors);
    for (identity, reads) in &saved.subs {
        if let Some(identity) = text::parse_identity(identity).filter(|i| held.contains_key(i)) {
            restore_reads(&mut node, &identity, &reads.cursors, &reads.sub_cursors);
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
            owner_pins,
            profile,
            token_name: None,
            journal,
            journal_failed: false,
        },
    ))
}

/// Restores the thread choices saved by identity, channel, and thread.
fn restore_thread_watches(node: &mut Node, watches: &BTreeMap<String, state::ThreadWatches>) {
    for (identity, channels) in watches {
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
}

/// Restores the read cursors of `identity`: per channel, and per
/// sub-channel stream.
fn restore_reads(
    node: &mut Node,
    identity: &PublicKey,
    cursors: &BTreeMap<String, u64>,
    sub_cursors: &BTreeMap<String, BTreeMap<String, u64>>,
) {
    for (token, position) in cursors {
        if let Some(id) = text::parse_channel(token) {
            node.ack(identity, &id, *position);
        }
    }
    for (token, cursors) in sub_cursors {
        let Some(id) = text::parse_channel(token) else {
            continue;
        };
        for (sub, position) in cursors {
            if let Some(sub) = text::parse_message(sub) {
                node.ack_in(identity, &id, Some(&sub), *position);
            }
        }
    }
}

/// Why [`run`] returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// `stop` on the API, SIGINT, or SIGTERM.
    Stopped,
    /// A service daemon accepted a replaced program file. Its process exits
    /// with status 75 so that launchd starts the new file.
    RestartNeeded(api::RestartNeeded),
}

/// Runs a daemon until it is asked to stop, by `stop` on the API or by
/// SIGINT or SIGTERM. `ready` is called once the socket accepts requests.
/// With [`Options::program_check`] the daemon follows its program file as
/// ADR 0032 decides: a service daemon also returns once it accepted a
/// replacement, after it stopped accepting connections, let requests in
/// progress finish for at most the check's drain time, and ended pending
/// waits as `stop` does. With [`Options::advertise_name`] it sends the
/// name advertisement frame of ADR 0036 to each connected endpoint.
pub async fn run(options: Options, ready: impl FnOnce()) -> Result<Ended, Error> {
    let program = options.program_check;
    let advertise_name = options.advertise_name;
    let paths = options.paths;
    let keys = Keys::load(&paths, options.passphrase.as_ref())?;
    let passphrase = options.passphrase;
    let pairings = crate::owner_contacts::Pairings::load(&paths).map_err(Error::OwnerContacts)?;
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
    let loaded = Loaded {
        profile: Profile::load(&paths)?,
        store: SubStore::open(&paths, &keys.identity)?,
        identity: crate::identity::load(&paths, now())?,
        saved: Saved::prepare(&paths)?,
        journal: Journal::open(&paths)?,
        pairings,
    };

    let transport = Transport::bind(Config {
        secret: Some(keys.endpoint),
        relays: options.relays,
        direct: options.direct,
        require_hybrid: options.require_hybrid || options.require_peer_auth,
        require_peer_auth: options.require_peer_auth,
        peer_auth: Some(keys.peer_auth.clone()),
        share_known_peers: options.share_known_peers,
        discover_lan: options.discover_lan,
        dns_discovery: options.dns_discovery,
        loopback: options.loopback,
        ..Config::default()
    })
    .await?;
    // Pins take effect before the first connection can be judged.
    transport.set_pins(peers::pins(
        &loaded.pairings.peer_auth_pins(),
        &loaded.saved.current().peer_pins,
    ));
    let (me, mut core) = match prepare_core(&paths, &transport, registry, keys, loaded) {
        Ok(ready) => ready,
        Err(error) => {
            transport.close().await;
            return Err(error);
        }
    };
    core.advertise_name(&me, advertise_name);
    let _ = tokio::time::timeout(driver::ONLINE_WAIT, transport.online()).await;
    let (accepted, mut restart_needed) = watch::channel(None);
    let shared = Arc::new(Shared {
        me: me.clone(),
        inner: Arc::new(Inner {
            core: Mutex::new(core),
            transport,
            paths,
            passphrase,
            main: me,
            advertise_name,
            changed: watch::Sender::new(1),
            stream_watches: Mutex::new(waiting::Watches::default()),
            address_watches: Mutex::new(waiting::Watches::default()),
            outbox: Mutex::new(Outbox::new(usize::MAX)),
            stop: Notify::new(),
            requests: watch::Sender::new(Requests::default()),
            restart_needed: restart_needed.clone(),
        }),
    });
    let service = program.as_ref().is_some_and(|program| program.service);
    let drain = program
        .as_ref()
        .map_or(crate::program::DRAIN, |program| program.drain);
    let mut following = program.is_some();
    let follower = program.map(|program| {
        tokio::spawn(crate::program::follow(
            program,
            shared.paths.clone(),
            accepted,
        ))
    });
    let _registration = crate::discovery::register(&shared.paths, &text::identity(&shared.me))
        .inspect_err(|error| tracing::debug!(%error, "local daemon registration unavailable"))
        .ok();
    ready();

    let mut timer = tokio::time::interval(TICK);
    let mut ticks = 0u32;
    let shutdown = crate::shutdown_signal().map_err(Error::Socket)?;
    let mut connections = JoinSet::new();
    let mut listener = Some(listener);
    // Set once a service daemon accepted a replaced program file: until
    // when requests in progress may finish, and the replacement.
    let mut draining: Option<(tokio::time::Instant, api::RestartNeeded)> = None;
    let mut ended = Ended::Stopped;
    tokio::pin!(shutdown);
    loop {
        let mut sweep_helpers = false;
        tokio::select! {
            datagram = shared.transport.recv() => match datagram {
                Some(datagram) => {
                    let mut core = shared.core();
                    let revision = revisions(&core.node);
                    if shared.owner_only(&core, &datagram.from) {
                        core.node.handle_owner_contact(&datagram, now());
                    } else {
                        core.node.handle_with_address_check(&datagram, now(), || {
                            shared.transport.has_address(&datagram.from)
                        });
                    }
                    if revisions(&core.node) != revision {
                        shared.touch();
                    }
                }
                None => break,
            },
            _ = timer.tick() => {
                let mut core = shared.core();
                let revision = revisions(&core.node);
                core.node.tick(now());
                if revisions(&core.node) != revision {
                    shared.touch();
                }
                // At most one frame every five seconds per endpoint: a new
                // connection gets the name within a tick.
                for peer in shared.transport.connected() {
                    core.node.announce_name(&peer, now());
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
            connection = async { listener.as_ref().expect("listening").accept().await },
                if listener.is_some() => {
                if let Ok(stream) = connection {
                    connections.spawn(Arc::clone(&shared).serve(stream));
                }
            }
            _ = connections.join_next(), if !connections.is_empty() => continue,
            changed = restart_needed.changed(), if following && draining.is_none() => {
                if changed.is_err() {
                    // The program check ended.
                    following = false;
                    continue;
                }
                let replacement = restart_needed.borrow_and_update().clone();
                match replacement {
                    Some(replacement) if service => {
                        tracing::warn!(
                            program = %replacement.program,
                            running = airc_proto::BUILD_VERSION,
                            replaced_by = %replacement.version,
                            "the program file was replaced; the service daemon restarts"
                        );
                        // New connections fail; those open finish the
                        // requests they read, and read no other.
                        listener = None;
                        shared.requests.send_modify(|requests| requests.draining = true);
                        draining = Some((tokio::time::Instant::now() + drain, replacement));
                    }
                    // `status` reports it from now on.
                    _ => shared.touch(),
                }
            }
            () = idle(&shared.requests), if draining.is_some() => {
                ended = Ended::RestartNeeded(draining.take().expect("draining").1);
                break;
            }
            () = tokio::time::sleep_until(draining.as_ref().map_or_else(tokio::time::Instant::now, |(until, _)| *until)),
                if draining.is_some() => {
                tracing::warn!("requests still in progress end with the daemon");
                ended = Ended::RestartNeeded(draining.take().expect("draining").1);
                break;
            }
            _ = shared.stop.notified() => break,
            _ = &mut shutdown => break,
        }
        shared.admit();
        if shared.flush() && sweep_helpers {
            shared.forget_removed_subs(&mut shared.core(), |_| true);
        }
    }
    if let Some(follower) = follower {
        follower.abort();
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
    Ok(ended)
}

/// What clients read from the node apart from channels: version
/// observations and advertised names. A change moves the change counter.
fn revisions(node: &Node) -> (u64, u64) {
    (node.version_revision(), node.name_revision())
}

/// The requests a restart lets finish.
#[derive(Clone, Copy, Debug, Default)]
struct Requests {
    /// Requests read and in progress that do not wait for an entry.
    count: usize,
    /// Set when a restart begins: a request read from then on is dropped
    /// unanswered, and its connection ends.
    draining: bool,
}

/// Completes once no request that counts in `requests` is in progress.
async fn idle(requests: &watch::Sender<Requests>) {
    let _ = requests
        .subscribe()
        .wait_for(|requests| requests.count == 0)
        .await;
}
