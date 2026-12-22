//! The daemon process: one node, its endpoint, its files, and the socket.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::PeerId;
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use airc_node::{Item, Node, OutboundDatagram, ReadableStream};
use airc_proto::{Body, ChannelId, Content, IdemKey, Mention, MentionTarget, ParticipantKind};
use serde_json::Value;
use tokio::sync::{Notify, Semaphore, mpsc, watch};

use crate::driver::{self, PeerOutbox};

use crate::api::{self, Request};
use crate::identity::Identity;
use crate::local;
use crate::state::{self, Journal, Keys, Paths, Profile, Saved, SubStore};
use crate::text;
use startup::{Loaded, prepare_core};

mod activity;
mod approval;
mod attachments;
mod background;
mod channels;
mod compact;
mod connection;
mod cursors;
mod history;
mod identity;
mod ignores;
mod inbox;
mod inspection;
mod introductions;
mod join;
mod later;
mod leases;
mod lifecycle;
mod mailboxes;
mod mentions;
mod messages;
mod migration;
mod mutes;
mod names;
mod owners;
mod peers;
mod precedence;
mod presentation;
mod profile;
mod quorum;
mod reading;
mod requests;
mod rotation;
mod search;
mod social;
mod sorted_json;
mod startup;
mod subchannels;
mod subs;
mod tasks;
mod waiting;
mod web;

pub(crate) fn stopped_invitation_reclamation_pending(
    paths: &Paths,
    closed: &BTreeSet<ChannelId>,
    deleted: &BTreeSet<ChannelId>,
) -> Result<bool, state::Error> {
    Ok(compact::stopped_reclamation_pending(paths, closed)?
        || join::State::stopped_reclamation_pending(paths, deleted)?)
}

/// How often the node is advanced while active.
const TICK: Duration = Duration::from_millis(500);
/// Longest wait of one `message_read`.
const MAX_WAIT: Duration = Duration::from_millis(api::MAX_WAIT_MS);
/// Longest time the daemon's loop lets local requests being dispatched go
/// first before it handles the next datagram.
const YIELD_TO_REQUESTS: Duration = Duration::from_millis(20);

/// The number of items a page request asks for: [`api::MAX_PAGE`] when it
/// names none, refused when it names zero or more than that.
fn page_limit(limit: Option<usize>) -> Result<usize, api::Error> {
    read_limit(limit).and_then(|limit| {
        if limit <= api::MAX_PAGE {
            Ok(limit)
        } else {
            Err(api::Error::argument("limit"))
        }
    })
}

/// The number of entries `message_read` or `message_wait` asks for:
/// [`api::MAX_PAGE`] when it names none, refused when it names zero. A
/// helper connection also refuses more than [`api::MAX_PAGE`].
fn read_limit(limit: Option<usize>) -> Result<usize, api::Error> {
    match limit.unwrap_or(api::MAX_PAGE) {
        0 => Err(api::Error::argument("limit")),
        limit => Ok(limit),
    }
}

/// How to run a daemon.
#[derive(Clone, Debug)]
pub struct Options {
    /// The state directory. Must hold keys.
    pub paths: Paths,
    /// Directory for local daemon registrations. Defaults to the user's
    /// registry when not embedding the daemon in an isolated environment.
    pub local_registry: Option<std::path::PathBuf>,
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
    /// Ceiling in seconds for automatic retries of disconnected peers.
    pub peer_retry_max_secs: u32,
    /// Treat this startup as a restore when invalidating compact capabilities.
    pub restored: bool,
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
    // Private transactions can drain the node before the next notification pass.
    owner_changes: inbox::OwnerChanges,
    arrivals: inbox::Arrivals,
    journal: Journal,
    lifecycle_uploads: lifecycle::Uploads,
    join_observations: join::State,
    introductions: introductions::State,
    suggestion: Option<[PublicKey; 2]>,
    web: web::State,
    compact: compact::State,
    contact_references: compact::ContactReferences,
    invitation_approvals: approval::Invitations,
    compact_running: BTreeMap<ChannelId, Option<airc_net::iroh::CompactCancellation>>,
    compact_retry_cursor: Option<ChannelId>,
    /// Set when a journal write failed. Nothing is sent afterwards.
    journal_failed: bool,
    /// The own positions last written to `signing.json`.
    signing_recorded: Option<Vec<u8>>,
    /// Whether the next successful flush records the own positions in
    /// `signing.json`.
    signing_due: bool,
    /// Identities and channels the owner released, whose recorded
    /// positions the next successful flush lowers to the node's.
    signing_released: Vec<(PublicKey, ChannelId)>,
    /// The latest multi-part history archive exported, for
    /// `history_export_part`, until its last part is fetched or it expires.
    history_export: Option<HeldExport>,
    /// Tombstones whose managed files and channel indexes have been swept.
    reclaimed_history: BTreeSet<ChannelId>,
    /// Earliest retry after a managed history cleanup failure.
    history_cleanup_retry: Option<Instant>,
}

