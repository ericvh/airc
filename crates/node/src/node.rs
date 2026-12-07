//! Identities, channel replicas, and the sync protocol.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Entropy, KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey};
use airc_net::{Datagram, PeerId};
use airc_proto::{
    AclOp, Body, ChannelId, Content, Delegation, Envelope, Genesis, Grant, HistoryAccess, IdemKey,
    JoinRequest, KeyUpdate, MsgId, Observer, ParticipantKind, Role, Signed, TransportBinding,
    TransportKind, Wire, limits, verify_chain,
};

use authoring::DraftKind;
use epochs::{KEYS_PER_ENTRY, KeyRecovery, KeyUpdateKind, Recipient, recipients_of};
use ingest::Arrival;
use quota::Bucket;

use crate::acl::Member;
use crate::channel::{Channel, Locals, Reader, Reject, Retention};
use crate::subchannel::Subscription;

pub(crate) mod activity_feed;
mod attachments;
mod authoring;
mod checkpoint;

pub use checkpoint::Checkpoint;
pub use quota::Quota;
mod epochs;
mod history;
mod ingest;
mod leases;
mod quorum;
mod quota;
mod reading;
mod rotation;
mod social;
mod subchannels;
mod subs;
mod sync;
mod versions;

pub(crate) use attachments::attachment_digest;
pub use attachments::{Attachment, AttachmentUpload};
pub use social::{Activity, Reaction, Thread, ThreadWatch};
pub use subs::SubGrant;
pub use versions::{VersionKind, VersionObservation};

/// Join requests held for the driver. Further ones are dropped.
const MAX_JOIN_REQUESTS: usize = 256;

/// Lifetime of a transport binding issued by this node.
const BINDING_TTL_MS: u64 = 60 * 60 * 1000;

/// Errors from local operations.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Error {
    /// The identity is not held by this node.
    #[error("identity is not local")]
    UnknownIdentity,
    /// The node has no replica of the channel.
    #[error("unknown channel")]
    UnknownChannel,
    /// The channel replica refused the entry.
    #[error("rejected: {0}")]
    Rejected(#[from] Reject),
    /// The channel has not synced far enough to accept the entry.
    #[error("channel is not synced")]
    NotSynced,
    /// The identity holds no key of an epoch that matches the current
    /// membership, or the KEM key of a recipient is unknown.
    #[error("no usable key")]
    NoKey,
    /// A group channel records a KEM key for the identity that is not its
    /// own. The identity writes nothing there: an entry would confirm the
    /// key to the other members.
    #[error("the channel records an encryption key for this identity that is not its own")]
    WrongKey,
    /// No group channel held here has an entry by the identity that
    /// confirms the KEM key recorded for it, or two channels confirm
    /// different keys.
    #[error("the member has not confirmed its encryption key in a shared channel")]
    UnconfirmedKey,
    /// The entry would exceed the channel's hop limit: it answers a chain
    /// of agent-authored entries that is already as long as allowed.
    #[error("hop limit reached")]
    HopLimit,
    /// The target is unavailable in this reader’s streams.
    #[error("message is not readable in this channel")]
    UnknownMessage,
    /// No such sub-channel can be resolved.
    #[error("unknown sub-channel")]
    UnknownSubchannel,
    /// The sub-channel is archived.
    #[error("sub-channel is archived")]
    ArchivedSubchannel,
    /// The channel has no such contract, or its arbiter was no member when
    /// it was declared.
    #[error("unknown contract")]
    UnknownContract,
    /// The identity has no such request or lease under the contract.
    #[error("no such request or lease")]
    NoLease,
    /// The message has no matching attachment available to this identity.
    #[error("no such attachment")]
    UnknownAttachment,
    /// A sub-identity would exceed what its issuer or the channel permits.
    #[error("sub-identity: {0}")]
    SubLimit(&'static str),
    /// Encoding, signing, or stateless validation failed.
    #[error(transparent)]
    Proto(#[from] airc_proto::Error),
    /// A suite operation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
}

/// One entry returned by [`Node::read`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    /// Read position on this node. Pass it to [`Node::ack`] or as `after`.
    pub position: u64,
    /// Envelope ID.
    pub id: MsgId,
    /// The envelope as signed. Its body is sealed unless it is an ACL
    /// operation.
    pub envelope: Envelope,
    /// When this replica stored the entry, if recorded, in Unix milliseconds.
    pub arrived_ms: Option<u64>,
    /// The body, decrypted. Content from other owners is untrusted input.
    pub body: Body,
    /// Key accountable for the author, under the membership the entry
    /// cites. The author itself where no delegation is recorded.
    pub owner: PublicKey,
    /// Kind the owner asserts for the author, if a delegation is recorded.
    pub kind: Option<ParticipantKind>,
    /// Whether the envelope addresses the reader.
    pub addressed: bool,
    /// Length of the chain of agent-authored replies ending at this entry,
    /// as far as the reader can establish it.
    pub hops: u8,
}

/// Limits a group channel is created with. They are part of its ID.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChannelTerms {
    /// Longest chain of agent-authored replies that is delivered to agents.
    pub max_hops: u8,
    /// Longest validity window of a sub-delegation, in milliseconds.
    pub sub_lifetime_ms: u64,
    /// Sub-identities one issuer may have as members at a time.
    pub max_subs: u8,
}

