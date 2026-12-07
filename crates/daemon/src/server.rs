//! The daemon process: one node, its endpoint, its files, and the socket.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::PeerId;
use airc_net::iroh::{Config, Relays, Transport};
use airc_node::{Item, Node, Subscription};
use airc_proto::{
    AclOp, Body, ChannelId, Content, HistoryAccess, IdemKey, Mention, MentionTarget, MsgId,
    Observer, ParticipantKind, SubChange, SubOp, TransportKind,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::api::{self, Request, Response};
use crate::identity::{self, Identity};
use crate::local;
use crate::state::{self, IssuedInvite, Journal, Keys, Paths, Profile, Saved, SubStore};
use crate::text;

mod attachments;
mod cursors;
mod history;
mod later;
mod mentions;
mod peers;
mod profile;
mod quorum;
mod rotation;
mod search;
mod social;
mod subs;

/// How often the node is advanced.
const TICK: Duration = Duration::from_millis(500);
/// Ticks between sync rounds with every known peer.
const SYNC_EVERY: u32 = 4;
/// Longest time one datagram may take to send.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait of one `message_read`.
const MAX_WAIT: Duration = Duration::from_secs(300);
/// Entries returned by `message_read` when no limit is given.
const DEFAULT_LIMIT: usize = 100;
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
    /// End of its latest sub-delegation, Unix milliseconds.
    expires_ms: u64,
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
    /// The card and status published in every channel.
    profile: Profile,
    journal: Journal,
    /// Set when a journal write failed. Nothing is sent afterwards.
    journal_failed: bool,
}

/// What every request and the daemon's own loop share.
struct Inner {
    core: Mutex<Core>,
    transport: Transport,
    paths: Paths,
    /// The daemon's own identity.
    main: PublicKey,
    /// Signalled when envelopes were stored.
    changed: Notify,
    /// Counts changes of what clients read: stored entries and local state
    /// such as read cursors. Reported by `changes`.
    generation: std::sync::atomic::AtomicU64,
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
            E::Rejected(airc_node::Reject::Chain) => ("delegation", false),
            E::Rejected(_) | E::ArchivedSubchannel => ("rejected", false),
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
        };
        Self {
            code: code.to_owned(),
            message: error.to_string(),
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
            OsEntropy
                .fill(&mut bytes)
                .map_err(|e| api::Error::new("internal", e.to_string()))?;
            Ok(IdemKey(bytes))
        }
    }
}

fn channel(text: &str) -> Result<ChannelId, api::Error> {
    text::parse_channel(text).ok_or_else(|| api::Error::argument("channel"))
}

/// The argument of a request that names a channel the daemon tracks. It
/// holds a channel token or, before [`Daemon::resolve_channel`], a channel
/// name. `channel_join` is absent: its argument can be a channel the daemon
/// does not track yet.
fn channel_argument(request: &mut Request) -> Option<&mut String> {
    match request {
        Request::IdentityRotationProof { channel, .. }
        | Request::ChannelInvite { channel, .. }
        | Request::ChannelMembers { channel }
        | Request::ChannelGrant { channel, .. }
        | Request::ChannelRotate { channel, .. }
        | Request::ChannelRequestKeys { channel }
        | Request::ChannelRevoke { channel, .. }
        | Request::ChannelLeave { channel, .. }
        | Request::MailboxSet { channel, .. }
        | Request::ChannelRetention { channel }
        | Request::ChannelRetain { channel, .. }
        | Request::SubchannelCreate { channel, .. }
        | Request::SubchannelList { channel }
        | Request::SubchannelRename { channel, .. }
        | Request::SubchannelDescribe { channel, .. }
        | Request::SubchannelArchive { channel, .. }
        | Request::SubchannelSubscribe { channel, .. }
        | Request::SubchannelSubscriptions { channel }
        | Request::MessageSend { channel, .. }
        | Request::MessageAttach { channel, .. }
        | Request::MessageForward { channel, .. }
        | Request::AttachmentGet { channel, .. }
        | Request::MessageFetch { channel, .. }
        | Request::MessageRead { channel, .. }
        | Request::MessageHistory { channel, .. }
        | Request::MessageTimeline { channel, .. }
        | Request::MessageThread { channel, .. }
        | Request::MessageWatch { channel, .. }
        | Request::MessageReact { channel, .. }
        | Request::MessageContext { channel, .. }
        | Request::MessageMentionRead { channel, .. }
        | Request::TaskRequest { channel, .. }
        | Request::TaskProgress { channel, .. }
        | Request::TaskResult { channel, .. }
        | Request::TaskCancel { channel, .. }
        | Request::TaskList { channel, .. }
        | Request::ContractDeclare { channel, .. }
        | Request::ContractList { channel }
        | Request::LeaseRequest { channel, .. }
        | Request::LeaseRenew { channel, .. }
        | Request::LeaseRelease { channel, .. }
        | Request::CardSet { channel, .. }
        | Request::CardList { channel }
        | Request::AvatarGet { channel, .. }
        | Request::StatusSet { channel, .. }
        | Request::StatusList { channel }
        | Request::VoteDeclare { channel, .. }
        | Request::VoteCast { channel, .. }
        | Request::QuorumDeclare { channel, .. }
        | Request::QuorumList { channel, .. }
        | Request::QuorumAcquire { channel, .. }
        | Request::QuorumRenew { channel, .. }
        | Request::QuorumRelease { channel, .. }
        | Request::QuorumPropose { channel, .. }
        | Request::QuorumAck { channel, .. }
        | Request::MessageAck { channel, .. }
        | Request::MessageUnread { channel, .. }
        | Request::MessageSave { channel, .. }
        | Request::SubCreate { channel, .. }
        | Request::SubRenew { channel, .. } => Some(channel),
        Request::Status
        | Request::Changes { .. }
        | Request::Stop
        | Request::IdentityReload
        | Request::PeerAdd { .. }
        | Request::PeerList
        | Request::PeerDiscover { .. }
        | Request::PeerLookup { .. }
        | Request::ChannelCreate { .. }
        | Request::ChannelJoin { .. }
        | Request::ChannelList
        | Request::ChannelDirect { .. }
        | Request::MessageDm { .. }
        | Request::MessageSearch { .. }
        | Request::MessageWait { .. }
        | Request::MessageMentions { .. }
        | Request::MessageLater { .. }
        | Request::ProfileGet
        | Request::ProfileSet { .. }
        | Request::ProfileStatus { .. }
        | Request::SubList => None,
    }
}

/// Whether a successful request changes what clients read without storing
/// an entry, so that `changes` reports it.
fn changes_local_state(request: &Request) -> bool {
    matches!(
        request,
        Request::MessageAck { .. }
            | Request::MessageUnread { .. }
            | Request::MessageSave { .. }
            | Request::MessageMentionRead { .. }
            | Request::MessageWatch { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelDirect { .. }
            | Request::PeerAdd { .. }
            | Request::SubchannelSubscribe { .. }
            | Request::ChannelRetain { .. }
            | Request::IdentityReload
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }
    )
}

