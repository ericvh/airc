//! Identities, channel replicas, and the sync protocol.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Entropy, KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey};
use airc_net::{Datagram, PeerId};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, Content, ContractOp, Declaration, Delegation, EndReason,
    Envelope, EpochKeys, Genesis, Grant, HistoryAccess, IdemKey, JoinRequest, KeyBundle, KeyUpdate,
    MsgId, Observer, ParticipantKind, Role, Sealed, Signed, Slot, SubChange, SubOp, Summary,
    TransportBinding, TransportKind, Wire, Wrap, limits, verify_chain,
};

use crate::acl::Member;
use crate::channel::{Channel, Locals, Outcome, Reader, Reject};
use crate::contract::Contract;
use crate::subchannel::{self, Subchannel};

/// How long an admin other than the first waits before creating a missing
/// key epoch itself.
const REKEY_DELAY_MS: u64 = 5_000;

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
    /// The entry would exceed the channel's hop limit: it answers a chain
    /// of agent-authored entries that is already as long as allowed.
    #[error("hop limit reached")]
    HopLimit,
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

/// Earlier epoch keys carried by one entry. Further ones follow in
/// entries of their own, so that the number of epochs a channel has had
/// does not bound what a new member can be given.
const KEYS_PER_ENTRY: usize = 128;

/// Time between two answers to key requests of one member.
const KEY_REQUEST_INTERVAL_MS: u64 = 60_000;

/// A recipient of a key update, its KEM key, and the earlier epoch keys it
/// is given.
type Recipient = (PublicKey, KemPublicKey, Vec<(MsgId, EpochKeys)>);

/// Every member as a recipient of a new epoch only.
fn recipients_of(members: &BTreeMap<PublicKey, Member>) -> Vec<Recipient> {
    members
        .iter()
        .map(|(identity, member)| (identity.clone(), member.kem_key.clone(), Vec::new()))
        .collect()
}

/// Position and references of an entry about to be written.
struct Draft {
    hops: u8,
    seq: u64,
    prev: Option<MsgId>,
    control_prev: Option<MsgId>,
    sub: Option<MsgId>,
    parents: Vec<MsgId>,
    auth: Vec<MsgId>,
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
        /// The new patterns, in sorted order.
        patterns: BTreeSet<String>,
    },
}

/// Bound on what a node accepts from one owner in one channel.
///
/// The allowance is a token bucket per owner and channel: it starts full
/// and refills continuously. An envelope that does not fit is dropped; the
/// sync exchange offers it again later. The bound is local policy and has
/// no effect on which entries are valid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quota {
    /// Envelopes accepted at once.
    pub burst_entries: u64,
    /// Envelopes regained per second.
    pub entries_per_second: u64,
    /// Bytes accepted at once.
    pub burst_bytes: u64,
    /// Bytes regained per second.
    pub bytes_per_second: u64,
}

impl Default for Quota {
    fn default() -> Self {
        Self {
            burst_entries: 4096,
            entries_per_second: 32,
            burst_bytes: 16 << 20,
            bytes_per_second: 128 << 10,
        }
    }
}

/// Remaining allowance of one owner in one channel, in thousandths.
struct Bucket {
    entries: u64,
    bytes: u64,
    at_ms: u64,
}