impl Default for ChannelTerms {
    fn default() -> Self {
        Self {
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: limits::DEFAULT_MAX_SUBS,
        }
    }
}

struct Local {
    secret: SecretKey,
    kem_public: KemPublicKey,
    owner: PublicKey,
    /// The identity's delegation chain, root first.
    chain: Vec<Signed<Delegation>>,
    /// Whether the identity's owner declares it an agent.
    agent: bool,
    binding: Option<(u64, Signed<TransportBinding>)>,
}

impl Local {
    fn reader<'a>(&'a self, identity: &'a PublicKey) -> Reader<'a> {
        Reader {
            identity,
            owner: &self.owner,
            agent: self.agent,
        }
    }
}

/// Something a node holds that a driver must keep across restarts.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Stored {
    /// An accepted envelope.
    Envelope(Signed<Envelope>),
    /// Proof that an author signed two entries for one log position.
    Fork(Signed<Envelope>, Signed<Envelope>),
    /// A local standing policy to renew a request.
    Renewal {
        /// Identity holding the request.
        identity: PublicKey,
        /// Channel containing the request.
        channel: ChannelId,
        /// Entry that asked for the lease.
        request: MsgId,
        /// Whether to keep renewing the request.
        enabled: bool,
    },
    /// Replaces one local identity's subscription patterns.
    Subscription {
        /// Identity whose subscriptions changed.
        identity: PublicKey,
        /// The group channel.
        channel: ChannelId,
        /// Retry key scoped to this local preference.
        idem: IdemKey,
        /// The new subscriptions.
        patterns: BTreeSet<Subscription>,
    },
    /// A change to a replica's history retention policy.
    Retention {
        /// The channel to which the local policy applies.
        channel: ChannelId,
        /// Retry key of the local change.
        idem: IdemKey,
        /// Original outcome before any further epochs arrived.
        policy: Retention,
    },
    /// An accepted envelope with its local admission time.
    TimedEnvelope {
        /// The signed entry.
        signed: Signed<Envelope>,
        /// The receiving replica's clock when it stored the entry.
        arrived_ms: u64,
    },
}

impl Stored {
    /// The signed entry in an envelope record, including the legacy format.
    pub fn envelope(&self) -> Option<&Signed<Envelope>> {
        match self {
            Self::Envelope(signed) | Self::TimedEnvelope { signed, .. } => Some(signed),
            _ => None,
        }
    }
}

/// A readable stream of one local identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadableStream {
    /// The local identity the stream is read as.
    pub reader: PublicKey,
    /// The channel containing the stream.
    pub channel: ChannelId,
    /// The sub-channel announcement, or `None` for the main stream.
    pub sub: Option<MsgId>,
}