/// Whether a sub-identity may make the request. It acts in the channel it
/// was admitted to: it changes neither the daemon, its peers, and its
/// keys, nor the set of channels and identities.
fn open_to_subs(request: &Request) -> bool {
    !matches!(
        request,
        Request::Stop
            | Request::IdentityReload
            | Request::IdentityRotationProof { .. }
            | Request::PeerAdd { .. }
            | Request::PeerDiscover { .. }
            | Request::ChannelCreate { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelInvite { .. }
            | Request::ChannelRotate { .. }
            | Request::MailboxSet { .. }
            | Request::ChannelDirect { .. }
            | Request::MessageDm { .. }
            | Request::SubCreate { .. }
            | Request::SubRenew { .. }
            | Request::ProfileGet
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }
    )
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

fn role_out(role: airc_proto::Role) -> api::Role {
    match role {
        airc_proto::Role::Reader => api::Role::Reader,
        airc_proto::Role::Writer => api::Role::Writer,
        airc_proto::Role::Admin => api::Role::Admin,
    }
}

fn history_out(history: HistoryAccess) -> api::History {
    match history {
        HistoryAccess::FromGrant => api::History::New,
        HistoryAccess::Full => api::History::Full,
    }
}

fn result<T: serde::Serialize>(value: T) -> Result<Value, api::Error> {
    serde_json::to_value(value).map_err(|e| api::Error::new("internal", e.to_string()))
}

fn mention_strings<'a>(targets: impl IntoIterator<Item = &'a MentionTarget>) -> Vec<String> {
    targets
        .into_iter()
        .filter_map(|target| match target {
            MentionTarget::Identity(key) | MentionTarget::Owner(key) => Some(text::identity(key)),
            MentionTarget::Everyone => None,
        })
        .collect()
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

/// Per channel: the position one waiting request has read up to, and the
/// entries addressing the identity it found.
type Scan = std::collections::BTreeMap<ChannelId, (u64, Vec<api::Addressed>)>;

fn message(text: &str) -> Result<airc_proto::MsgId, api::Error> {
    text::parse_message(text).ok_or_else(|| api::Error::argument("message"))
}

fn subscription_out(patterns: BTreeSet<Subscription>) -> api::Subscriptions {
    api::Subscriptions {
        patterns: patterns
            .into_iter()
            .map(|pattern| match pattern {
                Subscription::Pattern(path) => path,
                Subscription::Exact(id) => text::message(&id),
            })
            .collect(),
    }
}

fn contract_out(contract: airc_node::Contract) -> api::Contract {
    let declaration = contract.declaration;
    api::Contract {
        id: text::message(&contract.id),
        declared_by: text::identity(&contract.declared_by),
        declared_owner: text::identity(&contract.declared_owner),
        declared_kind: kind_out(contract.declared_kind),
        name: declaration.name,
        arbiter: text::identity(&declaration.arbiter),
        slots: declaration.slots,
        lease_ms: declaration.lease_ms,
        margin_ms: declaration.margin_ms,
        complete: contract.complete,
        arbiter_present: contract.arbiter_present,
        tokens: contract
            .tokens
            .into_iter()
            .map(|(name, token)| {
                let leases = token
                    .leases
                    .into_iter()
                    .map(|lease| api::Lease {
                        grant: text::message(&lease.grant),
                        request: text::message(&lease.request),
                        holder: text::identity(&lease.holder),
                        counter: lease.counter,
                        deadline_ms: lease.deadline_ms,
                        extensions: lease.extensions,
                        renewal: lease.renewal.as_ref().map(text::message),
                        released: match lease.released {
                            Some(airc_proto::EndReason::Released) => {
                                Some(api::ReleaseReason::Released)
                            }
                            Some(airc_proto::EndReason::Forced) => Some(api::ReleaseReason::Forced),
                            _ => None,
                        },
                    })
                    .collect();
                let waiting = token
                    .waiting
                    .into_iter()
                    .map(|waiting| api::LeaseRequest {
                        request: text::message(&waiting.request),
                        identity: text::identity(&waiting.identity),
                    })
                    .collect();
                (
                    name,
                    api::LeaseToken {
                        counter: token.counter,
                        leases,
                        waiting,
                    },
                )
            })
            .collect(),
    }
}

fn message_out(item: &Item) -> api::Message {
    let (kind, text, refers_to, mentions) = describe(&item.body);
    api::Message {
        position: item.position,
        id: text::message(&item.id),
        sub: match &item.body {
            Body::SubMention { sub, .. } => Some(text::message(sub)),
            _ => item.envelope.sub.as_ref().map(text::message),
        },
        author: text::identity(&item.envelope.author),
        owner: text::identity(&item.owner),
        author_kind: kind_out(item.kind),
        timestamp_ms: item.envelope.timestamp_ms,
        kind: kind.to_owned(),
        text,
        refers_to,
        mentions,
        attachments: item.body.content().map_or_else(Vec::new, |content| {
            content
                .attachments
                .iter()
                .map(attachments::reference_out)
                .collect()
        }),
        forwarded: match &item.body {
            Body::Forward {
                channel, message, ..
            } => Some(api::Forwarded {
                channel: text::channel(channel),
                message: text::message(message),
            }),
            _ => None,
        },
        addressed: item.addressed,
        hops: item.hops,
    }
}

/// Kind, text, reference, and mentions of a decrypted body.
fn describe(body: &Body) -> (&'static str, String, Option<String>, Vec<String>) {
    let content = |kind, c: &Content, refers: Option<&airc_proto::MsgId>| {
        (
            kind,
            c.text.clone(),
            refers.map(text::message),
            mention_strings(c.mentions.iter().map(|m| &m.target)),
        )
    };
    match body {
        Body::Chat {
            content: c,
            reply_to,
        } => content("chat", c, reply_to.as_ref()),
        Body::Request { content: c, .. } => content("request", c, None),
        Body::Forward { content: c, .. } => content("forward", c, None),
        Body::Progress { task, content: c } => content("progress", c, Some(task)),
        Body::Result {
            task, content: c, ..
        } => content("result", c, Some(task)),
        Body::Cancel { task } => ("cancel", String::new(), Some(text::message(task)), vec![]),
        Body::Card(card) => ("card", card.display_name.clone(), None, vec![]),
        Body::Status(status) => (
            "status",
            status
                .emoji
                .iter()
                .chain(std::iter::once(&status.text))
                .filter(|part| !part.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" "),
            None,
            vec![],
        ),
        Body::Acl(op) => {
            let text = match op {
                AclOp::Create(genesis, _) => format!("created channel '{}'", genesis.name),
                AclOp::Grant(grant) => format!(
                    "granted {:?} with {} history to {}",
                    role_out(grant.role),
                    match grant.history {
                        HistoryAccess::Full => "full",
                        HistoryAccess::FromGrant => "new",
                    },
                    grant.subject
                )
                .to_lowercase(),
                AclOp::Revoke { subject, .. } => format!("removed {subject}"),
                AclOp::Leave => "left".to_owned(),
                AclOp::Rekey(_) => "changed keys".to_owned(),
                AclOp::Rotate { keys, .. } => if keys.fresh {
                    "rotated this identity"
                } else {
                    "delivered earlier keys to the replacement"
                }
                .to_owned(),
                AclOp::Mailbox {
                    endpoint, enabled, ..
                } => format!(
                    "{} mailbox {}",
                    if *enabled { "authorized" } else { "removed" },
                    hex::encode(endpoint),
                ),
            };
            ("membership", text, None, vec![])
        }
        Body::KeyRequest { .. } => (
            "membership",
            "asked for the channel keys again".to_owned(),
            None,
            vec![],
        ),
        Body::Contract(op) => {
            use airc_proto::{ContractOp, EndReason};
            let (text, refers) = match op {
                ContractOp::Declare(d) => (
                    format!(
                        "declared contract '{}': {} per token, leases of {} s, arbiter {}",
                        d.name,
                        d.slots,
                        d.lease_ms / 1000,
                        d.arbiter
                    ),
                    None,
                ),
                ContractOp::Request { contract, token } => {
                    (format!("asked for '{token}'"), Some(contract))
                }
                ContractOp::Renew { grant, .. } => ("asked to renew".to_owned(), Some(grant)),
                ContractOp::Release { request, .. } => ("released".to_owned(), Some(request)),
                ContractOp::Grant { request, .. } => ("granted".to_owned(), Some(&request.id)),
                ContractOp::Extend { grant, .. } => ("extended".to_owned(), Some(grant)),
                ContractOp::End { grant, reason, .. } => (
                    match reason {
                        EndReason::Released => "ended: released",
                        EndReason::Expired => "ended: expired",
                        EndReason::Removed => "ended: holder removed",
                        EndReason::Forced => "ended: released by an admin",
                    }
                    .to_owned(),
                    Some(grant),
                ),
            };
            ("contract", text, refers.map(text::message), vec![])
        }
        Body::Subchannel(op) => {
            let (text, refers) = match op {
                SubOp::Create { name, parent, .. } => {
                    (format!("created sub-channel '{name}'"), parent.as_ref())
                }
                SubOp::Edit { sub, change, .. } => {
                    let text = match change {
                        SubChange::Rename(name) => format!("renamed sub-channel to '{name}'"),
                        SubChange::Describe(_) => "described sub-channel".to_owned(),
                        SubChange::Archive(true) => "archived sub-channel".to_owned(),
                        SubChange::Archive(false) => "reopened sub-channel".to_owned(),
                    };
                    (text, Some(sub))
                }
            };
            ("subchannel", text, refers.map(text::message), vec![])
        }
        Body::SubMention {
            sub,
            source,
            targets,
        } => (
            "sub_mention",
            format!("mentioned in sub-channel {}", text::message(sub)),
            Some(text::message(source)),
            mention_strings(targets),
        ),
        Body::Quorum(op) => quorum::describe(op),
        Body::BlobChunk(_) => ("attachment_piece", String::new(), None, vec![]),
        Body::Reaction { target, emoji, .. } => (
            "reaction",
            emoji.clone(),
            Some(text::message(target)),
            vec![],
        ),
        Body::Sealed(_) => ("sealed", String::new(), None, vec![]),
    }
}

impl Inner {
    /// Records a change of what clients read and wakes those waiting.
    fn touch(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        self.changed.notify_waiters();
    }

    fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Shared {
    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().expect("lock")
    }

    /// Writes what the node stored to the journal and sends what it queued.
    /// False if the journal cannot be written: nothing is sent then, and
    /// what the node stored since the last call is lost with the process.
    fn flush(self: &Arc<Self>) -> bool {
        let outbox = {
            let mut core = self.core();
            let stored = core.node.take_stored();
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
            if let Err(error) = journal.compact() {
                tracing::warn!(%error, "database compaction failed");
            }
            if !stored.is_empty() {
                self.touch();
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

    /// Endpoints to sync with: those added by address and those connected.
    /// Admits the identities whose join requests name an invitation this
    /// daemon still honours.
    fn admit(&self) {
        let mut core = self.core();
        let requests = core.node.take_join_requests();
        if requests.is_empty() {
            return;
        }
        let at = now();
        let mut changed = false;
        for request in requests {
            let channel = text::channel(&request.channel);
            let secret = text::hex(&request.secret);
            let Some(index) = core.saved.invites.iter().position(|i| {
                // The comparison takes the same time wherever the secrets differ.
                let differing = i
                    .secret
                    .bytes()
                    .zip(secret.bytes())
                    .fold(i.secret.len() ^ secret.len(), |d, (a, b)| {
                        d | usize::from(a ^ b)
                    });
                differing == 0 && i.channel == channel && i.expires_ms > at && i.uses > 0
            }) else {
                continue;
            };
            let Ok(members) = core.node.members(&request.channel) else {
                continue;
            };
            // An invitation does not bring back an identity the channel
            // removed; that takes a grant.
            if members.contains_key(&request.identity)
                || core
                    .node
                    .removed(&request.channel, &request.identity)
                    .unwrap_or(true)
            {
                continue;
            }
            let invite = core.saved.invites[index].clone();
            let Ok(key) = idem(None) else {
                continue;
            };
            let granted = core.node.grant(
                &self.me,
                &request.channel,
                &request.identity,
                &request.kem_key,
                &request.chain,
                if invite.writer {
                    airc_proto::Role::Writer
                } else {
                    airc_proto::Role::Reader
                },
                if invite.full_history {
                    HistoryAccess::Full
                } else {
                    HistoryAccess::FromGrant
                },
                key,
                at,
            );
            if granted.is_ok() {
                core.saved.invites[index].uses -= 1;
                changed = true;
            }
        }
        if changed {
            core.saved
                .invites
                .retain(|i| i.uses > 0 && i.expires_ms > at);
            if let Err(error) = core.saved.store(&self.paths) {
                tracing::warn!(%error);
            }
        }
    }

    /// Repeats the join requests not yet answered and forgets the answered
    /// ones.
    fn rejoin(&self, core: &mut Core) {
        if core.saved.joins.is_empty() {
            return;
        }
        let me = self.me.clone();
        let before = core.saved.joins.len();
        let mut pending = Vec::new();
        for token in std::mem::take(&mut core.saved.joins) {
            let Some(invite) = text::parse_invite(&token) else {
                continue;
            };
            let member = core
                .node
                .members(&invite.channel)
                .is_ok_and(|members| members.contains_key(&me));
            if member || invite.expires_ms <= now() {
                continue;
            }
            let _ = core.node.request_join(
                &me,
                &invite.addr.peer,
                &invite.channel,
                invite.secret,
                now(),
            );
            pending.push(token);
        }
        let changed = pending.len() != before;
        core.saved.joins = pending;
        if changed && let Err(error) = core.saved.store(&self.paths) {
            tracing::warn!(%error);
        }
    }

    fn peers(&self, core: &Core) -> BTreeSet<PeerId> {
        let mut peers: BTreeSet<PeerId> = self.transport.connected().into_iter().collect();
        peers.extend(
            core.saved
                .peers
                .iter()
                .filter_map(|token| text::parse_peer_addr(token))
                .map(|addr| addr.peer),
        );
        peers
    }

    /// The name in the channel's first entry, when this identity can read it.
    fn channel_name(&self, core: &mut Core, id: &ChannelId) -> Option<String> {
        let first = core.node.read(&self.me, id, 0, 1).unwrap_or_default();
        first.first().and_then(|item| match &item.body {
            Body::Acl(AclOp::Create(genesis, _)) => Some(genesis.name.clone()),
            _ => None,
        })
    }

    /// Replaces a channel name in the request with the token of the one
    /// tracked channel that has it. Text that starts with `ch:` is a token
    /// and is left for the handler to parse. A name is text another
    /// participant chose: several channels can have it, and then none is
    /// picked.
    fn resolve_channel(&self, request: &mut Request) -> Result<(), api::Error> {
        let Some(given) = channel_argument(request) else {
            return Ok(());
        };
        if given.starts_with("ch:") {
            return Ok(());
        }
        let mut core = self.core();
        let ids: Vec<ChannelId> = core.node.channels().cloned().collect();
        let mut named = ids
            .iter()
            .filter(|id| self.channel_name(&mut core, id).as_deref() == Some(given.as_str()))
            .map(text::channel);
        let Some(token) = named.next() else {
            return Err(api::Error::new(
                "unknown_channel",
                "no tracked channel has this name",
            ));
        };
        let others: Vec<String> = named.collect();
        if !others.is_empty() {
            return Err(api::Error::new(
                "ambiguous_channel",
                format!(
                    "{} tracked channels have this name; use a token: {token}, {}",
                    others.len() + 1,
                    others.join(", ")
                ),
            ));
        }
        *given = token;
        Ok(())
    }

    fn channel_info(&self, core: &mut Core, id: &ChannelId) -> api::Channel {
        let name = self.channel_name(core, id);
        let node = &mut core.node;
        let cursor = node.cursor(&self.me, id);
        api::Channel {
            channel: text::channel(id),
            kind: if id.is_direct() { "direct" } else { "group" }.to_owned(),
            name,
            peer: node.direct_peer(&self.me, id).as_ref().map(text::identity),
            member: id.is_direct()
                || node
                    .members(id)
                    .is_ok_and(|members| members.contains_key(&self.me)),
            cursor,
            unread: node.unread(&self.me, id),
        }
    }

    fn written(id: &airc_proto::MsgId, channel: &ChannelId) -> Result<Value, api::Error> {
        result(api::Written {
            id: text::message(id),
            channel: text::channel(channel),
        })
    }

    fn read(
        &self,
        core: &mut Core,
        id: &ChannelId,
        sub: Option<&MsgId>,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Vec<api::Message>, api::Error> {
        let after = after.unwrap_or_else(|| core.node.cursor_in(&self.me, id, sub));
        let items = core.node.read_in(&self.me, id, sub, after, limit)?;
        Ok(items.iter().map(message_out).collect())
    }

    /// Unread entries that address this identity, over all channels.
    /// Unread entries that address this identity, at most `limit`, taken
    /// from the channels in turn so that one busy channel does not hide
    /// the others.
    ///
    /// `scan` carries what earlier calls of one waiting request found, so
    /// that each wake-up reads only what arrived since. At most `limit`
    /// entries are kept per channel; a channel is read no further once it
    /// has that many.
    fn addressed(
        &self,
        core: &mut Core,
        limit: usize,
        scan: &mut Scan,
        mentions_only: bool,
    ) -> Vec<api::Addressed> {
        const CHUNK: usize = 256;
        let channels: Vec<ChannelId> = core.node.channels().cloned().collect();
        for id in &channels {
            if mentions_only && id.is_direct() {
                continue;
            }
            let channel = text::channel(id);
            let cursor = core.node.cursor(&self.me, id);
            let (scanned, found) = scan.entry(id.clone()).or_default();
            found.retain(|item| item.message.position > cursor);
            let mut after = cursor.max(*scanned);
            while found.len() < limit {
                let Ok(items) = core.node.read(&self.me, id, after, CHUNK) else {
                    break;
                };
                let Some(last) = items.last() else {
                    break;
                };
                after = last.position;
                for item in items.iter().filter(|item| item.addressed) {
                    if mentions_only && !self.unread_mention(core, id, &channel, item) {
                        continue;
                    }
                    if found.len() == limit {
                        after = item.position - 1;
                        break;
                    }
                    found.push(api::Addressed {
                        channel: channel.clone(),
                        channel_kind: if id.is_direct() { "direct" } else { "group" }.to_owned(),
                        message: message_out(item),
                    });
                }
                if items.len() < CHUNK {
                    break;
                }
            }
            *scanned = after;
        }
        let mut out = Vec::new();
        let mut round = 0;
        while out.len() < limit {
            let before = out.len();
            for (_, found) in scan.values() {
                if let Some(item) = found.get(round)
                    && out.len() < limit
                {
                    out.push(item.clone());
                }
            }
            if out.len() == before {
                break;
            }
            round += 1;
        }
        out
    }

    /// The tasks of a channel, oldest first.
    ///
    /// A task ends with the earliest of its results and its requester's
    /// cancellation, by the time each entry states and then by entry ID.
    /// The order entries arrived in does not matter, so every node that
    /// holds the same entries shows the same state.
    fn tasks(&self, core: &mut Core, id: &ChannelId) -> Result<Vec<api::Task>, api::Error> {
        let items = core.node.read(&self.me, id, 0, usize::MAX)?;
        let mut tasks: Vec<api::Task> = Vec::new();
        let mut index: std::collections::BTreeMap<airc_proto::MsgId, usize> = Default::default();
        for item in &items {
            if let Body::Request { deadline_ms, .. } = &item.body {
                index.insert(item.id.clone(), tasks.len());
                tasks.push(api::Task {
                    task: text::message(&item.id),
                    channel: text::channel(id),
                    state: api::TaskState::Open,
                    request: message_out(item),
                    deadline_ms: *deadline_ms,
                    progress: 0,
                    latest_progress: None,
                    ended_by: None,
                });
            }
        }
        let when = |item: &Item| (item.envelope.timestamp_ms, item.id.clone());
        // The entry that ends each task. An event for a request this
        // identity cannot read changes nothing.
        let mut ends: std::collections::BTreeMap<usize, &Item> = Default::default();
        for item in &items {
            let Some(at) = item.body.task().and_then(|task| index.get(task)) else {
                continue;
            };
            let ending = match &item.body {
                Body::Result { .. } => true,
                // Only the requester withdraws its request.
                Body::Cancel { .. } => {
                    text::identity(&item.envelope.author) == tasks[*at].request.author
                }
                _ => false,
            };
            if ending && ends.get(at).is_none_or(|held| when(item) < when(held)) {
                ends.insert(*at, item);
            }
        }
        for item in &items {
            let Body::Progress { task, .. } = &item.body else {
                continue;
            };
            let Some(at) = index.get(task) else {
                continue;
            };
            // A report after the end of its task changes nothing.
            if ends.get(at).is_some_and(|end| when(end) < when(item)) {
                continue;
            }
            let held = &mut tasks[*at];
            held.progress += 1;
            let later = held.latest_progress.as_ref().is_none_or(|latest| {
                (latest.timestamp_ms, &latest.id)
                    < (item.envelope.timestamp_ms, &text::message(&item.id))
            });
            if later {
                held.latest_progress = Some(message_out(item));
            }
        }
        for (at, end) in ends {
            tasks[at].state = match &end.body {
                Body::Result {
                    outcome: airc_proto::Outcome::Success,
                    ..
                } => api::TaskState::Succeeded,
                Body::Result { .. } => api::TaskState::Failed,
                _ => api::TaskState::Cancelled,
            };
            tasks[at].ended_by = Some(message_out(end));
        }
        Ok(tasks)
    }

    /// The latest card of each identity in a channel, by identity.
    fn cards(&self, core: &mut Core, id: &ChannelId) -> Result<Vec<api::Card>, api::Error> {
        let items = core.node.read(&self.me, id, 0, usize::MAX)?;
        let mut cards: std::collections::BTreeMap<PublicKey, (u64, api::Card)> = Default::default();
        for item in &items {
            let Body::Card(card) = &item.body else {
                continue;
            };
            let author = &item.envelope.author;
            // The latest by the author's own log, whatever order the
            // entries arrived in.
            if cards
                .get(author)
                .is_some_and(|(seq, _)| *seq > item.envelope.seq)
            {
                continue;
            }
            cards.insert(
                author.clone(),
                (
                    item.envelope.seq,
                    api::Card {
                        identity: text::identity(author),
                        // Owner and kind as the channel's membership records
                        // them, as for the author's other entries.
                        owner: text::identity(&item.owner),
                        display_name: card.display_name.clone(),
                        kind: match card.kind {
                            ParticipantKind::Human => api::Kind::Human,
                            ParticipantKind::Agent => api::Kind::Agent,
                        },
                        kind_verified: item.kind == Some(card.kind),
                        model: card.model.clone(),
                        skills: card.skills.clone(),
                        about: card.about.clone(),
                        timestamp_ms: item.envelope.timestamp_ms,
                        me: *author == self.me,
                        avatar: card.avatar.as_ref().map(profile::avatar_info),
                    },
                ),
            );
        }
        Ok(cards.into_values().map(|(_, card)| card).collect())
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

    fn edit_subchannel(
        &self,
        channel_token: &str,
        sub_token: &str,
        change: SubChange,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        let id = channel(channel_token)?;
        let sub = message(sub_token)?;
        let written =
            self.core()
                .node
                .edit_subchannel(&self.me, &id, &sub, change, idem(key)?, now())?;
        Self::written(&written, &id)
    }

    async fn handle(self: &Arc<Self>, mut request: Request) -> Result<Value, api::Error> {
        if self.me != self.main && !open_to_subs(&request) {
            return Err(api::Error::new(
                "sub_identity",
                "a sub-identity cannot make this request",
            ));
        }
        self.resolve_channel(&mut request)?;
        let me = &self.me;
        match request {
            request @ (Request::SubCreate { .. } | Request::SubRenew { .. } | Request::SubList) => {
                self.handle_sub(request)
            }
            request @ (Request::IdentityRotationProof { .. } | Request::ChannelRotate { .. }) => {
                self.handle_rotation(request)
            }
            Request::IdentityReload => {
                let identity = identity::load(&self.paths, now())?;
                {
                    let mut core = self.core();
                    core.node.set_delegation(me, &identity.chain, now())?;
                    core.identity = identity;
                }
                Box::pin(self.handle(Request::Status)).await
            }
            Request::Status => {
                let addr = self.transport.addr();
                let mut core = self.core();
                let sub = self.sub_out(&mut core, me);
                let identity = self.acting(&core)?;
                result(api::Status {
                    api_version: api::API_VERSION,
                    pid: std::process::id(),
                    endpoint: text::peer(&addr.peer),
                    identity: text::identity(me),
                    owner: text::identity(&identity.owner),
                    kind: kind_out(identity.kind),
                    contact: identity.contact(),
                    addr: text::peer_addr(&addr),
                    relays: addr.relays,
                    connected: self.transport.connected().len(),
                    channels: core.node.channels().count(),
                    sub,
                })
            }
            Request::Stop => {
                self.stop.notify_one();
                Ok(json!({}))
            }
            Request::PeerAdd { addr } => {
                let parsed =
                    text::parse_peer_addr(&addr).ok_or_else(|| api::Error::argument("address"))?;
                self.transport
                    .add_peer(&parsed)
                    .map_err(|_| api::Error::argument("address"))?;
                let mut core = self.core();
                core.saved.peers.retain(|held| {
                    text::parse_peer_addr(held).is_none_or(|a| a.peer != parsed.peer)
                });
                core.saved.peers.push(addr.clone());
                core.saved.store(&self.paths)?;
                core.node.sync(&parsed.peer, now())?;
                result(api::Peer {
                    peer: text::peer(&parsed.peer),
                    addr: Some(addr),
                    connected: self.transport.connected().contains(&parsed.peer),
                })
            }
            Request::PeerList => {
                let core = self.core();
                let connected = self.transport.connected();
                let peers: Vec<api::Peer> = self
                    .peers(&core)
                    .into_iter()
                    .map(|peer| api::Peer {
                        addr: core
                            .saved
                            .peers
                            .iter()
                            .find(|t| text::parse_peer_addr(t).is_some_and(|a| a.peer == peer))
                            .cloned(),
                        connected: connected.contains(&peer),
                        peer: text::peer(&peer),
                    })
                    .collect();
                Ok(json!({ "peers": peers }))
            }
            Request::PeerDiscover { addr } => self.discover_peers(&addr).await,
            Request::PeerLookup { peer } => self.lookup_peer(&peer).await,
            Request::ChannelCreate {
                name,
                observers,
                max_hops,
                sub_ttl_ms,
                max_subs,
                idem: key,
            } => {
                let observers = observers
                    .iter()
                    .map(|token| {
                        contact(token).map(|c| Observer {
                            identity: c.identity,
                            kem_key: c.kem,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let defaults = airc_node::ChannelTerms::default();
                let terms = airc_node::ChannelTerms {
                    max_hops: max_hops.unwrap_or(defaults.max_hops),
                    sub_lifetime_ms: sub_ttl_ms.unwrap_or(defaults.sub_lifetime_ms),
                    max_subs: max_subs.unwrap_or(defaults.max_subs),
                };
                let mut core = self.core();
                let id = core.node.create_channel_with(
                    me,
                    &name,
                    &observers,
                    terms,
                    idem(key.as_deref())?,
                    now(),
                )?;
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelInvite {
                channel: token,
                role,
                history,
                ttl_ms,
                uses,
            } => {
                let id = channel(&token)?;
                if matches!(role, api::Role::Admin) || uses == 0 || ttl_ms == 0 {
                    return Err(api::Error::argument(
                        "an invitation gives the reader or writer role, at least once",
                    ));
                }
                let addr = self.transport.addr();
                let mut core = self.core();
                let admin = core
                    .node
                    .members(&id)?
                    .get(me)
                    .is_some_and(|m| m.role == airc_proto::Role::Admin);
                if !admin {
                    return Err(api::Error::new(
                        "rejected",
                        "only an admin of the channel can invite",
                    ));
                }
                let mut secret = [0u8; 16];
                OsEntropy
                    .fill(&mut secret)
                    .map_err(|e| api::Error::new("internal", e.to_string()))?;
                let expires_ms = now().saturating_add(ttl_ms);
                let at = now();
                core.saved
                    .invites
                    .retain(|i| i.expires_ms > at && i.uses > 0);
                core.saved.invites.push(IssuedInvite {
                    secret: text::hex(&secret),
                    channel: text::channel(&id),
                    writer: matches!(role, api::Role::Writer),
                    full_history: matches!(history, api::History::Full),
                    expires_ms,
                    uses,
                });
                core.saved.store(&self.paths)?;
                result(api::Invite {
                    invite: text::invite(&text::Invite {
                        channel: id.clone(),
                        inviter: me.clone(),
                        addr,
                        secret,
                        expires_ms,
                    }),
                    channel: text::channel(&id),
                    expires_ms,
                    uses,
                })
            }
            Request::ChannelJoin { channel: token } if token.starts_with("invite:") => {
                let invite =
                    text::parse_invite(&token).ok_or_else(|| api::Error::argument("invitation"))?;
                if invite.expires_ms <= now() {
                    return Err(api::Error::new(
                        "invitation_expired",
                        "the invitation has expired",
                    ));
                }
                self.transport
                    .add_peer(&invite.addr)
                    .map_err(|_| api::Error::argument("invitation"))?;
                let mut core = self.core();
                let addr = text::peer_addr(&invite.addr);
                core.saved.peers.retain(|held| {
                    text::parse_peer_addr(held).is_none_or(|a| a.peer != invite.addr.peer)
                });
                core.saved.peers.push(addr);
                let channel = text::channel(&invite.channel);
                if !core.saved.channels.contains(&channel) {
                    core.saved.channels.push(channel);
                }
                if !core.saved.joins.contains(&token) {
                    core.saved.joins.push(token);
                }
                core.saved.store(&self.paths)?;
                core.node.request_join(
                    me,
                    &invite.addr.peer,
                    &invite.channel,
                    invite.secret,
                    now(),
                )?;
                core.node.sync(&invite.addr.peer, now())?;
                result(self.channel_info(&mut core, &invite.channel))
            }
            Request::ChannelJoin { channel: token } => {
                if text::parse_channel(&token).is_none()
                    && text::parse_invite(&format!("invite:{token}")).is_some()
                {
                    return Err(api::Error::argument(
                        "channel: this is an invitation token without its 'invite:' prefix",
                    ));
                }
                let id = channel(&token)?;
                if id.is_direct() {
                    return Err(api::Error::argument("channel: not a group channel"));
                }
                let mut core = self.core();
                core.node.join(&id);
                if !core.saved.channels.contains(&token) {
                    core.saved.channels.push(token);
                    core.saved.store(&self.paths)?;
                }
                for peer in self.peers(&core) {
                    core.node.sync(&peer, now())?;
                }
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelList => {
                let mut core = self.core();
                let ids: Vec<ChannelId> = core.node.channels().cloned().collect();
                let channels: Vec<api::Channel> = ids
                    .iter()
                    .map(|id| self.channel_info(&mut core, id))
                    .collect();
                Ok(json!({ "channels": channels }))
            }
            Request::ChannelDirect { identity: token } => {
                let to = text::parse_identity(&token)
                    .filter(|to| to != me)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                let mut core = self.core();
                let id = core.node.direct(me, &to)?;
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelMembers { channel: token } => {
                let id = channel(&token)?;
                let members: Vec<api::Member> = self
                    .core()
                    .node
                    .members(&id)?
                    .iter()
                    .map(|(identity, member)| api::Member {
                        identity: text::identity(identity),
                        owner: text::identity(&member.owner),
                        kind: kind_out(member.kind),
                        role: role_out(member.role),
                        history: history_out(member.history),
                        permanent: member.permanent,
                        me: identity == me,
                        issuer: member.issuer.as_ref().map(text::identity),
                        expires_ms: member.expires_ms,
                    })
                    .collect();
                Ok(json!({ "members": members }))
            }
            Request::ChannelGrant {
                channel: token,
                contact: subject,
                role,
                history,
                idem: key,
            } => {
                let id = channel(&token)?;
                let subject = contact(&subject)?;
                let role = match role {
                    api::Role::Reader => airc_proto::Role::Reader,
                    api::Role::Writer => airc_proto::Role::Writer,
                    api::Role::Admin => airc_proto::Role::Admin,
                };
                let history = match history {
                    api::History::New => HistoryAccess::FromGrant,
                    api::History::Full => HistoryAccess::Full,
                };
                let key = idem(key.as_deref())?;
                let written = self.core().node.grant(
                    me,
                    &id,
                    &subject.identity,
                    &subject.kem,
                    &subject.chain,
                    role,
                    history,
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::ChannelRevoke {
                channel: token,
                identity,
                idem: key,
            } => {
                let id = channel(&token)?;
                let subject = text::parse_identity(&identity)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.revoke(me, &id, &subject, key, now())?;
                Self::written(&written, &id)
            }
            Request::ChannelRequestKeys { channel: token } => {
                let id = channel(&token)?;
                let written = self.core().node.request_keys(me, &id, None, now())?;
                Self::written(&written, &id)
            }
            Request::ChannelLeave {
                channel: token,
                idem: key,
            } => {
                let id = channel(&token)?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.leave(me, &id, key, now())?;
                Self::written(&written, &id)
            }
            Request::MailboxSet {
                channel: token,
                addr,
                enabled,
                idem: key,
            } => {
                let id = channel(&token)?;
                let peer = text::parse_peer_addr(&addr)
                    .ok_or_else(|| api::Error::argument("mailbox address"))?
                    .peer;
                let written = self.core().node.set_mailbox(
                    me,
                    &id,
                    &peer,
                    enabled,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::ChannelRetention { channel: token } => {
                let retention = self.core().node.retention(&channel(&token)?)?;
                result(api::Retention {
                    since_ms: retention.since_ms,
                    epoch_ms: retention.epoch_ms,
                })
            }
            Request::ChannelRetain {
                channel: token,
                since_ms,
                idem: key,
            } => {
                let retention = self.core().node.set_retention(
                    &channel(&token)?,
                    since_ms,
                    idem(key.as_deref())?,
                )?;
                result(api::Retention {
                    since_ms: retention.since_ms,
                    epoch_ms: retention.epoch_ms,
                })
            }
            Request::SubchannelCreate {
                channel: token,
                parent,
                name,
                description,
                idem: key,
            } => {
                let id = channel(&token)?;
                let parent = parent.as_deref().map(message).transpose()?;
                let written = self.core().node.create_subchannel(
                    me,
                    &id,
                    parent,
                    name,
                    description,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::SubchannelList { channel: token } => {
                let id = channel(&token)?;
                let subchannels: Vec<_> = self
                    .core()
                    .node
                    .subchannels(me, &id)?
                    .into_iter()
                    .map(|sub| api::Subchannel {
                        id: text::message(&sub.id),
                        parent: sub.parent.as_ref().map(text::message),
                        name: sub.name,
                        path: sub.path,
                        description: sub.description,
                        archived: sub.archived,
                    })
                    .collect();
                Ok(json!({ "subchannels": subchannels }))
            }
            Request::SubchannelRename {
                channel,
                sub,
                name,
                idem,
            } => self.edit_subchannel(&channel, &sub, SubChange::Rename(name), idem.as_deref()),
            Request::SubchannelDescribe {
                channel,
                sub,
                description,
                idem,
            } => self.edit_subchannel(
                &channel,
                &sub,
                SubChange::Describe(description),
                idem.as_deref(),
            ),
            Request::SubchannelArchive {
                channel,
                sub,
                archived,
                idem,
            } => self.edit_subchannel(
                &channel,
                &sub,
                SubChange::Archive(archived),
                idem.as_deref(),
            ),
            Request::SubchannelSubscribe {
                channel: token,
                patterns,
                idem: key,
            } => {
                let id = channel(&token)?;
                let patterns = patterns
                    .into_iter()
                    .map(|pattern| {
                        if pattern.starts_with("msg:") {
                            message(&pattern).map(Subscription::Exact)
                        } else {
                            Ok(Subscription::Pattern(pattern))
                        }
                    })
                    .collect::<Result<_, _>>()?;
                let accepted =
                    self.core()
                        .node
                        .set_subscriptions(me, &id, idem(key.as_deref())?, patterns)?;
                result(subscription_out(accepted))
            }
            Request::SubchannelSubscriptions { channel: token } => {
                let id = channel(&token)?;
                let mut core = self.core();
                core.node.members(&id)?;
                result(subscription_out(core.node.subscriptions(me, &id)))
            }
            request @ (Request::MessageAttach { .. } | Request::AttachmentGet { .. }) => {
                self.handle_attachment(request).await
            }
            Request::MessageSend {
                channel: token,
                sub,
                text: body,
                mentions,
                reply_to,
                idem: key,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let content = content(body, &mentions)?;
                let reply_to = reply_to.as_deref().map(message).transpose()?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.author_in(
                    me,
                    &id,
                    sub.as_ref(),
                    Body::Chat { content, reply_to },
                    Some(key),
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageForward {
                channel: token,
                sub,
                from,
                message: original,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let source = channel(&from)?;
                let original = message(&original)?;
                let content = content(body, &mentions)?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.forward(
                    me,
                    &id,
                    sub.as_ref(),
                    &source,
                    original,
                    content,
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageDm {
                contact: to,
                text: body,
                idem: key,
            } => {
                let to = contact(&to)?;
                let key = idem(key.as_deref())?;
                let (id, written) = self.core().node.dm(
                    me,
                    &to.identity,
                    Some(&to.kem),
                    Content::text(body),
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageFetch {
                channel: token,
                message: target,
                wait_ms,
            } => {
                self.fetch_history(
                    &channel(&token)?,
                    &message(&target)?,
                    wait_ms.unwrap_or(5_000),
                )
                .await
            }
            Request::MessageRead {
                channel: token,
                sub,
                after,
                limit,
                wait_ms,
                ack,
                max_bytes,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                if limit == Some(0) {
                    return Err(api::Error::argument("limit"));
                }
                let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
                let deadline = Instant::now() + wait;
                loop {
                    let changed = self.changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    {
                        let mut core = self.core();
                        let mut items = self.read(
                            &mut core,
                            &id,
                            sub.as_ref(),
                            after,
                            limit.unwrap_or(DEFAULT_LIMIT),
                        )?;
                        if !items.is_empty() || Instant::now() >= deadline {
                            if let Some(budget) = max_bytes {
                                // The first entry is returned whatever its
                                // size, so that a reader always advances.
                                let mut used = 0u64;
                                let mut keep = 0;
                                for item in &items {
                                    used = used.saturating_add(item.text.len() as u64);
                                    if keep > 0 && used > budget {
                                        break;
                                    }
                                    keep += 1;
                                }
                                items.truncate(keep);
                            }
                            let from =
                                after.unwrap_or_else(|| core.node.cursor_in(me, &id, sub.as_ref()));
                            let next = items.last().map_or(from, |last| last.position);
                            let cursor = match items.last() {
                                Some(last) if ack => {
                                    self.ack(&mut core, &id, sub.as_ref(), last.position)?
                                }
                                _ => core.node.cursor_in(me, &id, sub.as_ref()),
                            };
                            let more = !core
                                .node
                                .read_in(me, &id, sub.as_ref(), next, 1)?
                                .is_empty();
                            return result(api::Messages {
                                items,
                                cursor,
                                next,
                                more,
                            });
                        }
                    }
                    let _ = tokio::time::timeout_at(deadline, changed).await;
                }
            }
            Request::MessageHistory {
                channel: token,
                sub,
                before,
                limit,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let limit = limit.unwrap_or(DEFAULT_LIMIT);
                if !(1..=DEFAULT_LIMIT).contains(&limit) {
                    return Err(api::Error::argument("limit"));
                }
                let mut core = self.core();
                let mut items = core
                    .node
                    .read_before(me, &id, sub.as_ref(), before, limit + 1)?;
                let older = items.len() > limit;
                items.truncate(limit);
                result(api::HistoryPage {
                    items: items.iter().rev().map(message_out).collect(),
                    cursor: core.node.cursor_in(me, &id, sub.as_ref()),
                    older,
                })
            }
            Request::MessageTimeline {
                channel: token,
                sub,
                before,
                after,
                limit,
            } => {
                let sub = sub.as_deref().map(message).transpose()?;
                self.timeline(&channel(&token)?, sub.as_ref(), before, after, limit)
            }
            Request::MessageThread {
                channel: token,
                message: target,
                before,
                after,
                limit,
            } => self.thread(&channel(&token)?, &message(&target)?, before, after, limit),
            Request::MessageWatch {
                channel: token,
                message: target,
                watch,
            } => self.watch(&channel(&token)?, &message(&target)?, watch),
            Request::MessageSave {
                channel: token,
                message: target,
                remind_ms,
                remove,
            } => self.save_for_later(&channel(&token)?, &message(&target)?, remind_ms, remove),
            Request::MessageLater { limit } => self.later(limit),
            Request::MessageReact {
                channel: token,
                message: target,
                emoji,
                active,
                idem: key,
            } => {
                let id = channel(&token)?;
                let target = message(&target)?;
                let key = idem(key.as_deref())?;
                let written = self
                    .core()
                    .node
                    .react(me, &id, target, emoji, active, key, now())?;
                Self::written(&written, &id)
            }
            Request::MessageSearch { query, limit } => self.search_messages(&query, limit).await,
            Request::MessageContext {
                channel: token,
                message: target,
                radius,
            } => result(self.message_context(&channel(&token)?, &message(&target)?, radius)?),
            Request::MessageMentions { limit } => self.mentions(limit),
            Request::MessageMentionRead { channel, notice } => self.mention_read(&channel, &notice),
            Request::Changes { after, wait_ms } => {
                let deadline = Instant::now() + Duration::from_millis(wait_ms).min(MAX_WAIT);
                loop {
                    let changed = self.changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    let generation = self.generation();
                    if generation != after || Instant::now() >= deadline {
                        return result(api::Changes { generation });
                    }
                    let _ = tokio::time::timeout_at(deadline, changed).await;
                }
            }
            Request::MessageWait { wait_ms, limit } => {
                let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
                let deadline = Instant::now() + wait;
                let limit = limit.unwrap_or(DEFAULT_LIMIT);
                if limit == 0 {
                    return Err(api::Error::argument("limit"));
                }
                let mut scan = Scan::new();
                loop {
                    let changed = self.changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    let wake = {
                        let mut core = self.core();
                        let items = self.addressed(&mut core, limit, &mut scan, false);
                        let at = now();
                        let reminders = self.due_reminders(&mut core, at);
                        let after = |due_ms: u64| {
                            Instant::now() + Duration::from_millis(due_ms.saturating_sub(at))
                        };
                        // A sub-identity is told once, when it asks, that
                        // little of its lifetime is left.
                        let mut wake = match self.expiring(&mut core) {
                            Ok(Some(sub)) => {
                                let mut out = json!({ "items": items, "expiring": sub });
                                if !reminders.is_empty() {
                                    out["reminders"] = json!(reminders);
                                }
                                return Ok(out);
                            }
                            Ok(None) => deadline,
                            Err(due_ms) => deadline.min(after(due_ms)),
                        };
                        if let Some(due_ms) = self.next_reminder(&core, at) {
                            wake = wake.min(after(due_ms));
                        }
                        if !reminders.is_empty() {
                            return Ok(json!({ "items": items, "reminders": reminders }));
                        }
                        if !items.is_empty() || Instant::now() >= deadline {
                            return Ok(json!({ "items": items }));
                        }
                        wake
                    };
                    let _ = tokio::time::timeout_at(wake, changed).await;
                }
            }
            Request::TaskRequest {
                channel: token,
                text: body,
                mentions,
                deadline_ms,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Request {
                    content: content(body, &mentions)?,
                    deadline_ms,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskProgress {
                channel: token,
                task,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Progress {
                    task: message(&task)?,
                    content: content(body, &mentions)?,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskResult {
                channel: token,
                task,
                success,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Result {
                    task: message(&task)?,
                    outcome: if success {
                        airc_proto::Outcome::Success
                    } else {
                        airc_proto::Outcome::Failure
                    },
                    content: content(body, &mentions)?,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskCancel {
                channel: token,
                task,
                idem: key,
            } => {
                let id = channel(&token)?;
                let task = message(&task)?;
                let mine = {
                    let mut core = self.core();
                    self.tasks(&mut core, &id)?
                        .into_iter()
                        .find(|held| held.task == text::message(&task))
                        .is_some_and(|held| held.request.author == text::identity(me))
                };
                if !mine {
                    return Err(api::Error::new(
                        "not_found",
                        "no task of this identity with that token in the channel",
                    ));
                }
                self.author(&id, Body::Cancel { task }, key.as_deref())
            }
            Request::TaskList {
                channel: token,
                state,
            } => {
                let id = channel(&token)?;
                let mut core = self.core();
                let mut tasks = self.tasks(&mut core, &id)?;
                tasks.retain(|task| state.is_none_or(|wanted| task.state == wanted));
                Ok(json!({ "tasks": tasks }))
            }
            request @ (Request::VoteDeclare { .. }
            | Request::VoteCast { .. }
            | Request::QuorumDeclare { .. }
            | Request::QuorumList { .. }
            | Request::QuorumAcquire { .. }
            | Request::QuorumRenew { .. }
            | Request::QuorumRelease { .. }
            | Request::QuorumPropose { .. }
            | Request::QuorumAck { .. }) => self.handle_quorum(request),
            Request::ContractDeclare {
                channel: token,
                name,
                arbiter,
                slots,
                lease_ms,
                margin_ms,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let declaration = airc_proto::Declaration {
                    arbiter: text::parse_identity(&arbiter)
                        .ok_or_else(|| api::Error::argument("arbiter identity"))?,
                    name,
                    slots,
                    lease_ms,
                    margin_ms,
                };
                let key = idem(key.as_deref())?;
                let id = self
                    .core()
                    .node
                    .declare(&self.me, &channel, declaration, key, now())?;
                Self::written(&id, &channel)
            }
            Request::ContractList { channel: token } => {
                let contracts = self
                    .core()
                    .node
                    .contracts(&self.me, &channel(&token)?)?
                    .into_iter()
                    .map(contract_out)
                    .collect::<Vec<_>>();
                Ok(json!({ "contracts": contracts }))
            }
            Request::LeaseRequest {
                channel: channel_token,
                contract,
                token,
                auto_renew,
                idem: key,
            } => {
                let channel = channel(&channel_token)?;
                let contract = message(&contract)?;
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_request(
                    &self.me,
                    &channel,
                    &contract,
                    &token,
                    auto_renew,
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::LeaseRenew {
                channel: token,
                contract,
                request,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let (contract, request) = (message(&contract)?, message(&request)?);
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_renew(
                    &self.me,
                    &channel,
                    &contract,
                    &request,
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::LeaseRelease {
                channel: token,
                contract,
                request,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let (contract, request) = (message(&contract)?, message(&request)?);
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_release(
                    &self.me,
                    &channel,
                    &contract,
                    &request,
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::CardSet {
                channel: token,
                display_name,
                kind,
                model,
                skills,
                about,
                avatar,
                idem: key,
            } => {
                let id = channel(&token)?;
                let card = {
                    let core = self.core();
                    profile::card_body(
                        self.acting(&core)?,
                        &api::ProfileCard {
                            display_name,
                            kind,
                            model,
                            skills,
                            about,
                            avatar,
                        },
                    )?
                };
                self.author(&id, Body::Card(card), key.as_deref())
            }
            Request::CardList { channel: token } => {
                let id = channel(&token)?;
                let mut core = self.core();
                let cards = self.cards(&mut core, &id)?;
                Ok(json!({ "cards": cards }))
            }
            Request::AvatarGet {
                channel: token,
                identity,
            } => self.avatar_get(&token, &identity),
            Request::StatusSet {
                channel: token,
                status,
                idem: key,
            } => {
                let id = channel(&token)?;
                let status = profile::status_body(&status)?;
                self.author(&id, Body::Status(status), key.as_deref())
            }
            Request::StatusList { channel: token } => self.status_list(&token),
            Request::ProfileGet => self.profile_get(),
            Request::ProfileSet { card } => self.profile_set(card),
            Request::ProfileStatus { status } => self.profile_status(status),
            Request::MessageAck {
                channel: token,
                sub,
                position,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let mut core = self.core();
                core.node.members(&id)?;
                if let Some(sub) = &sub {
                    core.node.subchannel(me, &id, sub)?;
                }
                let cursor = self.ack(&mut core, &id, sub.as_ref(), position)?;
                Ok(json!({ "cursor": cursor }))
            }
            Request::MessageUnread {
                channel: token,
                message: target,
            } => self.unread(&channel(&token)?, &message(&target)?),
        }
    }

    async fn serve(self: Arc<Self>, stream: local::Stream) {
        let (reader, mut writer) = tokio::io::split(stream);
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let outcome = match serde_json::from_str::<api::Call>(&line) {
                Ok(call) => match self.as_identity(call.acting.as_deref()) {
                    Ok(acting) => {
                        let local = changes_local_state(&call.request);
                        let outcome = acting.handle(call.request).await;
                        if local && outcome.is_ok() {
                            self.touch();
                        }
                        outcome
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(api::Error::new("invalid_request", error.to_string())),
            };
            let outcome = if self.flush() {
                outcome
            } else {
                Err(api::Error::new(
                    "internal",
                    "the journal cannot be written; the daemon is stopping",
                ))
            };
            let response = match outcome {
                Ok(value) => Response {
                    ok: true,
                    result: Some(value),
                    error: None,
                },
                Err(error) => Response {
                    ok: false,
                    result: None,
                    error: Some(error),
                },
            };
            let mut bytes = serde_json::to_vec(&response).expect("response serializes");
            bytes.push(b'\n');
            if writer.write_all(&bytes).await.is_err() {
                break;
            }
        }
    }
}

/// Runs a daemon until it is asked to stop, by `stop` on the API or by
/// SIGINT or SIGTERM. `ready` is called once the socket accepts requests.
pub async fn run(options: Options, ready: impl FnOnce()) -> Result<(), Error> {
    let paths = options.paths;
    let keys = Keys::load(&paths, options.passphrase.as_ref())?;
    let saved = Saved::load(&paths)?;
    let profile = Profile::load(&paths)?;

    let listener = local::Listener::bind(&paths).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AddrInUse {
            Error::Running(paths.dir.clone())
        } else {
            Error::Socket(error)
        }
    })?;
    let (journal, contents) = Journal::open(&paths)?;

    let transport = Transport::bind(Config {
        secret: Some(keys.endpoint),
        relays: options.relays,
        direct: options.direct,
        share_known_peers: options.share_known_peers,
        discover_lan: options.discover_lan,
        dns_discovery: options.dns_discovery,
        loopback: options.loopback,
        ..Config::default()
    })
    .await?;
    let _ = tokio::time::timeout(ONLINE_WAIT, transport.online()).await;

    let registry = Registry::default();
    let mut node = Node::new(
        registry,
        transport.peer_id(),
        TransportKind::Iroh,
        Box::new(OsEntropy),
    );
    let identity = identity::load(&paths, now())?;
    let mut store = SubStore::open(&paths, &keys.identity)?;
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
    store.remove(&paths, |token| {
        !held
            .keys()
            .any(|identity| text::identity(identity) == token)
    })?;
    for token in &saved.channels {
        if let Some(id) = text::parse_channel(token) {
            node.join(&id);
        }
    }
    if let Some(checkpoint) = contents.checkpoint {
        node.restore_checkpoint(&checkpoint)?;
    }
    for record in contents.records {
        node.restore(record);
    }
    node.restored();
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
        let Some(identity) = text::parse_identity(identity).filter(|i| held.contains_key(i)) else {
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

    let shared = Arc::new(Shared {
        me: me.clone(),
        inner: Arc::new(Inner {
            core: Mutex::new(Core {
                node,
                identity,
                subs: held,
                store,
                saved,
                profile,
                journal,
                journal_failed: false,
            }),
            transport,
            paths,
            main: me,
            changed: Notify::new(),
            generation: std::sync::atomic::AtomicU64::new(1),
            stop: Notify::new(),
        }),
    });
    ready();

    let mut timer = tokio::time::interval(TICK);
    let mut ticks = 0u32;
    let shutdown = crate::shutdown_signal().map_err(Error::Socket)?;
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            datagram = shared.transport.recv() => match datagram {
                Some(datagram) => shared.core().node.handle(&datagram, now()),
                None => break,
            },
            _ = timer.tick() => {
                let mut core = shared.core();
                core.node.tick(now());
                ticks += 1;
                if ticks.is_multiple_of(SYNC_EVERY) {
                    for peer in shared.peers(&core) {
                        let _ = core.node.sync(&peer, now());
                    }
                    shared.rejoin(&mut core);
                    shared.forget_removed_subs(&mut core);
                }
                if ticks.is_multiple_of(profile::PUBLISH_EVERY) {
                    shared.publish_profile(&mut core, true);
                }
            }
            connection = listener.accept() => {
                if let Ok(stream) = connection {
                    tokio::spawn(Arc::clone(&shared).serve(stream));
                }
            }
            _ = shared.stop.notified() => break,
            _ = &mut shutdown => break,
        }
        shared.admit();
        shared.flush();
    }
    shared.flush();
    drop(listener);
    shared.transport.close().await;
    Ok(())
}