/// A protocol participant holding one or more identities.
pub struct Node {
    registry: Registry,
    peer: PeerId,
    transport: TransportKind,
    locals: BTreeMap<PublicKey, Local>,
    kem_secrets: Locals,
    entropy: Box<dyn Entropy + Send>,
    /// When each channel was first seen without a usable key epoch.
    keyless_since: BTreeMap<ChannelId, u64>,
    /// When each open key request was first seen.
    requested_since: BTreeMap<(ChannelId, MsgId), u64>,
    /// When each member's key request was last answered.
    answered_at: BTreeMap<(ChannelId, PublicKey), u64>,
    /// When each local identity last wrote a key request by itself.
    requested_at: BTreeMap<(ChannelId, PublicKey), u64>,
    channels: BTreeMap<ChannelId, Channel>,
    /// Identities each endpoint has proven it speaks for.
    peers: BTreeMap<PeerId, BTreeSet<PublicKey>>,
    cursors: BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    subscriptions: BTreeMap<(PublicKey, ChannelId), BTreeSet<String>>,
    peer_subscriptions: BTreeMap<PeerId, BTreeMap<ChannelId, BTreeSet<MsgId>>>,
    outbox: Vec<Datagram>,
    /// What was stored since the last [`Node::take_stored`].
    stored: Vec<Stored>,
    /// Join requests received since the last [`Node::take_join_requests`].
    joins: Vec<JoinRequest>,
    quota: Option<Quota>,
    buckets: BTreeMap<(ChannelId, PublicKey), Bucket>,
    throttled: u64,
    /// Requests whose lease the node renews by itself, by local identity
    /// and channel.
    renewing: BTreeSet<(PublicKey, ChannelId, MsgId)>,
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
            locals: BTreeMap::new(),
            kem_secrets: BTreeMap::new(),
            entropy,
            keyless_since: BTreeMap::new(),
            requested_since: BTreeMap::new(),
            answered_at: BTreeMap::new(),
            requested_at: BTreeMap::new(),
            channels: BTreeMap::new(),
            peers: BTreeMap::new(),
            cursors: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            peer_subscriptions: BTreeMap::new(),
            outbox: Vec::new(),
            stored: Vec::new(),
            joins: Vec::new(),
            quota: Some(Quota::default()),
            buckets: BTreeMap::new(),
            throttled: 0,
            renewing: BTreeSet::new(),
        }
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
        self.create_channel_with(me, name, observers, limits::DEFAULT_MAX_HOPS, idem, now_ms)
    }

    /// [`Node::create_channel`] with a hop limit: the longest chain of
    /// agent-authored replies that is delivered to agents. The limit is
    /// part of the channel ID.
    pub fn create_channel_with(
        &mut self,
        me: &PublicKey,
        name: &str,
        observers: &[Observer],
        max_hops: u8,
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
            max_hops,
        };
        let id = genesis.channel_id(&self.registry)?;
        if !self.channels.contains_key(&id) {
            self.channels.insert(id.clone(), Channel::group(id.clone()));
        }
        if self.channels[&id].awaiting_genesis() {
            let written = self.draft(me, &id, true).and_then(|draft| {
                let mut recipients: Vec<Recipient> = observers
                    .into_iter()
                    .map(|o| (o.identity, o.kem_key, Vec::new()))
                    .collect();
                recipients.push((me.clone(), creator_kem, Vec::new()));
                let keys = self.key_update(me, &id, draft.seq, true, recipients)?;
                let body = Body::Acl(AclOp::Create(genesis, keys));
                self.commit(me, &id, draft, body, Some(idem), now_ms)
            });
            if let Err(error) = written {
                // No replica is kept of a channel that was not created.
                if self.channels[&id].awaiting_genesis() {
                    self.channels.remove(&id);
                }
                return Err(error);
            }
        }
        Ok(id)
    }

    /// Sets the bound on what is accepted from one owner in one channel.
    /// `None` removes it.
    pub fn set_quota(&mut self, quota: Option<Quota>) {
        self.quota = quota;
        self.buckets.clear();
    }

    /// Number of envelopes dropped for exceeding the quota.
    pub fn throttled(&self) -> u64 {
        self.throttled
    }

    /// Whether one envelope of `bytes` fits the allowance of `owner` in
    /// `channel`. With `take`, it is also taken from the allowance.
    fn admit(
        &mut self,
        channel: &ChannelId,
        owner: &PublicKey,
        bytes: u64,
        now_ms: u64,
        take: bool,
    ) -> bool {
        let Some(quota) = self.quota else {
            return true;
        };
        let full = (
            quota.burst_entries.saturating_mul(1000),
            quota.burst_bytes.saturating_mul(1000),
        );
        let bucket = self
            .buckets
            .entry((channel.clone(), owner.clone()))
            .or_insert(Bucket {
                entries: full.0,
                bytes: full.1,
                at_ms: now_ms,
            });
        let elapsed = now_ms.saturating_sub(bucket.at_ms);
        bucket.at_ms = bucket.at_ms.max(now_ms);
        bucket.entries = full.0.min(
            bucket
                .entries
                .saturating_add(elapsed.saturating_mul(quota.entries_per_second)),
        );
        bucket.bytes = full.1.min(
            bucket
                .bytes
                .saturating_add(elapsed.saturating_mul(quota.bytes_per_second)),
        );
        let cost = bytes.saturating_mul(1000);
        if bucket.entries < 1000 || bucket.bytes < cost {
            self.throttled += 1;
            return false;
        }
        if take {
            bucket.entries -= 1000;
            bucket.bytes -= cost;
        }
        true
    }

    /// Forgets the allowances that have refilled.
    fn prune_buckets(&mut self, now_ms: u64) {
        let Some(quota) = self.quota else {
            self.buckets.clear();
            return;
        };
        let full = (
            quota.burst_entries.saturating_mul(1000),
            quota.burst_bytes.saturating_mul(1000),
        );
        self.buckets.retain(|_, bucket| {
            let elapsed = now_ms.saturating_sub(bucket.at_ms);
            let entries = bucket
                .entries
                .saturating_add(elapsed.saturating_mul(quota.entries_per_second));
            let bytes = bucket
                .bytes
                .saturating_add(elapsed.saturating_mul(quota.bytes_per_second));
            entries < full.0 || bytes < full.1
        });
    }

    /// Envelopes, fork proofs, and local policies stored since the last
    /// call. A driver that appends them to durable storage
    /// and passes them to [`Node::restore`] in the same order after a
    /// restart gets the same replicas, the same known forks, and the same
    /// read positions.
    pub fn take_stored(&mut self) -> Vec<Stored> {
        std::mem::take(&mut self.stored)
    }

    /// Loads something saved from [`Node::take_stored`]. The identities the
    /// node held when it was stored must have been added first. Nothing is
    /// sent and nothing is reported as stored again.
    pub fn restore(&mut self, stored: Stored) {
        let (outbox, kept) = (self.outbox.len(), self.stored.len());
        let peer = self.peer.clone();
        match stored {
            Stored::Envelope(signed) => self.restore_envelope(&peer, signed),
            Stored::Fork(first, second) => self.on_fork(&peer, first, second),
            Stored::Renewal {
                identity,
                channel,
                request,
                enabled,
            } => self.set_renewing(&identity, &channel, &request, enabled),
            Stored::Subscription {
                identity,
                channel,
                patterns,
            } => {
                self.store_subscription(identity, channel, patterns);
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

    fn restore_envelope(&mut self, peer: &PeerId, signed: Signed<Envelope>) {
        if let Ok(verified) = Envelope::open(&signed, &self.registry) {
            let envelope = &verified.envelope;
            self.join(&envelope.channel);
            // A direct channel this node opened starts with its own key
            // operation, which names the other member.
            if let Body::Acl(AclOp::Rekey(keys)) = &envelope.body
                && envelope.channel.is_direct()
                && self.locals.contains_key(&envelope.author)
                && !self.channels.contains_key(&envelope.channel)
                && let Some(other) = keys.recipients().find(|r| **r != envelope.author)
            {
                self.channels.insert(
                    envelope.channel.clone(),
                    Channel::direct(
                        envelope.channel.clone(),
                        envelope.author.clone(),
                        other.clone(),
                    ),
                );
            }
        }
        self.on_envelope(peer, signed, None);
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
        let draft = self.draft(me, channel, false)?;
        let members = self.replica(channel)?.members_at(&draft.auth);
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
                let recipient = (subject.clone(), wrapped_to.clone(), earlier);
                self.key_update(me, channel, draft.seq, false, vec![recipient])?
            }
            Some(_) => {
                later.clear();
                KeyUpdate::default()
            }
            None => {
                let mut recipients = recipients_of(&members);
                recipients.push((subject.clone(), kem_key.clone(), earlier));
                self.key_update(me, channel, draft.seq, true, recipients)?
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
        self.deliver(me, channel, subject, &wrapped_to, later, now_ms)?;
        Ok(id)
    }

    /// Delivers earlier epoch keys to member `to`, [`KEYS_PER_ENTRY`] per
    /// entry.
    fn deliver(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        to: &PublicKey,
        kem_key: &KemPublicKey,
        keys: Vec<(MsgId, EpochKeys)>,
        now_ms: u64,
    ) -> crate::Result<()> {
        for chunk in keys.chunks(KEYS_PER_ENTRY) {
            let draft = self.draft(me, channel, false)?;
            let recipient = (to.clone(), kem_key.clone(), chunk.to_vec());
            let update = self.key_update(me, channel, draft.seq, false, vec![recipient])?;
            let body = Body::Acl(AclOp::Rekey(update));
            self.commit(me, channel, draft, body, None, now_ms)?;
        }
        Ok(())
    }

    /// Asks the admins of `channel` to deliver again the keys local
    /// identity `me` is entitled to. `delivery` names the operation whose
    /// wrap did not open, if that is the cause. Sent automatically when a
    /// wrap for a local identity does not open.
    pub fn request_keys(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        delivery: Option<MsgId>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(me, channel, Body::KeyRequest { delivery }, None, now_ms)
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
        let draft = self.draft(me, channel, false)?;
        let replica = self.replica(channel)?;
        let through_seq = replica.last_seq(subject).map(|(seq, _)| seq);
        let mut members = replica.members_at(&draft.auth);
        if !members.get(subject).is_some_and(|m| m.permanent) {
            members.remove(subject);
        }
        let keys = self.key_update(me, channel, draft.seq, true, recipients_of(&members))?;
        let op = AclOp::Revoke {
            subject: subject.clone(),
            through_seq,
            keys,
        };
        self.commit(me, channel, draft, Body::Acl(op), Some(idem), now_ms)
    }

    /// Leaves a group channel. An admin's node creates the next key epoch.
    pub fn leave(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(me, channel, Body::Acl(AclOp::Leave), Some(idem), now_ms)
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
        if self.existing(me, &channel, Some(idem))?.is_none()
            && self
                .replica(&channel)?
                .epoch_for(me, Chain::Content)
                .is_none()
        {
            let to_kem = to_kem.ok_or(Error::NoKey)?;
            let draft = self.draft(me, &channel, false)?;
            let recipients = vec![
                (me.clone(), self.kem_key(me)?, Vec::new()),
                (to.clone(), to_kem.clone(), Vec::new()),
            ];
            let keys = self.key_update(me, &channel, draft.seq, true, recipients)?;
            self.commit(
                me,
                &channel,
                draft,
                Body::Acl(AclOp::Rekey(keys)),
                None,
                now_ms,
            )?;
        }
        let id = self.send(me, &channel, content, None, idem, now_ms)?;
        Ok((channel, id))
    }

    /// Writes `body` as the next entry of `me` in `channel`.
    ///
    /// Any body other than an ACL operation is sealed under an epoch that
    /// matches the current membership. With a retry key that `me` already
    /// used in the channel, returns the existing entry and writes nothing.
    pub fn author(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author_in(me, channel, None, body, idem, now_ms)
    }

    /// Writes a body in the main channel or one open sub-channel.
    ///
    /// Tagged messages with addressees also write a control notice.
    pub fn author_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, idem)? {
            return Ok(existing);
        }
        let mut draft = self.draft(me, channel, false)?;
        if let Some(sub) = sub {
            if self.subchannel(me, channel, sub)?.archived {
                return Err(Error::ArchivedSubchannel);
            }
            draft.sub = Some(sub.clone());
        }
        if self.locals[me].agent
            && !matches!(
                body,
                Body::Acl(_) | Body::Contract(_) | Body::Subchannel(_) | Body::SubMention { .. }
            )
        {
            let registry = self.registry.clone();
            let replica = self.replica(channel)?;
            let answered = body
                .refers_to()
                .map_or(0, |target| replica.hops(me, target, &registry));
            draft.hops = answered.saturating_add(1);
            if draft.hops > replica.max_hops() {
                return Err(Error::HopLimit);
            }
        }
        let targets = body.content().map(|content| {
            content
                .mentions
                .iter()
                .map(|m| m.target.clone())
                .collect::<Vec<_>>()
        });
        let notice =
            sub.zip(targets.filter(|targets| !targets.is_empty()))
                .map(|(sub, targets)| {
                    let next = Draft {
                        seq: draft.seq.saturating_add(1),
                        sub: None,
                        prev: None,
                        hops: draft.hops,
                        control_prev: draft.control_prev.clone(),
                        parents: draft.parents.clone(),
                        auth: draft.auth.clone(),
                    };
                    (sub, targets, next)
                });
        let body = self.seal_body(me, channel, draft.seq, body)?;
        let first = self.sign_entry(me, channel, draft, body, idem, now_ms)?;
        let second = if let Some((sub, targets, mut draft)) = notice {
            let source = first.0.id.clone();
            draft.prev = Some(source.clone());
            let body = Body::SubMention {
                sub: sub.clone(),
                source,
                targets,
            };
            let body = self.seal_body(me, channel, draft.seq, body)?;
            Some(self.sign_entry(me, channel, draft, body, None, now_ms)?)
        } else {
            None
        };
        let id = self.accept_local(channel, first)?;
        if let Some(second) = second {
            self.accept_local(channel, second)?;
        }
        Ok(id)
    }

    fn seal_body(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        seq: u64,
        body: Body,
    ) -> crate::Result<Body> {
        if matches!(
            body,
            Body::Acl(_) | Body::KeyRequest { .. } | Body::Sealed(_)
        ) {
            return Ok(body);
        }
        let chain = if body.is_control() {
            Chain::Control
        } else {
            Chain::Content
        };
        let (epoch, keys) = self
            .replica(channel)?
            .epoch_for(me, chain)
            .ok_or(Error::NoKey)?;
        let slot = Slot {
            channel,
            author: me,
            seq,
        };
        Ok(Body::Sealed(Sealed::seal(
            slot,
            chain,
            &epoch,
            &keys,
            &body,
            &self.registry,
        )?))
    }

    fn replica(&mut self, channel: &ChannelId) -> crate::Result<&mut Channel> {
        self.channels.get_mut(channel).ok_or(Error::UnknownChannel)
    }

    /// Entry `me` already wrote in `channel` under `idem`.
    fn existing(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: Option<IdemKey>,
    ) -> crate::Result<Option<MsgId>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let replica = self.channels.get(channel).ok_or(Error::UnknownChannel)?;
        Ok(idem.and_then(|key| replica.by_idem(me, &key)).cloned())
    }

    /// Position and references of the next entry of `me` in `channel`.
    fn draft(&self, me: &PublicKey, channel: &ChannelId, genesis: bool) -> crate::Result<Draft> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let replica = self.channels.get(channel).ok_or(Error::UnknownChannel)?;
        let last = replica.last_seq(me);
        let control_prev = last.and_then(|(_, id)| {
            let envelope = &replica.entry(id)?.envelope;
            if envelope.is_sealed_control() {
                Some(id.clone())
            } else {
                envelope.control_prev.clone()
            }
        });
        let mut auth = replica.acl_heads();
        auth.truncate(limits::MAX_AUTH);
        if channel.is_direct() || genesis {
            auth.clear();
        } else if auth.is_empty() {
            return Err(Error::NotSynced);
        }
        let mut skip = auth.clone();
        skip.extend(last.map(|(_, id)| id.clone()));
        Ok(Draft {
            hops: 0,
            seq: last.map_or(0, |(seq, _)| seq + 1),
            prev: last.map(|(_, id)| id.clone()),
            control_prev,
            sub: None,
            parents: replica.parents(&skip),
            auth,
        })
    }

    /// Signs and stores the drafted entry and forwards it.
    fn commit(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let signed = self.sign_entry(me, channel, draft, body, idem, now_ms)?;
        self.accept_local(channel, signed)
    }

    fn sign_entry(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<(airc_proto::Verified, Signed<Envelope>)> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let envelope = Envelope {
            hops: draft.hops,
            seq: draft.seq,
            prev: draft.prev,
            control_prev: draft.control_prev,
            sub: draft.sub,
            parents: draft.parents,
            auth: draft.auth,
            timestamp_ms: now_ms,
            idem,
            ..Envelope::new(channel.clone(), me.clone(), 0, None, body)
        };
        let signed = envelope.seal(&local.secret, &self.registry)?;
        let verified = Envelope::open(&signed, &self.registry)?;
        Ok((verified, signed))
    }

    fn accept_local(
        &mut self,
        channel: &ChannelId,
        (verified, signed): (airc_proto::Verified, Signed<Envelope>),
    ) -> crate::Result<MsgId> {
        let id = verified.id.clone();
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let ingested = replica.ingest(verified, signed, &self.registry, &self.kem_secrets);
        match ingested.outcome {
            Outcome::Accepted => {}
            Outcome::Rejected(reject) => return Err(reject.into()),
            Outcome::Pending => return Err(Error::NotSynced),
            Outcome::Duplicate | Outcome::Fork => return Err(Reject::Forked.into()),
        }
        self.push(channel, &ingested.accepted, None);
        Ok(id)
    }

    /// Builds the key update for the entry of `me` at `seq`: one wrap per
    /// recipient, carrying the keys of a new epoch if `fresh` and whatever
    /// earlier keys of `me` each recipient is to receive.
    fn key_update(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        seq: u64,
        fresh: bool,
        mut recipients: Vec<Recipient>,
    ) -> crate::Result<KeyUpdate> {
        let new = if fresh {
            Some(EpochKeys::generate(
                channel.suite(),
                &self.registry,
                &mut *self.entropy,
            )?)
        } else {
            None
        };
        recipients.sort_by(|a, b| a.0.cmp(&b.0));
        let slot = Slot {
            channel,
            author: me,
            seq,
        };
        let mut wraps = Vec::with_capacity(recipients.len());
        for (recipient, kem, earlier) in recipients {
            let bundle = KeyBundle {
                fresh: new.clone(),
                earlier,
            };
            wraps.push(Wrap::seal(
                slot,
                &recipient,
                &kem,
                &bundle,
                &self.registry,
                &mut *self.entropy,
            )?);
        }
        Ok(KeyUpdate { fresh, wraps })
    }

    /// Creates a key epoch in every group channel that lacks one matching its
    /// membership, which happens after a leave and after concurrent
    /// membership changes.
    ///
    /// The first admin by key order acts at once. Any other admin acts once
    /// the channel has been without a usable epoch for [`REKEY_DELAY_MS`], so
    /// that an absent first admin does not block the channel.
    fn maintain(&mut self, now_ms: u64) {
        let channels: Vec<ChannelId> = self.channels.keys().cloned().collect();
        for channel in &channels {
            self.request_failed(channel, now_ms);
            self.answer_requests(channel, now_ms);
        }
        self.answered_at
            .retain(|_, at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
        self.requested_at
            .retain(|_, at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
        self.prune_buckets(now_ms);
        for channel in channels {
            let replica = self.channels.get_mut(&channel).expect("listed above");
            if replica.is_direct() || replica.awaiting_genesis() || replica.has_usable_epoch() {
                self.keyless_since.remove(&channel);
                continue;
            }
            let members = replica.members();
            let mut admins = members
                .iter()
                .filter(|(_, m)| m.role == Role::Admin)
                .map(|(identity, _)| identity);
            let first = admins.next().cloned();
            let Some(me) = first
                .iter()
                .chain(admins)
                .find(|admin| self.locals.contains_key(*admin))
                .cloned()
            else {
                continue;
            };
            let since = *self.keyless_since.entry(channel.clone()).or_insert(now_ms);
            if first.as_ref() != Some(&me) && now_ms.saturating_sub(since) < REKEY_DELAY_MS {
                continue;
            }
            // A failure leaves the channel keyless until the next call.
            let _ = self.rekey(&me, &channel, now_ms);
        }
    }

    /// Writes a key request for each wrap that did not open for a local
    /// member.
    fn request_failed(&mut self, channel: &ChannelId, now_ms: u64) {
        let replica = self.channels.get_mut(channel).expect("listed");
        let failed = replica.take_failed();
        if failed.is_empty() || replica.is_direct() {
            return;
        }
        let members = replica.members();
        for (me, delivery) in failed {
            // One open request per member, and one per interval: a stream
            // of bad wraps must not become a stream of requests.
            let key = (channel.clone(), me.clone());
            let recent = self
                .requested_at
                .get(&key)
                .is_some_and(|at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
            let replica = self.channels.get(channel).expect("listed");
            if recent || !members.contains_key(&me) || replica.has_open_request(&me) {
                continue;
            }
            if self
                .request_keys(&me, channel, Some(delivery), now_ms)
                .is_ok()
            {
                self.requested_at.insert(key, now_ms);
            }
        }
    }

    /// Delivers to each member with an open key request the keys it is
    /// entitled to.
    ///
    /// The first admin by key order answers at once, any other admin once
    /// the request has been open for [`REKEY_DELAY_MS`]. One member is
    /// answered at most once per [`KEY_REQUEST_INTERVAL_MS`]; requests in
    /// between are dropped.
    fn answer_requests(&mut self, channel: &ChannelId, now_ms: u64) {
        let replica = self.channels.get_mut(channel).expect("listed");
        let open = replica.open_requests();
        self.requested_since
            .retain(|(c, id), _| c != channel || open.iter().any(|(held, _)| held == id));
        if open.is_empty() {
            return;
        }
        let members = replica.members();
        let mut admins = members
            .iter()
            .filter(|(_, m)| m.role == Role::Admin)
            .map(|(identity, _)| identity);
        let first = admins.next().cloned();
        let Some(me) = first
            .iter()
            .chain(admins)
            .find(|admin| self.locals.contains_key(*admin))
            .cloned()
        else {
            return;
        };
        for (id, requester) in open {
            let since = *self
                .requested_since
                .entry((channel.clone(), id.clone()))
                .or_insert(now_ms);
            let Some(member) = members.get(&requester).filter(|_| requester != me) else {
                self.close(channel, &id);
                continue;
            };
            if first.as_ref() != Some(&me) && now_ms.saturating_sub(since) < REKEY_DELAY_MS {
                continue;
            }
            self.close(channel, &id);
            let key = (channel.clone(), requester.clone());
            if self
                .answered_at
                .get(&key)
                .is_some_and(|at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS)
            {
                continue;
            }
            self.answered_at.insert(key, now_ms);
            let kem_key = member.kem_key.clone();
            let replica = self.channels.get_mut(channel).expect("listed");
            let keys = replica.entitled(&me, &requester);
            // A failure leaves the request to the other admins.
            let _ = self.deliver(&me, channel, &requester, &kem_key, keys, now_ms);
        }
    }

    fn close(&mut self, channel: &ChannelId, request: &MsgId) {
        if let Some(replica) = self.channels.get_mut(channel) {
            replica.close_request(request);
        }
        self.requested_since
            .remove(&(channel.clone(), request.clone()));
    }

    fn rekey(&mut self, me: &PublicKey, channel: &ChannelId, now_ms: u64) -> crate::Result<MsgId> {
        let draft = self.draft(me, channel, false)?;
        let members = self.replica(channel)?.members_at(&draft.auth);
        let keys = self.key_update(me, channel, draft.seq, true, recipients_of(&members))?;
        self.commit(
            me,
            channel,
            draft,
            Body::Acl(AclOp::Rekey(keys)),
            None,
            now_ms,
        )
    }

    /// Lists sub-channels visible to this local identity.
    pub fn subchannels(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<Subchannel>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self
            .replica(channel)?
            .subchannels(me, &registry)
            .into_values()
            .collect())
    }

    /// Looks up one sub-channel visible to this local identity.
    pub fn subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: &MsgId,
    ) -> crate::Result<Subchannel> {
        let registry = self.registry.clone();
        self.replica(channel)?
            .subchannels(me, &registry)
            .remove(sub)
            .ok_or(Error::UnknownSubchannel)
    }

    fn sub_admin(&mut self, me: &PublicKey, channel: &ChannelId) -> crate::Result<()> {
        if self
            .replica(channel)?
            .members()
            .get(me)
            .is_some_and(|m| m.role == Role::Admin)
        {
            Ok(())
        } else {
            Err(Reject::Role.into())
        }
    }

    /// Announces a sub-channel. Only a group channel administrator may write it.
    #[allow(clippy::too_many_arguments)]
    pub fn create_subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        parent: Option<MsgId>,
        name: String,
        description: String,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.sub_admin(me, channel)?;
        if let Some(parent) = &parent {
            let parent = self.subchannel(me, channel, parent)?;
            if parent.archived {
                return Err(Error::ArchivedSubchannel);
            }
            if parent.depth >= subchannel::MAX_DEPTH {
                return Err(airc_proto::Error::Invalid("sub-channel is too deeply nested").into());
            }
        }
        let body = Body::Subchannel(SubOp::Create {
            parent,
            name,
            description,
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Changes one sub-channel field under the current membership.
    pub fn edit_subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: &MsgId,
        change: SubChange,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.sub_admin(me, channel)?;
        let state = self.subchannel(me, channel, sub)?;
        let body = Body::Subchannel(SubOp::Edit {
            sub: sub.clone(),
            previous: state.revision(&change).clone(),
            change,
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Replaces the local identity's subscription patterns for a group channel.
    pub fn set_subscriptions(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        patterns: BTreeSet<String>,
    ) -> crate::Result<()> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        if self.replica(channel)?.is_direct() {
            return Err(airc_proto::Error::Invalid("subscription in a direct channel").into());
        }
        if patterns.len() > subchannel::MAX_PATTERNS {
            return Err(airc_proto::Error::Invalid("too many subscription patterns").into());
        }
        for pattern in &patterns {
            subchannel::validate_pattern(pattern)?;
        }
        self.store_subscription(me.clone(), channel.clone(), patterns);
        Ok(())
    }

    fn store_subscription(
        &mut self,
        identity: PublicKey,
        channel: ChannelId,
        patterns: BTreeSet<String>,
    ) {
        let key = (identity.clone(), channel.clone());
        let changed = if patterns.is_empty() {
            self.subscriptions.remove(&key).is_some()
        } else {
            self.subscriptions.insert(key, patterns.clone()).as_ref() != Some(&patterns)
        };
        if changed {
            self.stored.push(Stored::Subscription {
                identity,
                channel,
                patterns,
            });
        }
    }

    /// Stored subscription patterns for this identity and group channel.
    pub fn subscriptions(&self, me: &PublicKey, channel: &ChannelId) -> BTreeSet<String> {
        self.subscriptions
            .get(&(me.clone(), channel.clone()))
            .cloned()
            .unwrap_or_default()
    }

    fn interest(
        subscriptions: &BTreeMap<(PublicKey, ChannelId), BTreeSet<String>>,
        replica: &mut Channel,
        channel: &ChannelId,
        registry: &Registry,
    ) -> BTreeSet<MsgId> {
        let mut subscribed = BTreeSet::new();
        for ((reader, scope), patterns) in subscriptions {
            if scope == channel && replica.has_member(reader) {
                subscribed.extend(
                    replica
                        .subchannels(reader, registry)
                        .into_iter()
                        .filter_map(|(id, sub)| {
                            patterns
                                .iter()
                                .any(|p| subchannel::matches_pattern(p, &sub))
                                .then_some(id)
                        }),
                );
            }
        }
        subscribed
    }

    // ---- reading ----------------------------------------------------------

    /// Valid entries of `channel` that `me` holds the key for, after read
    /// position `after`, oldest first, at most `limit`.
    ///
    /// Positions are local to this identity on this node and follow the
    /// order in which entries became readable. An entry returned once can
    /// later be voided by a revoke or a fork proof and then stops being
    /// returned.
    pub fn read(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.read_in(me, channel, None, after, limit)
    }

    /// Reads one stream with positions independent of other streams.
    pub fn read_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        if let Some(sub) = sub {
            self.subchannel(me, channel, sub)?;
        }
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let (owner, agent) = (&local.owner, local.agent);
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let items = replica
            .read(
                Reader {
                    identity: me,
                    owner,
                    agent,
                },
                sub,
                after,
                limit,
                &self.registry,
            )
            .into_iter()
            .map(|(position, id, body, hops)| {
                let envelope = replica
                    .entry(&id)
                    .expect("read returns held entries")
                    .envelope
                    .clone();
                let (author_owner, kind) =
                    replica.principal(&id).expect("read returns held entries");
                Item {
                    position,
                    owner: author_owner,
                    kind,
                    addressed: envelope.addresses(&body, me, owner),
                    hops,
                    id,
                    envelope,
                    body,
                }
            })
            .collect();
        Ok(items)
    }

    /// Moves the read cursor of `me` in `channel` forward to `position`. A
    /// position behind the cursor is ignored.
    pub fn ack(&mut self, me: &PublicKey, channel: &ChannelId, position: u64) {
        self.ack_in(me, channel, None, position);
    }

    /// Advances the read cursor of one stream.
    pub fn ack_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        position: u64,
    ) {
        let cursor = self
            .cursors
            .entry((me.clone(), channel.clone(), sub.cloned()))
            .or_insert(0);
        *cursor = (*cursor).max(position);
    }

    /// Read cursor of `me` in `channel`.
    pub fn cursor(&self, me: &PublicKey, channel: &ChannelId) -> u64 {
        self.cursor_in(me, channel, None)
    }

    /// Reads the cursor of one stream.
    pub fn cursor_in(&self, me: &PublicKey, channel: &ChannelId, sub: Option<&MsgId>) -> u64 {
        self.cursors
            .get(&(me.clone(), channel.clone(), sub.cloned()))
            .copied()
            .unwrap_or(0)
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
        Some(self.channels.get(channel)?.entry(id)?.signed.clone())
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
        self.maintain(now_ms);
        self.coordinate(now_ms);
    }

    /// Derived state of the contracts of `channel` as `me` reads them.
    pub fn contracts(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<Contract>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self.replica(channel)?.contracts(me, &registry))
    }

    fn contract(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        id: &MsgId,
    ) -> crate::Result<Contract> {
        self.contracts(me, channel)?
            .into_iter()
            .find(|contract| contract.id == *id)
            .ok_or(Error::UnknownContract)
    }

    /// Declares a contract in `channel`. Returns its ID. The arbiter must
    /// be a member.
    pub fn declare(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        declaration: Declaration,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let replica = self.replica(channel)?;
        if !replica.has_member(&declaration.arbiter) {
            return Err(Error::UnknownContract);
        }
        let body = Body::Contract(ContractOp::Declare(declaration));
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Asks for a lease of `token` under `contract`. Returns the request,
    /// which names the lease in later calls. With `renew`, the node asks
    /// for the lease to be extended, without being told, for as long as
    /// the request is not released.
    #[allow(clippy::too_many_arguments)]
    pub fn lease_request(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        token: &str,
        renew: bool,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.contract(me, channel, contract)?;
        if !self.replica(channel)?.may_write(me) {
            return Err(Reject::Role.into());
        }
        let body = Body::Contract(ContractOp::Request {
            contract: contract.clone(),
            token: token.to_owned(),
        });
        let request = self.author(me, channel, body, Some(idem), now_ms)?;
        if renew {
            self.set_renewing(me, channel, &request, true);
        }
        Ok(request)
    }

    /// Asks for the lease granted for `request` to be extended.
    pub fn lease_renew(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        request: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let state = self.contract(me, channel, contract)?;
        let lease = state
            .tokens
            .values()
            .flat_map(|token| &token.leases)
            .find(|lease| lease.request == *request && lease.holder == *me)
            .ok_or(Error::NoLease)?;
        let body = Body::Contract(ContractOp::Renew {
            contract: contract.clone(),
            grant: lease.grant.clone(),
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Withdraws `request`, or gives up the lease granted for it. An admin
    /// may release another member's.
    pub fn lease_release(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        request: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let state = self.contract(me, channel, contract)?;
        let requester = state
            .tokens
            .values()
            .find_map(|token| {
                token
                    .leases
                    .iter()
                    .map(|lease| (&lease.request, &lease.holder))
                    .chain(
                        token
                            .waiting
                            .iter()
                            .map(|entry| (&entry.request, &entry.identity)),
                    )
                    .find_map(|(id, who)| (id == request).then_some(who))
            })
            .ok_or(Error::NoLease)?;
        if requester != me
            && !self
                .replica(channel)?
                .members()
                .get(me)
                .is_some_and(|m| m.role == Role::Admin)
        {
            return Err(Reject::Role.into());
        }
        let body = Body::Contract(ContractOp::Release {
            contract: contract.clone(),
            request: request.clone(),
        });
        let id = self.author(me, channel, body, Some(idem), now_ms)?;
        self.set_renewing(requester, channel, request, false);
        Ok(id)
    }

    /// Sets whether the node renews the lease of `request` by itself.
    pub fn set_renewing(&mut self, me: &PublicKey, channel: &ChannelId, request: &MsgId, on: bool) {
        let key = (me.clone(), channel.clone(), request.clone());
        let changed = if on {
            self.renewing.insert(key)
        } else {
            self.renewing.remove(&key)
        };
        if changed {
            self.stored.push(Stored::Renewal {
                identity: me.clone(),
                channel: channel.clone(),
                request: request.clone(),
                enabled: on,
            });
        }
    }

    /// Requests whose lease the node renews by itself: identity, channel,
    /// request.
    pub fn renewing(&self) -> impl Iterator<Item = &(PublicKey, ChannelId, MsgId)> {
        self.renewing.iter()
    }

    /// Writes the entries contracts call for without anyone asking: as
    /// arbiter, ends leases that were released, have expired, or whose
    /// holder left, extends those whose holder asked, and grants free
    /// slots to waiting requests in the order received; as holder, asks
    /// for an extension once half the lease has passed.
    fn coordinate(&mut self, now_ms: u64) {
        let registry = self.registry.clone();
        let locals: Vec<PublicKey> = self.locals.keys().cloned().collect();
        let channels: Vec<ChannelId> = self.channels.keys().cloned().collect();
        for channel in &channels {
            for me in &locals {
                let replica = self.channels.get_mut(channel).expect("listed");
                let states = replica.contracts(me, &registry);
                if states.is_empty() {
                    continue;
                }
                let members = replica.members();
                let direct = replica.is_direct();
                let positions = states
                    .iter()
                    .any(|state| state.declaration.arbiter == *me)
                    .then(|| replica.contract_positions(me));
                let may_hold = |identity: &PublicKey| {
                    direct
                        || members
                            .get(identity)
                            .is_some_and(|m| m.role >= Role::Writer)
                };
                let mut ops = Vec::new();
                let mut live = BTreeSet::new();
                for state in &states {
                    let contract = &state.id;
                    let arbiter = state.declaration.arbiter == *me && state.complete;
                    for token in state.tokens.values() {
                        let mut holders: Vec<&PublicKey> = Vec::new();
                        for lease in &token.leases {
                            if lease.holder == *me {
                                live.insert(lease.request.clone());
                                let half = state.declaration.lease_ms / 2;
                                if self.renewing.contains(&(
                                    me.clone(),
                                    channel.clone(),
                                    lease.request.clone(),
                                )) && lease.renewal.is_none()
                                    && lease.released.is_none()
                                    && now_ms < lease.deadline_ms
                                    && now_ms.saturating_add(half) >= lease.deadline_ms
                                {
                                    ops.push(ContractOp::Renew {
                                        contract: contract.clone(),
                                        grant: lease.grant.clone(),
                                    });
                                }
                            }
                            if !arbiter {
                                continue;
                            }
                            let reason = if !may_hold(&lease.holder) {
                                Some(EndReason::Removed)
                            } else if lease.released.is_some() {
                                lease.released
                            } else if now_ms >= lease.deadline_ms {
                                Some(EndReason::Expired)
                            } else {
                                None
                            };
                            match (reason, &lease.renewal) {
                                (Some(reason), _) => ops.push(ContractOp::End {
                                    contract: contract.clone(),
                                    grant: lease.grant.clone(),
                                    reason,
                                }),
                                (None, renewal) => {
                                    holders.push(&lease.holder);
                                    if let Some(renew) =
                                        renewal.as_ref().and_then(|id| replica.entry_ref(id))
                                    {
                                        ops.push(ContractOp::Extend {
                                            contract: contract.clone(),
                                            grant: lease.grant.clone(),
                                            renew,
                                        });
                                    }
                                }
                            }
                        }
                        let mut waiting_requests: Vec<_> = token.waiting.iter().collect();
                        if let Some(positions) = &positions {
                            waiting_requests
                                .sort_unstable_by_key(|waiting| positions[&waiting.request]);
                        }
                        for waiting in waiting_requests {
                            if waiting.identity == *me {
                                live.insert(waiting.request.clone());
                            }
                            if !arbiter
                                || holders.len() >= usize::from(state.declaration.slots)
                                || holders.contains(&&waiting.identity)
                                || !may_hold(&waiting.identity)
                            {
                                continue;
                            }
                            let Some(request) = replica.entry_ref(&waiting.request) else {
                                continue;
                            };
                            holders.push(&waiting.identity);
                            ops.push(ContractOp::Grant {
                                contract: contract.clone(),
                                request,
                            });
                        }
                    }
                }
                // A request that is neither waiting nor held is over.
                if states.iter().all(|state| state.complete) {
                    let ended = self
                        .renewing
                        .iter()
                        .filter_map(|(who, at, request)| {
                            (who == me && at == channel && !live.contains(request))
                                .then_some(request.clone())
                        })
                        .collect::<Vec<_>>();
                    for request in ended {
                        self.set_renewing(me, channel, &request, false);
                    }
                }
                for op in ops {
                    // A failure leaves the move to the next call.
                    let _ = self.author(me, channel, Body::Contract(op), None, now_ms);
                }
            }
        }
    }

    /// Starts an anti-entropy round with `peer`.
    pub fn sync(&mut self, peer: &PeerId, now_ms: u64) -> crate::Result<()> {
        let wire = self.sync_message(peer, false, now_ms)?;
        self.emit(peer, &wire)
    }

    /// Processes a datagram. Malformed or unverifiable input is dropped.
    pub fn handle(&mut self, datagram: &Datagram, now_ms: u64) {
        let Ok(wire) = Wire::from_bytes(&datagram.bytes) else {
            return;
        };
        let from = &datagram.from;
        // Failures here are local encoding or signing errors, not peer input.
        let _ = match wire {
            Wire::Sync {
                bindings,
                summaries,
                reply,
            } => self.on_sync(from, &bindings, &summaries, reply, now_ms),
            Wire::Envelopes(items) => {
                if items.len() <= limits::MAX_BATCH {
                    for signed in items {
                        self.on_envelope(from, signed, Some(now_ms));
                    }
                }
                Ok(())
            }
            Wire::Fork { first, second } => {
                self.on_fork(from, first, second);
                Ok(())
            }
            Wire::Join(signed) => {
                if let Ok(opened) = signed.open(&self.registry)
                    && self.joins.len() < MAX_JOIN_REQUESTS
                {
                    self.joins.push(opened.value);
                }
                Ok(())
            }
        };
        self.maintain(now_ms);
    }

    fn on_sync(
        &mut self,
        from: &PeerId,
        bindings: &[Signed<TransportBinding>],
        summaries: &[Summary],
        reply: bool,
        now_ms: u64,
    ) -> crate::Result<()> {
        for binding in bindings {
            let Ok(opened) = binding.open(&self.registry) else {
                continue;
            };
            let binding = opened.value;
            if binding.transport == self.transport
                && binding.node_id == from.0
                && now_ms < binding.not_after_ms
            {
                self.peers
                    .entry(from.clone())
                    .or_default()
                    .insert(binding.identity);
            }
        }
        let identities = self.peers.get(from).cloned().unwrap_or_default();
        let mut peer_interest = BTreeMap::new();
        let mut out = Vec::new();
        // A peer that has not yet opened a direct channel cannot summarize it.
        let mut unopened: Vec<Summary> = Vec::new();
        for (id, replica) in &mut self.channels {
            if replica.is_direct()
                && replica.shared_with(&identities)
                && !summaries.iter().any(|s| s.channel == *id)
            {
                unopened.push(replica.empty_summary());
            }
        }
        for summary in summaries.iter().chain(&unopened) {
            let Some(replica) = self.channels.get_mut(&summary.channel) else {
                continue;
            };
            let missing = replica.missing_for(summary, &identities);
            out.extend(
                missing
                    .chunks(limits::MAX_BATCH)
                    .map(|c| Wire::Envelopes(c.to_vec())),
            );
            if replica.shared_with(&identities) {
                if !summary.subscribed.is_empty() {
                    peer_interest.insert(summary.channel.clone(), summary.subscribed.clone());
                }
                for (author, fork) in replica.forks() {
                    if summary.forks.get(author).is_none_or(|seq| *seq > fork.seq) {
                        out.push(Wire::Fork {
                            first: fork.first.clone(),
                            second: fork.second.clone(),
                        });
                    }
                }
            }
        }
        if peer_interest.is_empty() {
            self.peer_subscriptions.remove(from);
        } else {
            self.peer_subscriptions.insert(from.clone(), peer_interest);
        }
        if !reply {
            out.push(self.sync_message(from, true, now_ms)?);
        }
        out.iter().try_for_each(|wire| self.emit(from, wire))
    }

    /// Offers an envelope to its channel's replica. With `metered`, the
    /// time of arrival, the envelope counts against its owner's quota.
    fn on_envelope(&mut self, from: &PeerId, signed: Signed<Envelope>, metered: Option<u64>) {
        let Ok(verified) = Envelope::open(&signed, &self.registry) else {
            return;
        };
        let channel = verified.envelope.channel.clone();
        if let Some(sub) = &verified.envelope.sub
            && metered.is_some()
            && self.channels.get_mut(&channel).is_none_or(|replica| {
                !Self::interest(&self.subscriptions, replica, &channel, &self.registry)
                    .contains(sub)
            })
        {
            return;
        }
        // The owner whose allowance the envelope counts against. An entry
        // of a non-member is not metered: it is refused or held back, and
        // the number held back is bounded.
        let mut charge = None;
        if let (Some(now_ms), Some(replica)) = (metered, self.channels.get_mut(&channel))
            && replica.entry(&verified.id).is_none()
            && let Some(member) = replica.members().get(&verified.envelope.author)
        {
            let owner = member.owner.clone();
            let bytes = signed.payload().len() as u64;
            if !self.admit(&channel, &owner, bytes, now_ms, false) {
                return;
            }
            charge = Some((owner, bytes, now_ms));
        }
        let id = verified.id.clone();
        if !self.channels.contains_key(&channel) {
            // A direct channel opens on first contact if it is ours.
            let author = &verified.envelope.author;
            let mine = self.locals.keys().find(|local| {
                ChannelId::direct(local, author, &self.registry).is_ok_and(|id| id == channel)
            });
            let Some(mine) = mine.cloned() else {
                return;
            };
            self.channels.insert(
                channel.clone(),
                Channel::direct(channel.clone(), mine, author.clone()),
            );
        }
        let replica = self.channels.get_mut(&channel).expect("replica exists");
        let ingested = replica.ingest(verified, signed, &self.registry, &self.kem_secrets);
        // Only a stored entry uses up allowance: one that is refused or
        // held back can be sent again by anyone, at no cost to its author.
        if let Some((owner, bytes, now_ms)) = charge
            && ingested.accepted.contains(&id)
        {
            self.admit(&channel, &owner, bytes, now_ms, true);
        }
        self.push(&channel, &ingested.accepted, Some(from));
        for author in &ingested.forked {
            self.announce_fork(&channel, author, Some(from));
        }
    }

    fn on_fork(&mut self, from: &PeerId, first: Signed<Envelope>, second: Signed<Envelope>) {
        let (Ok(a), Ok(b)) = (
            Envelope::open(&first, &self.registry),
            Envelope::open(&second, &self.registry),
        ) else {
            return;
        };
        let (x, y) = (&a.envelope, &b.envelope);
        if a.id == b.id || x.channel != y.channel || x.author != y.author || x.seq != y.seq {
            return;
        }
        let Some(replica) = self.channels.get_mut(&x.channel) else {
            return;
        };
        if !replica.concerns(&x.author) {
            return;
        }
        if replica.record_fork(x.author.clone(), x.seq, first, second) {
            self.announce_fork(&x.channel, &x.author, Some(from));
        }
    }

    /// Forwards newly stored entries to every connected endpoint that may
    /// read them, except `source`.
    fn push(&mut self, channel: &ChannelId, ids: &[MsgId], source: Option<&PeerId>) {
        let Some(replica) = self.channels.get_mut(channel) else {
            return;
        };
        self.stored.extend(
            ids.iter()
                .filter_map(|id| replica.entry(id))
                .map(|e| Stored::Envelope(e.signed.clone())),
        );
        let mut out = Vec::new();
        for (peer, identities) in &self.peers {
            if Some(peer) == source {
                continue;
            }
            let mut readable: Vec<Signed<Envelope>> = Vec::new();
            for id in ids {
                let Some(entry) = replica.entry(id) else {
                    continue;
                };
                let wanted = entry.envelope.sub.as_ref().is_none_or(|sub| {
                    self.peer_subscriptions
                        .get(peer)
                        .and_then(|channels| channels.get(channel))
                        .is_some_and(|subs| subs.contains(sub))
                });
                if wanted && identities.iter().any(|i| replica.sent_to(i, id)) {
                    readable.extend(replica.entry(id).map(|entry| entry.signed.clone()));
                }
            }
            for chunk in readable.chunks(limits::MAX_BATCH) {
                out.push((peer.clone(), Wire::Envelopes(chunk.to_vec())));
            }
        }
        for (peer, wire) in out {
            let _ = self.emit(&peer, &wire);
        }
    }

    fn announce_fork(&mut self, channel: &ChannelId, author: &PublicKey, source: Option<&PeerId>) {
        let Some(replica) = self.channels.get_mut(channel) else {
            return;
        };
        let Some(fork) = replica.fork(author) else {
            return;
        };
        let wire = Wire::Fork {
            first: fork.first.clone(),
            second: fork.second.clone(),
        };
        self.stored
            .push(Stored::Fork(fork.first.clone(), fork.second.clone()));
        let targets: Vec<PeerId> = self
            .peers
            .iter()
            .filter(|(peer, identities)| Some(*peer) != source && replica.shared_with(identities))
            .map(|(peer, _)| peer.clone())
            .collect();
        for peer in targets {
            let _ = self.emit(&peer, &wire);
        }
    }

    /// Bindings for every local identity and summaries of the channels shared
    /// with `peer`. A channel still awaiting its genesis is summarized to
    /// every peer, since its members are not yet known.
    fn sync_message(&mut self, peer: &PeerId, reply: bool, now_ms: u64) -> crate::Result<Wire> {
        let mut bindings = Vec::new();
        for (identity, local) in &mut self.locals {
            let fresh = local
                .binding
                .as_ref()
                .is_some_and(|(expires, _)| now_ms + BINDING_TTL_MS / 2 < *expires);
            if !fresh {
                let binding = TransportBinding {
                    identity: identity.clone(),
                    transport: self.transport,
                    node_id: self.peer.0.clone(),
                    not_after_ms: now_ms + BINDING_TTL_MS,
                };
                let signed = Signed::seal(&binding, &local.secret, &self.registry)?;
                local.binding = Some((binding.not_after_ms, signed));
            }
            bindings.extend(local.binding.as_ref().map(|(_, signed)| signed.clone()));
        }
        let identities = self.peers.get(peer).cloned().unwrap_or_default();
        let summaries = self
            .channels
            .iter_mut()
            .filter_map(|(channel, replica)| {
                (replica.awaiting_genesis() || replica.shared_with(&identities)).then(|| {
                    let mut summary = replica.summary();
                    summary.subscribed =
                        Self::interest(&self.subscriptions, replica, channel, &self.registry);
                    summary
                })
            })
            .collect();
        Ok(Wire::Sync {
            bindings,
            summaries,
            reply,
        })
    }

    fn emit(&mut self, to: &PeerId, wire: &Wire) -> crate::Result<()> {
        self.outbox.push(Datagram {
            from: self.peer.clone(),
            to: to.clone(),
            bytes: wire.to_bytes()?,
        });
        Ok(())
    }
}