impl Core {
    fn take_stored(&mut self) -> (Vec<airc_node::Stored>, Vec<(ChannelId, airc_proto::MsgId)>) {
        let (stored, ids) = self.node.take_stored_with_ids();
        self.owner_changes.record(&stored);
        (stored, ids)
    }

    /// Removes journaled join progress and retries file cleanup after deletion.
    /// Journal errors stop the daemon. File errors leave reclamation pending.
    fn reclaim_history(&mut self, paths: &Paths) -> Result<bool, state::Error> {
        if self
            .history_cleanup_retry
            .is_some_and(|when| Instant::now() < when)
        {
            return Ok(false);
        }
        let deleted: BTreeSet<_> = self
            .node
            .deleted_channels()
            .filter(|channel| !self.reclaimed_history.contains(*channel))
            .cloned()
            .collect();
        let closed: BTreeSet<_> = self.node.closed_channels().cloned().collect();
        let at = now();
        if deleted.is_empty()
            && !self.saved.has_raw_invitation_in(&closed)
            && !self.saved.closed_invitation_expired(at)
        {
            return Ok(false);
        }
        let mut saved = self.saved.clone();
        saved.retire_invitations(&closed, at);
        if deleted.is_empty() {
            return Ok(match self.replace_saved(paths, saved) {
                Ok(()) => {
                    self.history_cleanup_retry = None;
                    true
                }
                Err(error) => {
                    tracing::warn!(%error, "invitation verifiers are pending reclamation");
                    self.history_cleanup_retry = Some(Instant::now() + Duration::from_secs(5));
                    false
                }
            });
        }
        self.join_observations
            .reclaim_deleted(&deleted, &mut self.journal, paths)?;
        let files = paths.discard_daemon_stages().and_then(|()| {
            crate::history_files::remove_deleted(&paths.history_archives(), &deleted)
        });
        saved.scope_legacy_activity_reads(&mut self.node);
        saved.forget_channels(&deleted);
        let saved = self.replace_saved(paths, saved);
        let helpers = self.store.retry_removals(paths);
        let signing = state::signing::record(paths, &self.node, &mut self.signing_recorded);
        let desktop = crate::backup::reclaim_desktop(paths, &deleted);
        if let Err(error) = files.and(saved).and(helpers).and(signing).and(desktop) {
            tracing::warn!(%error, "deleted channel files are pending reclamation");
            self.history_cleanup_retry = Some(Instant::now() + Duration::from_secs(5));
            Ok(false)
        } else {
            self.reclaimed_history.extend(deleted);
            self.history_cleanup_retry = None;
            Ok(true)
        }
    }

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
        self.replace_saved(paths, saved)?;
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
            self.replace_saved(paths, saved)?;
        }
        Ok(result)
    }

    /// Stores the saved state before making it visible to local requests.
    fn replace_saved(&mut self, paths: &Paths, saved: Saved) -> Result<(), state::Error> {
        saved.store(paths)?;
        self.saved = saved;
        Ok(())
    }

    /// Writes the saved state from a background task. The state in memory
    /// is already in effect, so a write failure is logged.
    fn store_saved_or_warn(&self, paths: &Paths, what: &str) {
        if let Err(error) = self.saved.store(paths) {
            tracing::warn!(%error, "{what} not saved");
        }
    }
}

