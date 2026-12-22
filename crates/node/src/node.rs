//! Identities, channel replicas, and the sync protocol.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{Entropy, KemPublicKey, KeyFingerprint, PublicKey, Registry};
use airc_net::{Datagram, DatagramPermit, PeerId};
use airc_proto::{
    AclOp, Body, ChannelId, Content, Envelope, Genesis, IdemKey, JoinRequest, MsgId, Observer,
    ParticipantKind, Signed, TransportKind, Wire, limits,
};

use authoring::DraftKind;
use epochs::{KeyRecovery, KeyUpdateKind, Recipient, recipients_of};
use identities::Local;
use ingest::Arrival;
use quota::Bucket;

use crate::acl::Member;
use crate::channel::{Channel, Locals, Reader, Reject, Retention};

pub(crate) mod activity_feed;
mod attachments;
mod authoring;
mod bounded;
mod checkpoint;
mod contacts;
mod continuity;
mod cutover_exchange;
mod exchange;

pub use checkpoint::{Checkpoint, JournalClosures};
pub use quota::Quota;
mod epochs;
mod history;
mod history_archive;
mod history_keys;
mod identities;
mod ingest;
pub mod introduction;
mod leases;
mod lifecycle;
mod lifecycle_exchange;
mod mailboxes;
mod membership;
mod migration;
mod migration_bootstrap;
mod migration_unlock;
mod names;
mod owner_exchange;
mod push;
mod quorum;
mod quota;
mod reading;
mod revisions;
mod rotation;
mod signing_hold;
mod social;
mod stored;
mod subchannels;
mod subs;
mod succession;
mod sync;
mod versions;

pub use crate::error::Error;
pub use attachments::{Attachment, AttachmentUpload};
pub use history_archive::{HistoryExport, HistoryImport};
pub use leases::LeaseRequest;
pub use lifecycle::{LifecycleStatus, PreparedLifecycleReceipt};
pub use mailboxes::{MailboxReport, MailboxStatus};
pub use membership::{MemberAdmission, MemberRoleChange, MemberRoleUpdate};
pub use migration::{ContractPrecondition, MigrationDraft, SuccessorDraft};
pub use push::PushRequest;
pub use quorum::{Ballot, QuorumLeaseRequest};
pub use reading::{SearchMatch, SearchPage};
pub use revisions::{EditMessage, PendingNotice, RetractMessage, Retracted, SealedNotice};
pub use signing_hold::{HoldReason, SigningHold};
pub use social::{
    Activity, ForwardMessage, Reaction, ReactionUpdate, SocialActor, Thread, ThreadWatch,
};
pub use stored::Stored;
pub use subchannels::SubchannelDraft;
pub use subs::{SubGrant, SubIdentityAdmission};
pub use succession::{CutoverEvidence, Succession};
pub use sync::RELAY_WINDOW_MS;
pub use versions::{UnsupportedSuccessor, VersionKind, VersionObservation};

/// Join requests held for the driver. Further ones are dropped.
const MAX_JOIN_REQUESTS: usize = 256;

/// Lifetime of a transport binding issued by this node.
const BINDING_TTL_MS: u64 = 60 * 60 * 1000;