/// A protocol participant holding one or more identities.
pub struct Node {
    registry: Registry,
    peer: PeerId,
    transport: TransportKind,
    mailbox: bool,
    mailbox_scope: Option<BTreeSet<ChannelId>>,
    locals: BTreeMap<PublicKey, Local>,
    kem_secrets: Locals,
    entropy: Box<dyn Entropy + Send>,
    key_recovery: KeyRecovery,
    channels: BTreeMap<ChannelId, Channel>,
    /// Identities each endpoint has proven it speaks for, with the latest
    /// expiration time of each signed binding.
    peers: BTreeMap<PeerId, BTreeMap<PublicKey, u64>>,
    cursors: BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    subscriptions: BTreeMap<ChannelId, subchannels::ChannelSubscriptions>,
    peer_interest: BTreeMap<PeerId, BTreeMap<ChannelId, sync::PeerInterest>>,
    sync_offsets: BTreeMap<PeerId, [usize; 2]>,
    versions: versions::Observations,
    retention_retries: BTreeMap<(ChannelId, IdemKey), Retention>,
    history: BTreeMap<(ChannelId, MsgId), history::Fetch>,
    outbox: Vec<Datagram>,
    /// What was stored since the last [`Node::take_stored`].
    stored: Vec<Stored>,
    readable_streams: BTreeSet<ReadableStream>,
    invalidated_streams: BTreeSet<ChannelId>,
    addressed_changes: BTreeSet<PublicKey>,
    addressing_pending: BTreeSet<ChannelId>,
    /// Join requests received since the last [`Node::take_join_requests`].
    joins: Vec<JoinRequest>,
    quota: Option<Quota>,
    buckets: BTreeMap<(ChannelId, PublicKey), Bucket>,
    throttled: u64,
    /// Requests whose lease the node renews by itself, by local identity
    /// and channel.
    renewing: BTreeSet<(PublicKey, ChannelId, MsgId)>,
    /// Entries of discarded replicas, removed since the last checkpoint
    /// was written.
    removed_rows: BTreeSet<MsgId>,
}

impl Node {
    /// Node reachable at `peer` over `transport`. `entropy` supplies channel
    /// keys and key wraps.
    pub fn new(
        registry: Registry,
        peer: PeerId,
        transport: TransportKind,
        entropy: Box<dyn Entropy + Send>,
    ) -> Self {
        Self {
            registry,
            peer,
            transport,
            mailbox: false,
            mailbox_scope: None,
            locals: BTreeMap::new(),
            kem_secrets: BTreeMap::new(),
            entropy,
            key_recovery: KeyRecovery::default(),
            channels: BTreeMap::new(),
            peers: BTreeMap::new(),
            cursors: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            peer_interest: BTreeMap::new(),
            sync_offsets: BTreeMap::new(),
            versions: versions::Observations::default(),
            retention_retries: BTreeMap::new(),
            history: BTreeMap::new(),
            outbox: Vec::new(),
            stored: Vec::new(),
            readable_streams: BTreeSet::new(),
            invalidated_streams: BTreeSet::new(),
            addressed_changes: BTreeSet::new(),
            addressing_pending: BTreeSet::new(),
            joins: Vec::new(),
            quota: Some(Quota::default()),
            buckets: BTreeMap::new(),
            throttled: 0,
            renewing: BTreeSet::new(),
            removed_rows: BTreeSet::new(),
        }
    }

    /// A store-and-forward node that can hold signed replicas without identities or keys.
    pub fn new_mailbox(
        registry: Registry,
        peer: PeerId,
        transport: TransportKind,
        entropy: Box<dyn Entropy + Send>,
    ) -> Self {
        let mut node = Self::new(registry, peer, transport, entropy);
        node.mailbox = true;
        node
    }

    /// Sets the mailbox's active channels. A restored replica outside this list
    /// stays on disk and does not exchange envelopes.
    pub fn set_mailbox_scope(&mut self, channels: BTreeSet<ChannelId>) -> crate::Result<()> {
        if !self.mailbox || channels.is_empty() || channels.iter().any(ChannelId::is_direct) {
            return Err(airc_proto::Error::Invalid("invalid mailbox channel list").into());
        }
        for channel in &channels {
            self.join(channel);
        }
        self.mailbox_scope = Some(channels);
        Ok(())
    }

    fn mailbox_tracks(&self, channel: &ChannelId) -> bool {
        self.mailbox_scope
            .as_ref()
            .is_none_or(|scope| scope.contains(channel))
    }

    /// Transport endpoint of this node.
    pub fn peer_id(&self) -> &PeerId {
        &self.peer
    }