/// What every request and the daemon's own loop share.
struct Inner {
    /// Keeps the state directory claimed through shutdown and active snapshots.
    _state_lock: Arc<std::fs::File>,
    core: Mutex<Core>,
    /// The requests the daemon's loop lets go before the next datagram.
    precedence: precedence::Precedence,
    /// Bound connections held by each helper.
    bound: Mutex<BTreeMap<PublicKey, usize>>,
    /// The budget of ordinary local connections: one permit per connection
    /// served, out of [`connection::MAX_LOCAL_CONNECTIONS`].
    local_connections: Arc<Semaphore>,
    transport: Transport,
    paths: Paths,
    /// Passphrase of the keys, kept to write the key file when the peer
    /// authentication key is rotated.
    passphrase: Option<secrecy::SecretString>,
    /// The daemon's own identity.
    main: PublicKey,
    /// Whether to send the name advertisement frame to connected endpoints.
    advertise_name: bool,
    peer_retry_max_secs: u32,
    sync_ready: mpsc::Sender<PeerId>,
    /// Counts changes of what clients read: stored entries and local state
    /// such as read cursors. Reported by `changes`.
    changed: watch::Sender<u64>,
    stream_watches: Mutex<waiting::Watches<ReadableStream>>,
    address_watches: Mutex<waiting::Watches<PublicKey>>,
    inbox_watches: Mutex<waiting::Watches<PublicKey>>,
    inbox_revisions: std::hash::RandomState,
    /// Datagrams on their way out, queued per peer (ADR 0086).
    outbox: Mutex<PeerOutbox>,
    inspection: Arc<inspection::Inspection>,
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

/// The parts of a multi-part history archive, held for
/// `history_export_part`.
struct HeldExport {
    /// The source channel.
    source: ChannelId,
    archive_revision: Option<u64>,
    /// The manifest ID.
    id: String,
    /// The encoded parts, in order.
    parts: Vec<Vec<u8>>,
    /// When it was exported, Unix milliseconds.
    at_ms: u64,
}

/// How long the parts of an export are held without being fetched to the
/// last.
const HELD_EXPORT_MS: u64 = 10 * 60 * 1000;

impl HeldExport {
    fn authorize(&self, node: &Node) -> airc_node::Result<()> {
        node.require_not_deleted(&self.source)?;
        if self.archive_revision != node.archive_revision(&self.source) {
            return Err(airc_node::Error::ArchivedChannel);
        }
        Ok(())
    }