/// One entry returned by [`Node::read`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    /// Read position on this node. Pass it to [`Node::ack`] or as `after`.
    pub position: u64,
    /// Envelope ID.
    pub id: MsgId,
    /// The envelope as signed. Its body is sealed unless it is an ACL
    /// operation. Shared with the replica that holds it.
    pub envelope: Arc<Envelope>,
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
    /// How edits and a retraction changed the entry. For an edited message
    /// `body` is its effective revision; for a retracted one, `body` is the
    /// envelope's body without content.
    pub revision: crate::Revision,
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
    mailbox_seeds: BTreeSet<PeerId>,
    locals: BTreeMap<PublicKey, Local>,
    kem_secrets: Locals,
    entropy: Box<dyn Entropy + Send>,
    key_recovery: KeyRecovery,
    channels: BTreeMap<ChannelId, Channel>,
    contacts: contacts::Contacts,
    migrations: migration::Migrations,
    cutovers: succession::Cutovers,
    lifecycle: lifecycle::LifecycleReceipts,
    lifecycle_transfers: lifecycle_exchange::Transfers,
    /// Deleted replicas awaiting purge, with their opened history discarded.
    /// Their signed evidence supports checkpointing and proof-only routing.
    retired_channels: BTreeMap<ChannelId, Channel>,
    purged_groups: lifecycle::PurgedGroups,
    /// Sources with a committed tombstone later in the journal tail.
    replay_deletions: BTreeSet<ChannelId>,
    /// Imports of multi-part history archives, by manifest ID.
    archive_imports: history_archive::ArchiveImports,
    /// Moderation notices that wait for their direct channel.
    notices: Vec<revisions::QueuedNotice>,
    /// Whether a restored record or checkpoint held a notice in clear.
    clear_notices: bool,
    /// The signing hold in effect, if any.
    hold: Option<signing_hold::SigningHold>,
    /// What peers claimed about held logs.
    hold_claims: signing_hold::Claims,
    cutover_pulls: cutover_exchange::EvidencePulls,
    /// Deliveries of history keys fully installed or found unusable.
    history_absorbed: BTreeSet<MsgId>,
    /// Direct channels joined without a replica, as a successor seat joins
    /// the source it is served: the replica starts with the first key
    /// operation that names both parties.
    awaited_direct: BTreeSet<ChannelId>,
    owner_exchanges: owner_exchange::Exchanges,
    /// Identities each endpoint has proven it speaks for, with the latest
    /// expiration time of each signed binding.
    peers: BTreeMap<PeerId, BTreeMap<PublicKey, u64>>,
    cursors: BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    subscriptions: BTreeMap<ChannelId, subchannels::ChannelSubscriptions>,
    peer_interest: BTreeMap<PeerId, BTreeMap<ChannelId, sync::PeerInterest>>,
    sync_offsets: BTreeMap<PeerId, [usize; 2]>,
    /// When this node last started a sync round with each peer.
    own_rounds: BTreeMap<PeerId, u64>,
    /// Where the signed envelopes of saved entries are read back from.
    saved_rows: Option<Arc<dyn crate::SavedRows>>,
    /// When this node last sent its transport bindings to each peer, their
    /// latest expiry then, and whether the peer has shown it holds them.
    bindings_sent: BTreeMap<PeerId, sync::BindingsSent>,
    /// Entries stored since the outbound datagrams were last taken, to be
    /// forwarded in shared frames.
    pushes: Vec<sync::QueuedPush>,
    /// Entries whose rows the driver wrote, to leave memory once queued
    /// pushes are sent.
    written_rows: Vec<(ChannelId, MsgId)>,
    /// Entries recently sent to each peer, by channel.
    in_transit: BTreeMap<(PeerId, ChannelId), sync::InTransit>,
    /// Peers whose earlier responses still wait in the driver's queue.
    bulk_waiting: BTreeSet<PeerId>,
    /// Summaries of each peer, with their sync version, whose responses
    /// continue once the earlier ones have left.
    pending_pages: BTreeMap<PeerId, Vec<(u8, airc_proto::Summary)>>,
    versions: versions::Observations,
    names: names::Names,
    /// The mailbox process's own key, independent of live connections.
    mailbox_key: Option<PublicKey>,
    /// Proofs for current outbound connections, with the source temporarily
    /// overridden by the inbound connection while handling a datagram.
    mailbox_peer_keys: BTreeMap<PeerId, PublicKey>,
    mailbox_sync_offsets: BTreeMap<PeerId, usize>,
    mailbox_stalled: bool,
    mailbox_reports: hashlink::LruCache<airc_crypto::Digest, mailboxes::MailboxReport>,
    /// Push registrations: the local device's, or those a mailbox received.
    /// Boxed: a node is moved through many frames of a test thread.
    push: Box<push::Push>,
    retention_retries: BTreeMap<(ChannelId, IdemKey), Retention>,
    history: BTreeMap<(ChannelId, MsgId), history::Fetch>,
    outbox: Vec<OutboundDatagram>,
    /// Class given to datagrams queued now; control unless a push or a
    /// sync response sets it.
    sending: crate::SendClass,
    outbound_permit: DatagramPermit,
    /// What was stored since the last [`Node::take_stored`].
    stored: Vec<Stored>,
    /// IDs already computed at admission, in pending envelope order.
    stored_envelopes: Vec<(ChannelId, MsgId)>,
    readable_streams: BTreeSet<ReadableStream>,
    invalidated_streams: BTreeSet<ChannelId>,
    addressed_changes: BTreeSet<PublicKey>,
    sub_addressed_changes: BTreeSet<PublicKey>,
    addressing_pending: BTreeSet<ChannelId>,
    /// Join requests received since the last [`Node::take_join_requests`].
    joins: Vec<(PeerId, JoinRequest)>,
    quota: Option<Quota>,
    buckets: BTreeMap<(ChannelId, PublicKey), Bucket>,
    throttled: u64,
    /// Requests whose lease the node renews by itself, by local identity
    /// and channel.
    renewing: BTreeSet<(PublicKey, ChannelId, MsgId)>,
    /// Entries of discarded replicas, removed since the last checkpoint
    /// was written.
    /// Keys of rows to delete at the next checkpoint: of removed replicas'
    /// entries and authors.
    removed_rows: BTreeSet<Vec<u8>>,
    /// Transport bindings whose signature verified. A peer sends its
    /// bindings with every sync frame.
    opened_bindings: sync::OpenedBindings,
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
            mailbox_seeds: BTreeSet::new(),
            locals: BTreeMap::new(),
            kem_secrets: BTreeMap::new(),
            entropy,
            key_recovery: KeyRecovery::default(),
            channels: BTreeMap::new(),
            contacts: contacts::Contacts::default(),
            migrations: migration::Migrations::default(),
            cutovers: succession::Cutovers::default(),
            lifecycle: lifecycle::LifecycleReceipts::default(),
            lifecycle_transfers: lifecycle_exchange::Transfers::default(),
            retired_channels: BTreeMap::new(),
            purged_groups: lifecycle::PurgedGroups::new(),
            replay_deletions: BTreeSet::new(),
            archive_imports: history_archive::ArchiveImports::new(),
            notices: Vec::new(),
            clear_notices: false,
            hold: None,
            hold_claims: BTreeMap::new(),
            cutover_pulls: cutover_exchange::EvidencePulls::default(),
            history_absorbed: BTreeSet::new(),
            awaited_direct: BTreeSet::new(),
            owner_exchanges: owner_exchange::Exchanges::default(),
            peers: BTreeMap::new(),
            cursors: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            peer_interest: BTreeMap::new(),
            sync_offsets: BTreeMap::new(),
            own_rounds: BTreeMap::new(),
            saved_rows: None,
            bindings_sent: BTreeMap::new(),
            pushes: Vec::new(),
            written_rows: Vec::new(),
            in_transit: BTreeMap::new(),
            bulk_waiting: BTreeSet::new(),
            pending_pages: BTreeMap::new(),
            versions: versions::Observations::default(),
            names: names::Names::default(),
            mailbox_key: None,
            mailbox_peer_keys: BTreeMap::new(),
            mailbox_sync_offsets: BTreeMap::new(),
            mailbox_stalled: false,
            mailbox_reports: hashlink::LruCache::new(256),
            push: Box::default(),
            retention_retries: BTreeMap::new(),
            history: BTreeMap::new(),
            outbox: Vec::new(),
            sending: crate::SendClass::Control,
            outbound_permit: DatagramPermit::default(),
            stored: Vec::new(),
            stored_envelopes: Vec::new(),
            readable_streams: BTreeSet::new(),
            invalidated_streams: BTreeSet::new(),
            addressed_changes: BTreeSet::new(),
            sub_addressed_changes: BTreeSet::new(),
            addressing_pending: BTreeSet::new(),
            joins: Vec::new(),
            quota: Some(Quota::default()),
            buckets: BTreeMap::new(),
            throttled: 0,
            renewing: BTreeSet::new(),
            removed_rows: BTreeSet::new(),
            opened_bindings: sync::OpenedBindings::default(),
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

    /// Limits automatic mailbox provisioning to explicitly configured seed peers.
    pub fn set_mailbox_seeds(&mut self, seeds: BTreeSet<PeerId>) {
        self.mailbox_seeds = seeds;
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
        self.check_join_authority(me, channel, now_ms)?;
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

    /// Sends a full invitation join and accepts lifecycle proof replies
    /// from this issuer until the invitation expires.
    pub fn request_join_until(
        &mut self,
        me: &PublicKey,
        peer: &PeerId,
        channel: &ChannelId,
        secret: [u8; 16],
        expires_ms: u64,
        now_ms: u64,
    ) -> crate::Result<()> {
        if now_ms >= expires_ms {
            return Err(airc_proto::Error::Invalid("the invitation has expired").into());
        }
        self.request_join(me, peer, channel, secret, now_ms)?;
        self.expect_invitation_lifecycle(peer, channel, expires_ms, now_ms);
        Ok(())
    }

    /// Signs admission to a hybrid channel for an authenticated compact exchange.
    /// The driver transports this request and starts tracking after redemption.
    pub fn compact_join(
        &self,
        me: &PublicKey,
        issuer: [u8; 32],
        channel: ChannelId,
        secret: airc_crypto::CompactSecret,
        now_ms: u64,
    ) -> crate::Result<Signed<airc_proto::compact::CompactJoin>> {
        use airc_proto::compact::{CompactJoin, ContactBundle};
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        self.check_join_authority(me, &channel, now_ms)?;
        let request = CompactJoin {
            issuer,
            channel,
            holder: ContactBundle {
                identity: me.clone(),
                kem_key: local.kem_public.clone(),
                chain: local.chain.clone(),
            },
            secret,
        };
        Ok(Signed::seal(&request, &local.secret, &self.registry)?)
    }

    /// Takes the signed join requests and their authenticated sending endpoints.
    /// The driver decides whether an invitation admits the requester or
    /// permits only an offer of lifecycle evidence.
    pub fn take_join_requests(&mut self) -> Vec<(PeerId, JoinRequest)> {
        std::mem::take(&mut self.joins)
    }

    /// Whether `identity` was a member of `channel` and has been removed.
    pub fn removed(&mut self, channel: &ChannelId, identity: &PublicKey) -> crate::Result<bool> {
        Ok(self.replica(channel)?.removed(identity))
    }

    /// Datagrams that can be sent without peer authentication. Use
    /// [`Self::take_outbound`] to send proof-dependent datagrams.
    pub fn take_outbox(&mut self) -> Vec<Datagram> {
        self.take_outbound()
            .into_iter()
            .filter_map(|outbound| {
                outbound
                    .required_proof
                    .is_none()
                    .then_some(outbound.datagram)
            })
            .collect()
    }

    /// Takes queued datagrams with any proof required by their authorization.
    pub fn take_outbound(&mut self) -> Vec<OutboundDatagram> {
        self.send_pushes();
        self.release_written_rows();
        std::mem::take(&mut self.outbox)
    }

    /// Revokes queued frames, including any the transport has taken.
    /// The next sync round regenerates frames from the live replicas.
    pub fn invalidate_outbound(&mut self) {
        self.outbound_permit.revoke();
        self.outbound_permit = DatagramPermit::default();
        self.outbox.clear();
        self.pushes.clear();
    }

    /// Channels this node holds a live replica of.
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
            self.require_not_deleted(id)?;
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
        self.require_lifecycle_writable(&id)?;
        self.authorize_new_genesis(&genesis, &id, now_ms)?;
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
                    self.removed_rows.extend(replica.row_keys());
                }
                return Err(error);
            }
        }
        Ok(id)
    }

    fn authorize_new_genesis(
        &self,
        genesis: &Genesis,
        channel: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<()> {
        self.verify_membership_delegation(
            &genesis.creator_chain,
            &genesis.creator,
            channel,
            now_ms,
        )?;
        for observer in &genesis.observers {
            self.require_current_signer(&observer.identity)?;
        }
        Ok(())
    }

    /// Records queued for the driver, in the order they must be journaled.
    pub fn pending_records(&self) -> &[Stored] {
        &self.stored
    }

    /// Records applied since the last call: envelopes, fork proofs, owner
    /// histories, and local policies. Migration locks are not among them;
    /// see [`Stored`]. A driver that appends them to durable storage
    /// and passes them to [`Node::restore`] in the same order after a
    /// restart gets the same replicas, the same known forks, and the same
    /// read positions.
    pub fn take_stored(&mut self) -> Vec<Stored> {
        self.take_stored_with_ids().0
    }

    /// As [`Self::take_stored`], with the channel and message ID of each
    /// envelope in the batch. Drivers can identify a committed entry
    /// without decoding or hashing the signed bytes again.
    pub fn take_stored_with_ids(&mut self) -> (Vec<Stored>, Vec<(ChannelId, MsgId)>) {
        (
            std::mem::take(&mut self.stored),
            std::mem::take(&mut self.stored_envelopes),
        )
    }

    /// Classify a newly recorded envelope from the reader's existing view.
    /// Does not open uncached bodies, including attachment pieces.
    pub fn inspect_recorded<T>(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        id: &MsgId,
        classify: impl FnOnce(&Body) -> T,
    ) -> Option<T> {
        let (reader, replica, registry) = self.reading(me, channel).ok()?;
        replica.inspect_recorded(reader, id, registry, classify)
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
        self.refresh_pending_addresses();
        std::mem::take(&mut self.addressed_changes)
    }

    /// Identities whose addressed replies in sub-channels changed.
    pub fn take_subchannel_addressed_changes(&mut self) -> BTreeSet<PublicKey> {
        self.refresh_pending_addresses();
        std::mem::take(&mut self.sub_addressed_changes)
    }

    fn refresh_pending_addresses(&mut self) {
        for channel in std::mem::take(&mut self.addressing_pending) {
            self.refresh_addressing_in(&channel);
        }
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
                if replica.refresh_sub_addresses(local.reader(reader), &self.registry) {
                    self.sub_addressed_changes.insert(reader.clone());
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
                replica.refresh_sub_addresses(local.reader(reader), &self.registry);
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

    /// The cipher suites this node uses.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Starts tracking a channel. Entries of a group channel arrive once a
    /// member's node sees a grant for one of this node's identities. A
    /// direct channel that no local identity is a party to, such as the
    /// source of a migration this node holds a successor seat of, starts
    /// with its first key operation: that names both parties, whose keys
    /// derive the channel.
    pub fn join(&mut self, channel: &ChannelId) {
        if self.channels.contains_key(channel) || self.require_not_deleted(channel).is_err() {
            return;
        }
        if channel.is_direct() {
            self.awaited_direct.insert(channel.clone());
        } else {
            let mut replica = Channel::group(channel.clone());
            replica.set_pending_archive(self.lifecycle.pending_boundary(channel));
            self.channels.insert(channel.clone(), replica);
        }
    }

    /// Sets the history a replica keeps, independent of channel access.
    /// Can be called before joining a group channel.
    pub fn set_retention(
        &mut self,
        channel: &ChannelId,
        since_ms: Option<u64>,
        idem: IdemKey,
    ) -> crate::Result<Retention> {
        self.require_not_deleted(channel)?;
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
            self.require_current_direct_parties(me, to)?;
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
            self.require_current_direct_parties(me, to)?;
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

    fn replica(&mut self, channel: &ChannelId) -> crate::Result<&mut Channel> {
        self.require_not_deleted(channel)?;
        self.channels.get_mut(channel).ok_or(Error::UnknownChannel)
    }

    /// The reader of local identity `me`, its replica of `channel`, and the
    /// suite registry, borrowed together.
    fn reading<'a>(
        &'a mut self,
        me: &'a PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<(Reader<'a>, &'a mut Channel, &'a Registry)> {
        self.require_not_deleted(channel)?;
        let reader = self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .reader(me);
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        Ok((reader, replica, &self.registry))
    }

    /// Current members of a group channel.
    pub fn members(&mut self, channel: &ChannelId) -> crate::Result<BTreeMap<PublicKey, Member>> {
        let replica = self.replica(channel)?;
        let mut members = replica.members();
        members.retain(|identity, member| {
            if !replica.permits_archive_member(identity) {
                return false;
            }
            if let Some(archived) = replica.archive_member(identity) {
                member.role = member.role.min(archived.role);
                member.history = member.history.min(archived.history);
            }
            true
        });
        Ok(members)
    }

    /// Effective role of one current group member, including archive limits.
    /// Session checks need no copy of the other members or their delegations.
    pub fn member_role(
        &mut self,
        channel: &ChannelId,
        identity: &PublicKey,
    ) -> Option<airc_proto::Role> {
        let replica = self.channels.get_mut(channel)?;
        if channel.is_direct() || !replica.permits_archive_member(identity) {
            return None;
        }
        let current = replica.lifecycle_routing().members.get(identity)?.role;
        Some(
            replica
                .archive_member(identity)
                .map_or(current, |archived| current.min(archived.role)),
        )
    }

    /// Whether this replica currently admits `identity` in `channel`.
    pub fn has_member(&mut self, channel: &ChannelId, identity: &PublicKey) -> bool {
        self.channels.get_mut(channel).is_some_and(|replica| {
            replica.has_member(identity) && replica.permits_archive_member(identity)
        })
    }

    /// Grant ID and end of this helper's current admission under `issuer`.
    pub fn helper_admission(
        &mut self,
        channel: &ChannelId,
        identity: &PublicKey,
        issuer: &PublicKey,
    ) -> Option<(MsgId, u64)> {
        self.channels
            .get_mut(channel)?
            .helper_admission(identity, issuer)
    }

    /// IDs of every valid entry held for `channel`, regardless of reader.
    pub fn valid_ids(&mut self, channel: &ChannelId) -> crate::Result<BTreeSet<MsgId>> {
        Ok(self.replica(channel)?.valid_ids())
    }

    /// The live channel holding this message ID, without opening its body.
    pub fn channel_holding(&self, id: &MsgId) -> Option<&ChannelId> {
        self.channels
            .iter()
            .find_map(|(channel, replica)| replica.entry(id).map(|_| channel))
    }

    /// A held entry as signed, sealed body included.
    pub fn export(&self, channel: &ChannelId, id: &MsgId) -> Option<Signed<Envelope>> {
        self.channels.get(channel)?.archive_transfer(id)
    }

    /// Number of entries held for `channel`, valid or not.
    pub fn held(&self, channel: &ChannelId) -> usize {
        self.channels.get(channel).map_or(0, Channel::len)
    }

    /// Number of entries held in every channel, valid or not.
    pub fn held_entries(&self) -> usize {
        self.channels
            .values()
            .chain(self.retired_channels.values())
            .map(Channel::len)
            .sum()
    }

    /// Authors whose log in `channel` is proven forked.
    pub fn forked(&self, channel: &ChannelId) -> BTreeSet<PublicKey> {
        self.channels
            .get(channel)
            .map_or_default(|c| c.forks().map(|(author, _)| author.clone()).collect())
    }

    // ---- sync -------------------------------------------------------------

    /// Advances the node to `now_ms`. The driver calls this periodically.
    ///
    /// Creates missing key epochs and advances coordination contracts.
    pub fn tick(&mut self, now_ms: u64) {
        self.tick_with_idle_deadline(now_ms, now_ms);
    }

    /// Advances the node like [`Self::tick`]. Returns true if pending work
    /// needs the normal tick interval before the next idle tick at
    /// `idle_until_ms`. New input can always introduce earlier deadlines.
    pub fn tick_with_idle_deadline(&mut self, now_ms: u64, idle_until_ms: u64) -> bool {
        self.expire_version_observations(now_ms);
        self.expire_names(now_ms);
        self.owner_exchanges.expire(now_ms);
        self.cutover_pulls.expire(now_ms);
        self.lifecycle_transfers.expire(now_ms);
        // Run every phase, even when an earlier one needs a follow-up.
        let recovery = self.maintain(now_ms);
        let subs = self.expire_subs(now_ms, idle_until_ms);
        let leases = self.coordinate(now_ms);
        let quorums = self.coordinate_quorums(now_ms, idle_until_ms);
        self.send_pending_notices(now_ms);
        recovery
            || subs
            || leases
            || quorums
            || !self.notices.is_empty()
            || self.signing_hold().is_some()
    }
}

/// A queued datagram and any peer authentication proof required to send it.
pub struct OutboundDatagram {
    /// Datagram produced by the node.
    pub datagram: Datagram,
    /// Fingerprint that the sending connection must have proven.
    pub required_proof: Option<KeyFingerprint>,
    /// What the datagram carries, which orders a peer's sends (ADR 0086).
    pub class: crate::SendClass,
    /// IDs already known at live batch assembly, bounded separately from the frame.
    pub observed_messages: Vec<MsgId>,
    /// The batch carries more IDs than the observation records.
    pub observed_messages_truncated: bool,
    permit: DatagramPermit,
}

impl OutboundDatagram {
    /// A datagram of `class` that needs no proof and holds a permit no
    /// node revokes, for tests of the processes that send what a node
    /// queues.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn for_test(datagram: Datagram, class: crate::SendClass) -> Self {
        Self {
            datagram,
            required_proof: None,
            class,
            observed_messages: Vec::new(),
            observed_messages_truncated: false,
            permit: DatagramPermit::default(),
        }
    }

    /// Permission to send the queued frame, which the node can revoke.
    pub fn permit(&self) -> &DatagramPermit {
        &self.permit
    }
}