    /// Adds an identity with its signing key and the KEM key that channel
    /// keys are wrapped to. `chain` is its delegation chain, root first, and
    /// is empty for an owner key.
    pub fn add_identity(
        &mut self,
        secret: SecretKey,
        kem_secret: KemSecretKey,
        chain: &[Signed<Delegation>],
        now_ms: u64,
    ) -> crate::Result<PublicKey> {
        if self.mailbox {
            return Err(
                airc_proto::Error::Invalid("mailboxes hold no application identities").into(),
            );
        }
        let suite = self.registry.get(secret.suite)?;
        let public = suite.sig_public(&secret)?;
        let kem_public = suite.kem_public(&kem_secret)?;
        let principal = verify_chain(chain, &public, None, now_ms, &self.registry)?;
        self.kem_secrets.insert(public.clone(), kem_secret);
        self.locals.insert(
            public.clone(),
            Local {
                secret,
                kem_public,
                owner: principal.owner,
                chain: chain.to_vec(),
                agent: principal.kind == Some(ParticipantKind::Agent),
                binding: None,
            },
        );
        Ok(public)
    }

    /// Asks the member at `peer` to admit local identity `me` to `channel`
    /// under the invitation `secret`, and starts tracking the channel.
    /// Sending again is harmless.
    pub fn request_join(
        &mut self,
        me: &PublicKey,
        peer: &PeerId,
        channel: &ChannelId,
        secret: [u8; 16],
        now_ms: u64,
    ) -> crate::Result<()> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let request = JoinRequest {
            channel: channel.clone(),
            identity: me.clone(),
            kem_key: local.kem_public.clone(),
            chain: local.chain.clone(),
            secret,
            timestamp_ms: now_ms,
        };
        let signed = Signed::seal(&request, &local.secret, &self.registry)?;
        self.join(channel);
        self.emit(peer, &Wire::Join(signed))
    }

    /// Join requests received since the last call, with valid signatures.
    /// Whether a request names a valid invitation is for the driver to
    /// decide; it admits the requester with [`Node::grant`].
    pub fn take_join_requests(&mut self) -> Vec<JoinRequest> {
        std::mem::take(&mut self.joins)
    }

    /// Whether `identity` was a member of `channel` and has been removed.
    pub fn removed(&mut self, channel: &ChannelId, identity: &PublicKey) -> crate::Result<bool> {
        Ok(self.replica(channel)?.removed(identity))
    }

    /// Replaces the delegation chain of local identity `me`.
    pub fn set_delegation(
        &mut self,
        me: &PublicKey,
        chain: &[Signed<Delegation>],
        now_ms: u64,
    ) -> crate::Result<()> {
        let principal = verify_chain(chain, me, None, now_ms, &self.registry)?;
        let local = self.locals.get_mut(me).ok_or(Error::UnknownIdentity)?;
        local.owner = principal.owner;
        local.chain = chain.to_vec();
        local.agent = principal.kind == Some(ParticipantKind::Agent);
        for replica in self.channels.values_mut() {
            replica.invalidate_addressing_for(me);
            if replica.refresh_addressed(local.reader(me), &self.registry) {
                self.addressed_changes.insert(me.clone());
            }
        }
        Ok(())
    }

    /// KEM public key of a local identity, to hand to whoever grants it
    /// access or opens a direct channel with it.
    pub fn kem_key(&self, me: &PublicKey) -> crate::Result<KemPublicKey> {
        Ok(self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .kem_public
            .clone())
    }

    /// Datagrams produced since the last call.
    pub fn take_outbox(&mut self) -> Vec<Datagram> {
        std::mem::take(&mut self.outbox)
    }

    /// Channels this node holds a replica of.
    pub fn channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.channels.keys()
    }

    // ---- local operations -------------------------------------------------

    /// Creates a group channel and its first key epoch. Repeating the call
    /// with the same arguments returns the same channel and writes nothing.
    ///
    /// `observers` read everything in the channel for its whole life: every
    /// key is wrapped to them. They cannot be changed later.
    pub fn create_channel(
        &mut self,
        me: &PublicKey,
        name: &str,
        observers: &[Observer],
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<ChannelId> {
        self.create_channel_with(me, name, observers, ChannelTerms::default(), idem, now_ms)
    }

    /// [`Node::create_channel`] with the channel's limits, which are part
    /// of the channel ID.
    pub fn create_channel_with(
        &mut self,
        me: &PublicKey,
        name: &str,
        observers: &[Observer],
        terms: ChannelTerms,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<ChannelId> {
        // A retry finds the channel by its key, whatever has changed in
        // the creator's delegation since.
        let made = self.channels.iter().find(|(_, replica)| {
            replica
                .by_idem(me, &idem)
                .and_then(|id| replica.entry(id))
                .is_some_and(|entry| matches!(entry.envelope.body, Body::Acl(AclOp::Create(..))))
        });
        if let Some((id, _)) = made {
            return Ok(id.clone());
        }
        let mut observers = observers.to_vec();
        observers.sort_by(|a, b| a.identity.cmp(&b.identity));
        let creator_kem = self.kem_key(me)?;
        let creator_chain = self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .chain
            .clone();
        let genesis = Genesis {
            suite: me.suite,
            creator: me.clone(),
            creator_kem: creator_kem.clone(),
            creator_chain,
            name: name.to_owned(),
            nonce: idem.0,
            observers: observers.clone(),
            max_hops: terms.max_hops,
            sub_lifetime_ms: terms.sub_lifetime_ms,
            max_subs: terms.max_subs,
        };
        let id = genesis.channel_id(&self.registry)?;
        if !self.channels.contains_key(&id) {
            self.channels.insert(id.clone(), Channel::group(id.clone()));
        }
        if self.channels[&id].awaiting_genesis() {
            let written = self.draft(me, &id, DraftKind::Genesis).and_then(|draft| {
                let mut recipients: Vec<Recipient> = observers
                    .into_iter()
                    .map(|o| Recipient::new(o.identity, o.kem_key))
                    .collect();
                recipients.push(Recipient::new(me.clone(), creator_kem));
                let keys =
                    self.key_update(draft.slot(me, &id), KeyUpdateKind::NewEpoch, recipients)?;
                let body = Body::Acl(AclOp::Create(genesis, keys));
                self.commit(me, &id, draft, body, Some(idem), now_ms)
            });
            if let Err(error) = written {
                // No replica is kept of a channel that was not created.
                if self.channels[&id].awaiting_genesis()
                    && let Some(replica) = self.channels.remove(&id)
                {
                    self.removed_rows.extend(replica.entry_ids().cloned());
                }
                return Err(error);
            }
        }
        Ok(id)
    }

    /// Envelopes, fork proofs, and local policies stored since the last
    /// call. A driver that appends them to durable storage
    /// and passes them to [`Node::restore`] in the same order after a
    /// restart gets the same replicas, the same known forks, and the same
    /// read positions.
    pub fn take_stored(&mut self) -> Vec<Stored> {
        std::mem::take(&mut self.stored)
    }

    /// Streams that gained readable entries since the last call. Replay
    /// does not report streams because clients do not wait for it.
    pub fn take_readable_streams(&mut self) -> BTreeSet<ReadableStream> {
        std::mem::take(&mut self.readable_streams)
    }

    /// Channels whose membership, forks, or retention may have changed
    /// access to their streams.
    pub fn take_stream_invalidations(&mut self) -> BTreeSet<ChannelId> {
        std::mem::take(&mut self.invalidated_streams)
    }

    /// Identities whose addressed entries changed since the last call.
    pub fn take_addressed_changes(&mut self) -> BTreeSet<PublicKey> {
        for channel in std::mem::take(&mut self.addressing_pending) {
            self.refresh_addressing_in(&channel);
        }
        std::mem::take(&mut self.addressed_changes)
    }

    fn record_readable_streams(
        &mut self,
        channel: &ChannelId,
        streams: BTreeSet<(PublicKey, Option<MsgId>)>,
    ) {
        self.addressing_pending.insert(channel.clone());
        self.readable_streams
            .extend(streams.into_iter().map(|(reader, sub)| ReadableStream {
                reader,
                channel: channel.clone(),
                sub,
            }));
    }

    fn refresh_addressing_in(&mut self, channel: &ChannelId) {
        if let Some(replica) = self.channels.get_mut(channel) {
            if replica.take_stream_invalidation() {
                self.invalidated_streams.insert(channel.clone());
            }
            for (reader, local) in &self.locals {
                if replica.refresh_addressed(local.reader(reader), &self.registry) {
                    self.addressed_changes.insert(reader.clone());
                }
            }
        }
    }

    /// Rebuilds the address index after restoring entries and thread choices.
    pub fn prepare_addressing(&mut self) {
        self.addressing_pending.clear();
        for replica in self.channels.values_mut() {
            replica.take_stream_invalidation();
            for (reader, local) in &self.locals {
                replica.refresh_addressed(local.reader(reader), &self.registry);
            }
        }
    }

    /// Whether new retention information discarded content since the last flush.
    pub fn take_compaction_request(&mut self) -> bool {
        let mut discarded = false;
        for channel in self.channels.values_mut() {
            discarded |= channel.take_pruned();
        }
        discarded
    }

    /// Loads something saved from [`Node::take_stored`]. The identities the
    /// node held when it was stored must have been added first. Nothing is
    /// sent and nothing is reported as stored again.
    pub fn restore(&mut self, stored: Stored) {
        let (outbox, kept) = (self.outbox.len(), self.stored.len());
        match stored {
            Stored::Envelope(signed) => self.on_envelope(signed, Arrival::Journal(None)),
            Stored::TimedEnvelope { signed, arrived_ms } => {
                self.on_envelope(signed, Arrival::Journal(Some(arrived_ms)));
            }
            Stored::Fork(first, second) => self.on_fork(None, first, second),
            Stored::Renewal {
                identity,
                channel,
                request,
                enabled,
            } => self.set_renewing(&identity, &channel, &request, enabled),
            Stored::Subscription {
                identity,
                channel,
                idem,
                patterns,
            } => {
                self.store_subscription(identity, channel, idem, patterns);
            }
            Stored::Retention {
                channel,
                idem,
                policy,
            } => {
                self.join(&channel);
                if let Some(replica) = self.channels.get_mut(&channel) {
                    replica.set_retention(policy.since_ms);
                }
                self.retention_retries.insert((channel, idem), policy);
            }
        }
        self.outbox.truncate(outbox);
        self.stored.truncate(kept);
    }

    /// Ends a series of [`Node::restore`] calls. Wraps that did not open
    /// during the replay were dealt with before the restart and cause no
    /// new key request.
    pub fn restored(&mut self) {
        for replica in self.channels.values_mut() {
            replica.take_failed();
        }
    }

    /// Starts tracking a group channel named by an invitation. Entries arrive
    /// once a member's node sees a grant for one of this node's identities.
    pub fn join(&mut self, channel: &ChannelId) {
        if !channel.is_direct() && !self.channels.contains_key(channel) {
            self.channels
                .insert(channel.clone(), Channel::group(channel.clone()));
        }
    }

    /// Admits `subject`, or raises its role or history access.
    ///
    /// Admitting creates a key epoch for the new membership. With full
    /// history the subject is also given every earlier content key `me`
    /// holds; otherwise it can read content from this epoch on. `kem_key` is
    /// the subject's KEM key, obtained from the subject.
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        kem_key: &KemPublicKey,
        chain: &[Signed<Delegation>],
        role: Role,
        history: HistoryAccess,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let members = self.replica(channel)?.members_at(&draft.auth);
        let may_deliver = members
            .get(me)
            .is_some_and(|member| member.role >= Role::Operator);
        let held = self.replica(channel)?.held_keys(me);
        let mut earlier = match history {
            HistoryAccess::Full => held,
            HistoryAccess::FromGrant => held
                .into_iter()
                .map(|(id, keys)| (id, keys.control_only()))
                .collect(),
        };
        // What does not fit this entry follows in entries of its own.
        let mut later = earlier.split_off(earlier.len().min(KEYS_PER_ENTRY));
        let mut wrapped_to = kem_key.clone();
        let keys = match members.get(subject) {
            // An existing member's role changes nothing about keys. Raising
            // its history access delivers the earlier content keys.
            Some(member) if history > member.history => {
                wrapped_to = member.kem_key.clone();
                let recipient = Recipient {
                    earlier,
                    ..Recipient::new(subject.clone(), wrapped_to.clone())
                };
                self.key_update(
                    draft.slot(me, channel),
                    KeyUpdateKind::EarlierOnly,
                    vec![recipient],
                )?
            }
            Some(_) => {
                later.clear();
                KeyUpdate::default()
            }
            None => {
                let mut recipients = recipients_of(&members);
                recipients.push(Recipient {
                    earlier,
                    ..Recipient::new(subject.clone(), kem_key.clone())
                });
                self.key_update(draft.slot(me, channel), KeyUpdateKind::NewEpoch, recipients)?
            }
        };
        let grant = Grant {
            subject: subject.clone(),
            chain: chain.to_vec(),
            role,
            history,
            kem_key: kem_key.clone(),
            keys,
        };
        let body = Body::Acl(AclOp::Grant(grant));
        let id = self.commit(me, channel, draft, body, Some(idem), now_ms)?;
        // The grant is already committed. A member admitting its helper may
        // lack authority to send the remaining keys in a separate Rekey.
        let needs_delivery = !later.is_empty()
            && (!may_deliver
                || self
                    .deliver(me, channel, subject, &wrapped_to, later, now_ms)
                    .is_err());
        if needs_delivery && self.locals.contains_key(subject) {
            let _ = self.request_keys(subject, channel, None, now_ms);
        }
        Ok(id)
    }

    /// Removes `subject` and creates a key epoch without it. The subject's
    /// entries held by this node stay valid; later ones that do not
    /// acknowledge the revoke are void.
    pub fn revoke(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let mut dependents = self.dependents(channel, &draft.auth, subject)?;
        let replica = self.replica(channel)?;
        let through_seq = replica.last_seq(subject).map(|(seq, _)| seq);
        let mut members = replica.members_at(&draft.auth);
        if members.get(subject).is_some_and(|m| m.permanent) {
            dependents.clear();
        } else {
            members.remove(subject);
            for dependent in &dependents {
                members.remove(&dependent.identity);
            }
        }
        let keys = self.key_update(
            draft.slot(me, channel),
            KeyUpdateKind::NewEpoch,
            recipients_of(&members),
        )?;
        let op = AclOp::Revoke {
            subject: subject.clone(),
            through_seq,
            dependents,
            keys,
        };
        self.commit(me, channel, draft, Body::Acl(op), Some(idem), now_ms)
    }

    /// Leaves a group channel. An operator or admin creates the next key epoch.
    pub fn leave(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.remove_subs(me, channel, now_ms)?;
        self.author(me, channel, Body::Acl(AclOp::Leave), Some(idem), now_ms)
    }

    /// Sets the history a replica keeps, independent of channel access.
    /// Can be called before joining a group channel.
    pub fn set_retention(
        &mut self,
        channel: &ChannelId,
        since_ms: Option<u64>,
        idem: IdemKey,
    ) -> crate::Result<Retention> {
        if let Some(existing) = self.retention_retries.get(&(channel.clone(), idem)) {
            return Ok(*existing);
        }
        if self.mailbox && since_ms.is_some() {
            return Err(airc_proto::Error::Invalid("mailboxes retain all channel history").into());
        }
        self.join(channel);
        let policy = self.replica(channel)?.set_retention(since_ms);
        self.addressing_pending.insert(channel.clone());
        self.retention_retries
            .insert((channel.clone(), idem), policy);
        self.stored.push(Stored::Retention {
            channel: channel.clone(),
            idem,
            policy,
        });
        Ok(policy)
    }

    /// Current storage policy and effective epoch cutoff for one channel.
    pub fn retention(&mut self, channel: &ChannelId) -> crate::Result<Retention> {
        Ok(self.replica(channel)?.retention())
    }

    /// Grants or removes the endpoint's authorization to store channel envelopes.
    pub fn set_mailbox(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        peer: &PeerId,
        enabled: bool,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let body = Body::Acl(AclOp::Mailbox {
            transport: self.transport,
            endpoint: peer.0.clone(),
            enabled,
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Posts a chat message.
    pub fn send(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        content: Content,
        reply_to: Option<MsgId>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(
            me,
            channel,
            Body::Chat { content, reply_to },
            Some(idem),
            now_ms,
        )
    }

    /// Posts a chat message in the direct channel with `to`. Returns the
    /// channel and the message.
    ///
    /// The first message in either direction creates the channel's key, which
    /// needs `to_kem`, the other member's KEM key. Later calls may pass
    /// `None`.
    pub fn dm(
        &mut self,
        me: &PublicKey,
        to: &PublicKey,
        to_kem: Option<&KemPublicKey>,
        content: Content,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<(ChannelId, MsgId)> {
        let channel = ChannelId::direct(me, to, &self.registry)?;
        if !self.channels.contains_key(&channel) {
            self.channels.insert(
                channel.clone(),
                Channel::direct(channel.clone(), me.clone(), to.clone()),
            );
        }
        if self.existing(me, &channel, Some(idem))?.is_none() {
            self.direct_key(me, &channel, to, to_kem, now_ms)?;
        }
        let id = self.send(me, &channel, content, None, idem, now_ms)?;
        Ok((channel, id))
    }

    /// Opens the direct channel with `to` and returns it. Writes nothing:
    /// the first entry `me` writes in the channel creates its key.
    ///
    /// A channel that is not held yet is opened when `to` has confirmed
    /// its KEM key in a group channel held here: see [`Node::kem_of`].
    pub fn direct(&mut self, me: &PublicKey, to: &PublicKey) -> crate::Result<ChannelId> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let channel = ChannelId::direct(me, to, &self.registry)?;
        if !self.channels.contains_key(&channel) {
            self.kem_of(to).ok_or(Error::UnconfirmedKey)?;
            self.channels.insert(
                channel.clone(),
                Channel::direct(channel.clone(), me.clone(), to.clone()),
            );
        }
        Ok(channel)
    }

    /// The other member of a direct channel that `me` is a member of.
    pub fn direct_peer(&self, me: &PublicKey, channel: &ChannelId) -> Option<PublicKey> {
        self.channels.get(channel)?.direct_peer(me).cloned()
    }

    /// The KEM key that `who` has confirmed as a current member of a group
    /// channel held here.
    ///
    /// A member's KEM key is stated by whoever admitted it. It is confirmed
    /// once the member has written an entry under that admission: an entry
    /// signs the membership it was written under, and a node writes none
    /// where the key recorded for its identity is not its own
    /// ([`Error::WrongKey`]). A creator states its own key. `None` when no
    /// channel confirms a key, and when two channels confirm different
    /// ones.
    pub fn kem_of(&mut self, who: &PublicKey) -> Option<KemPublicKey> {
        let mut confirmed: Option<KemPublicKey> = None;
        for channel in self.channels.values_mut() {
            let Some(key) = channel.confirmed_kem(who) else {
                continue;
            };
            if confirmed.as_ref().is_some_and(|held| *held != key) {
                return None;
            }
            confirmed = Some(key);
        }
        confirmed
    }

    /// Refuses an entry of `me` under a membership that records a KEM key
    /// for it other than its own.
    fn own_key(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        auth: &[MsgId],
    ) -> crate::Result<()> {
        let own = &self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .kem_public;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        if replica.is_direct() || auth.is_empty() {
            return Ok(());
        }
        match replica.members_at(auth).get(me) {
            Some(member) if member.kem_key != *own => Err(Error::WrongKey),
            _ => Ok(()),
        }
    }

    fn replica(&mut self, channel: &ChannelId) -> crate::Result<&mut Channel> {
        self.channels.get_mut(channel).ok_or(Error::UnknownChannel)
    }

    /// Current members of a group channel.
    pub fn members(&mut self, channel: &ChannelId) -> crate::Result<BTreeMap<PublicKey, Member>> {
        Ok(self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?
            .members())
    }

    /// IDs of every valid entry held for `channel`, regardless of reader.
    pub fn valid_ids(&mut self, channel: &ChannelId) -> crate::Result<BTreeSet<MsgId>> {
        Ok(self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?
            .valid_ids())
    }

    /// A held entry as signed, sealed body included.
    pub fn export(&self, channel: &ChannelId, id: &MsgId) -> Option<Signed<Envelope>> {
        self.channels.get(channel)?.entry(id)?.signed.clone()
    }

    /// Number of entries held for `channel`, valid or not.
    pub fn held(&self, channel: &ChannelId) -> usize {
        self.channels.get(channel).map_or(0, Channel::len)
    }

    /// Authors whose log in `channel` is proven forked.
    pub fn forked(&self, channel: &ChannelId) -> BTreeSet<PublicKey> {
        self.channels
            .get(channel)
            .map(|c| c.forks().map(|(author, _)| author.clone()).collect())
            .unwrap_or_default()
    }

    // ---- sync -------------------------------------------------------------

    /// Advances the node to `now_ms`. The driver calls this periodically.
    ///
    /// Creates missing key epochs and advances coordination contracts.
    pub fn tick(&mut self, now_ms: u64) {
        self.expire_version_observations(now_ms);
        self.maintain(now_ms);
        self.expire_subs(now_ms);
        self.coordinate(now_ms);
        self.coordinate_quorums(now_ms);
    }
}