    fn expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.at_ms) > HELD_EXPORT_MS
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
        E::GuideRevisionChanged => ("guide_revision_changed", false),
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
        | E::UnknownMessage => (api::code::NOT_FOUND, false),
        E::Proto(airc_proto::Error::Chain(_)) => ("delegation", false),
        E::Proto(_) => ("invalid_argument", false),
        E::UnknownIdentity | E::Crypto(_) => ("internal", false),
        E::NotEditable(_) => (api::code::NOT_EDITABLE, false),
        E::NotRetractable(_) => (api::code::NOT_RETRACTABLE, false),
        E::Succeeded(_) | E::SuccessionDisputed => ("channel_succeeded", false),
        E::ArchivedChannel => (api::code::ARCHIVED_CHANNEL, false),
        E::DeletedChannel => (api::code::DELETED_CHANNEL, false),
        // Clears once a peer shows the identity's latest entry, or after
        // `daemon release-signing`.
        E::SigningHeld => ("signing_held", true),
        E::MissingAttachment(_) => ("missing_attachment", false),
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
fn kind_out(kind: Option<ParticipantKind>) -> Option<api::AssertedKind> {
    kind.map(api::AssertedKind::from)
}

fn contact(text: &str) -> Result<text::Contact, api::Error> {
    text::parse_contact(text).ok_or_else(|| api::Error::argument("contact"))
}

fn result<T: serde::Serialize>(value: T) -> Result<Value, api::Error> {
    serde_json::to_value(value).map_err(api::Error::internal)
}

/// The result of a request, as a value or as the JSON text of one.
pub(super) enum Answer {
    Value(Value),
    /// JSON text with the bytes the value would serialize to, except that
    /// long identities may be named by their index in the table that
    /// follows, as [`api::Response::identities`] states.
    Text(Vec<u8>, Option<Vec<String>>),
}

impl From<Value> for Answer {
    fn from(value: Value) -> Self {
        Self::Value(value)
    }
}

/// `value` as JSON text, with the bytes [`result`] and then serializing
/// the value would give, without building the value. Page results take
/// this path: building the value and serializing it took about 9% of a
/// page request each.
fn encoded<T: serde::Serialize>(value: &T) -> Result<Answer, api::Error> {
    sorted_json::to_interned(value)
        .map(|encoded| Answer::Text(encoded.text, encoded.identities))
        .map_err(api::Error::internal)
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

    /// Locks the core, counted among the callers the daemon's loop lets go
    /// first.
    fn core(&self) -> MutexGuard<'_, Core> {
        self.precedence.lock(&self.core)
    }
}

impl Shared {
    fn core(&self) -> MutexGuard<'_, Core> {
        self.inner.core()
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
        let address = self.address_watches.lock().expect("address watches");
        let inbox = self.inbox_watches.lock().expect("inbox watches");
        for identity in identities {
            address.publish_ref(&identity);
            inbox.publish_ref(&identity);
        }
    }

    fn publish_inboxes(&self, identities: impl IntoIterator<Item = PublicKey>) {
        self.inbox_watches
            .lock()
            .expect("inbox watches")
            .publish(identities);
    }

    /// Writes what the node stored to the journal and sends what it queued.
    /// False if the journal cannot be written: nothing is sent then, and
    /// what the node stored since the last call is lost with the process.
    fn flush(self: &Arc<Self>) -> bool {
        let outbox = {
            let mut core = self.core();
            let (stored, ids) = core.take_stored();
            if core.journal_failed {
                // Nothing leaves a node that cannot record what it wrote.
                core.node.take_outbound();
                return false;
            }
            let Core { node, journal, .. } = &mut *core;
            if let Err(error) = driver::record_with_ids(journal, node, &stored, &ids) {
                // An entry sent and not recorded would be written again
                // at the same log position after a restart: a fork.
                tracing::error!(%error, "the journal cannot be written; stopping");
                self.fail_journal(&mut core);
                return false;
            }
            self.recorded(&mut core, &stored, ids);
            if self.sweep_web(&mut core).is_err() {
                return false;
            }
            if self.reclaim_compact(&mut core).is_err() {
                return false;
            }
            let streams = core.node.take_readable_streams();
            let addresses = core.node.take_addressed_changes();
            let sub_addresses = core.node.take_subchannel_addressed_changes();
            let invalidated = core.node.take_stream_invalidations();
            if !stored.is_empty() || !invalidated.is_empty() {
                self.touch();
            }
            self.invalidate_inboxes(&mut core, &streams, &invalidated, &addresses, sub_addresses);
            // Only what the journal now holds is recorded outside it.
            self.record_signing(&mut core);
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
            if core
                .history_export
                .as_ref()
                .is_some_and(|held| held.authorize(&core.node).is_err())
            {
                core.history_export = None;
            }
            match core.reclaim_history(&self.paths) {
                Ok(true) => self.touch(),
                Ok(false) => {}
                Err(error) => {
                    tracing::error!(%error, "join progress could not be reclaimed; stopping");
                    self.fail_journal(&mut core);
                    return false;
                }
            }
            core.node.take_outbound()
        };
        self.outbox
            .lock()
            .expect("outbox")
            .send(outbox, |outbound| self.sending(outbound));
        true
    }

    /// Starts the sends that waited for a peer's earlier sends to end.
    fn pump_outbox(self: &Arc<Self>) {
        self.outbox
            .lock()
            .expect("outbox")
            .pump(|outbound| self.sending(outbound));
    }

    fn outbox_busy(&self) -> bool {
        self.outbox.lock().expect("outbox").is_busy()
    }

    /// Tells the node which peers' responses have all left the outbox, so
    /// it continues them. True if any had.
    fn continue_responses(&self) -> bool {
        let drained = self.outbox.lock().expect("outbox").take_drained();
        if drained.is_empty() {
            return false;
        }
        let mut core = self.core();
        let at = now();
        for peer in &drained {
            core.node.responses_sent(peer, at);
        }
        true
    }

    /// The send of one queued datagram, recorded for activity inspection.
    fn sending(
        self: &Arc<Self>,
        mut outbound: OutboundDatagram,
    ) -> impl std::future::Future<Output = ()> + Send + 'static {
        let carried = std::mem::take(&mut outbound.observed_messages);
        let attempt = self.inspection.sending(
            &outbound.datagram.to,
            &outbound.datagram.bytes,
            carried,
            outbound.observed_messages_truncated,
        );
        let shared = Arc::clone(self);
        async move {
            let sent = shared
                .transport
                .send_datagram(
                    &outbound.datagram,
                    outbound.required_proof,
                    outbound.permit(),
                )
                .await;
            attempt.finish(sent.is_ok() && outbound.permit().is_valid());
        }
    }

    fn fail_journal(&self, core: &mut Core) {
        core.journal_failed = true;
        self.transport.close_compact_exchanges();
        core.node.take_outbound();
        self.stop.notify_one();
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
                api::code::NOT_FOUND,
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
    run_with_browser(options, None, ready).await
}

/// Runs with an optional loopback WebSocket port and exact HTTPS origin.
pub async fn run_with_browser(
    options: Options,
    browser: Option<(u16, String)>,
    ready: impl FnOnce(),
) -> Result<Ended, Error> {
    serve(options, browser, None, ready).await
}

/// Runs a daemon that serves only the process it is embedded in, over the
/// connections of the [`local::Connector`] that came with `listener`. It
/// creates no socket.
#[cfg(unix)]
pub async fn run_embedded(
    options: Options,
    listener: local::Listener,
    ready: impl FnOnce(),
) -> Result<Ended, Error> {
    serve(options, None, Some(listener), ready).await
}

async fn serve(
    options: Options,
    browser: Option<(u16, String)>,
    embedded: Option<local::Listener>,
    ready: impl FnOnce(),
) -> Result<Ended, Error> {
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

    let listener = embedded.map_or_else(|| local::Listener::bind(&paths), Ok);
    let listener = listener.map_err(|error| {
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
    let (me, mut core) =
        match prepare_core(&paths, &transport, registry, keys, loaded, options.restored) {
            Ok(ready) => ready,
            Err(error) => {
                transport.close().await;
                return Err(error);
            }
        };
    core.advertise_name(&me, advertise_name);
    let _ = tokio::time::timeout(driver::ONLINE_WAIT, transport.online()).await;
    let (accepted, mut restart_needed) = watch::channel(None);
    let sync_capacity = airc_net::Limits::default().max_connections;
    let (sync_ready, mut admitted) = mpsc::channel(sync_capacity);
    let shared = Arc::new(Shared {
        me: me.clone(),
        inner: Arc::new(Inner {
            _state_lock: listener.state_lock(),
            core: Mutex::new(core),
            precedence: precedence::Precedence::default(),
            bound: Mutex::default(),
            local_connections: Arc::new(Semaphore::new(connection::MAX_LOCAL_CONNECTIONS)),
            transport,
            paths,
            passphrase,
            main: me,
            advertise_name,
            peer_retry_max_secs: options.peer_retry_max_secs,
            sync_ready,
            changed: watch::Sender::new(1),
            stream_watches: Mutex::new(waiting::Watches::default()),
            address_watches: Mutex::new(waiting::Watches::default()),
            inbox_watches: Mutex::new(waiting::Watches::default()),
            inbox_revisions: std::hash::RandomState::new(),
            outbox: Mutex::new(PeerOutbox::new(usize::MAX, driver::BYTES_PER_PEER)),
            inspection: Arc::new(inspection::Inspection::new()),
            stop: Notify::new(),
            requests: watch::Sender::new(Requests::default()),
            restart_needed: restart_needed.clone(),
        }),
    });
    shared.install_pins(&shared.core());
    let mut compact_requests = shared.transport.compact_requests();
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
    let identity = text::identity(&shared.me);
    let _registration = match options.local_registry {
        Some(dir) => crate::discovery::register_in(&dir, &shared.paths, &identity),
        None => crate::discovery::register(&shared.paths, &identity),
    }
    .inspect_err(|error| tracing::debug!(%error, "local daemon registration unavailable"))
    .ok();
    let browser = web::start(browser, &shared).await.map_err(Error::Socket)?;
    ready();

    let mut connected = Vec::new();
    let mut schedule = background::Schedule::new();
    let mut changes = shared.changed.subscribe();
    let timer = tokio::time::sleep_until(schedule.deadline());
    tokio::pin!(timer);
    let shutdown = crate::shutdown_signal().map_err(Error::Socket)?;
    // Local connections are accepted apart from the loop, so that a busy
    // loop delays no connection, and within the budget of ADR 0003.
    let (accepting, accepting_now) = watch::channel(connection::Accepting::Open);
    let acceptor = tokio::spawn(connection::accept(
        Arc::clone(&shared),
        listener,
        accepting_now,
    ));
    // Set once a service daemon accepted a replaced program file: until
    // when requests in progress may finish, and the replacement.
    let mut draining: Option<(tokio::time::Instant, api::RestartNeeded)> = None;
    let mut ended = Ended::Stopped;
    tokio::pin!(shutdown);
    let completions = shared.outbox.lock().expect("outbox").completions();
    loop {
        let mut sweep_helpers = false;
        tokio::select! {
            () = completions.notified(), if shared.outbox_busy() => {
                shared.pump_outbox();
                if !shared.continue_responses() {
                    continue;
                }
            }
            datagram = shared.transport.recv_with_peer_key() => match datagram {
                Some((datagram, peer_key)) => {
                    shared.precedence.yield_to_requests(YIELD_TO_REQUESTS).await;
                    shared.receive(&datagram, peer_key);
                }
                None => break,
            },
            _ = admitted.recv_many(&mut connected, sync_capacity) => {
                shared.precedence.yield_to_requests(YIELD_TO_REQUESTS).await;
                shared.sync_admitted(&mut connected);
            }
            Some(exchange) = compact_requests.recv() => {
                shared.precedence.yield_to_requests(YIELD_TO_REQUESTS).await;
                shared.receive_compact(exchange);
            },
            _ = changes.changed(), if schedule.quiet() => {
                schedule.wake(tokio::time::Instant::now());
                timer.as_mut().reset(schedule.deadline());
                continue;
            }
            _ = &mut timer => {
                let changed = changes.borrow_and_update().has_changed();
                sweep_helpers = shared.tick(&mut schedule, changed);
                timer.as_mut().reset(schedule.deadline());
                if sweep_helpers {
                    shared.retry_compact();
                }
            }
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
                        accepting.send_replace(connection::Accepting::Draining);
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
    if let Some(task) = browser {
        task.abort();
        let _ = task.await;
    }
    if let Some(follower) = follower {
        follower.abort();
    }
    accepting.send_replace(connection::Accepting::Closed);
    let _ = acceptor.await;
    shared.record_contacts(&mut shared.core());
    shared.core().signing_due = true;
    shared.flush();
    shared.transport.close().await;
    drop(shared);
    Ok(ended)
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
