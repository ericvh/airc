//! Identities, channel replicas, and the sync protocol.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Entropy, KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey};
use airc_net::{Datagram, PeerId};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, Content, Delegation, Envelope, EpochKeys, Genesis, Grant,
    HistoryAccess, IdemKey, KeyBundle, KeyUpdate, MsgId, Observer, Role, Sealed, Signed, Slot,
    Summary, TransportBinding, TransportKind, Wire, Wrap, limits, verify_chain,
};

use crate::acl::Member;
use crate::channel::{Channel, Locals, Outcome, Reject};

/// How long an admin other than the first waits before creating a missing
/// key epoch itself.
const REKEY_DELAY_MS: u64 = 5_000;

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
    /// Whether the envelope addresses the reader.
    pub addressed: bool,
}

struct Local {
    secret: SecretKey,
    kem_public: KemPublicKey,
    owner: PublicKey,
    binding: Option<(u64, Signed<TransportBinding>)>,
}

/// Which earlier epoch keys a recipient is given.
#[derive(Clone, Copy)]
enum Earlier {
    None,
    /// Control keys only.
    Control,
    /// Control and content keys.
    All,
}

type Recipient = (PublicKey, KemPublicKey, Earlier);

/// Every member as a recipient of a new epoch only.
fn recipients_of(members: &BTreeMap<PublicKey, Member>) -> Vec<Recipient> {
    members
        .iter()
        .map(|(identity, member)| (identity.clone(), member.kem_key.clone(), Earlier::None))
        .collect()
}

/// Position and references of an entry about to be written.
struct Draft {
    seq: u64,
    prev: Option<MsgId>,
    parents: Vec<MsgId>,
    auth: Vec<MsgId>,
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
    channels: BTreeMap<ChannelId, Channel>,
    /// Identities each endpoint has proven it speaks for.
    peers: BTreeMap<PeerId, BTreeSet<PublicKey>>,
    cursors: BTreeMap<(PublicKey, ChannelId), u64>,
    outbox: Vec<Datagram>,
    /// Envelopes stored since the last [`Node::take_stored`].
    stored: Vec<Signed<Envelope>>,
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
            channels: BTreeMap::new(),
            peers: BTreeMap::new(),
            cursors: BTreeMap::new(),
            outbox: Vec::new(),
            stored: Vec::new(),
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
                binding: None,
            },
        );
        Ok(public)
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
        let mut observers = observers.to_vec();
        observers.sort_by(|a, b| a.identity.cmp(&b.identity));
        let creator_kem = self.kem_key(me)?;
        let genesis = Genesis {
            suite: me.suite,
            creator: me.clone(),
            creator_kem: creator_kem.clone(),
            name: name.to_owned(),
            nonce: idem.0,
            observers: observers.clone(),
        };
        let id = genesis.channel_id(&self.registry)?;
        if !self.channels.contains_key(&id) {
            self.channels.insert(id.clone(), Channel::group(id.clone()));
        }
        if self.channels[&id].awaiting_genesis() {
            let draft = self.draft(me, &id, true)?;
            let mut recipients: Vec<Recipient> = observers
                .into_iter()
                .map(|o| (o.identity, o.kem_key, Earlier::None))
                .collect();
            recipients.push((me.clone(), creator_kem, Earlier::None));
            let keys = self.key_update(me, &id, draft.seq, true, recipients)?;
            let body = Body::Acl(AclOp::Create(genesis, keys));
            self.commit(me, &id, draft, body, Some(idem), now_ms)?;
        }
        Ok(id)
    }

    /// Envelopes stored since the last call, in the order they were
    /// accepted. A driver that appends them to durable storage and passes
    /// them to [`Node::restore`] in the same order after a restart gets the
    /// same replicas and the same read positions.
    ///
    /// Fork proofs are not included: an author's fork is found again only
    /// when a peer shows the conflicting entry again.
    pub fn take_stored(&mut self) -> Vec<Signed<Envelope>> {
        std::mem::take(&mut self.stored)
    }

    /// Loads an envelope saved from [`Node::take_stored`]. The identities
    /// the node held when the envelope was stored must have been added
    /// first. Nothing is sent and the envelope is not reported as stored
    /// again.
    pub fn restore(&mut self, signed: Signed<Envelope>) {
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
        let (outbox, stored) = (self.outbox.len(), self.stored.len());
        let peer = self.peer.clone();
        self.on_envelope(&peer, signed);
        self.outbox.truncate(outbox);
        self.stored.truncate(stored);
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
        let earlier = match history {
            HistoryAccess::Full => Earlier::All,
            HistoryAccess::FromGrant => Earlier::Control,
        };
        let keys = match members.get(subject) {
            // An existing member's role changes nothing about keys. Raising
            // its history access delivers the earlier content keys.
            Some(member) if history > member.history => {
                let recipient = (subject.clone(), member.kem_key.clone(), Earlier::All);
                self.key_update(me, channel, draft.seq, false, vec![recipient])?
            }
            Some(_) => KeyUpdate::default(),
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
        self.commit(me, channel, draft, body, Some(idem), now_ms)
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
                (me.clone(), self.kem_key(me)?, Earlier::None),
                (to.clone(), to_kem.clone(), Earlier::None),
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
        if let Some(existing) = self.existing(me, channel, idem)? {
            return Ok(existing);
        }
        let draft = self.draft(me, channel, false)?;
        let body = if matches!(body, Body::Acl(_) | Body::Sealed(_)) {
            body
        } else {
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
                seq: draft.seq,
            };
            Body::Sealed(Sealed::seal(
                slot,
                chain,
                &epoch,
                &keys,
                &body,
                &self.registry,
            )?)
        };
        self.commit(me, channel, draft, body, idem, now_ms)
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
            seq: last.map_or(0, |(seq, _)| seq + 1),
            prev: last.map(|(_, id)| id.clone()),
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
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let envelope = Envelope {
            seq: draft.seq,
            prev: draft.prev,
            parents: draft.parents,
            auth: draft.auth,
            timestamp_ms: now_ms,
            idem,
            ..Envelope::new(channel.clone(), me.clone(), 0, None, body)
        };
        let signed = envelope.seal(&local.secret, &self.registry)?;
        let verified = Envelope::open(&signed, &self.registry)?;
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
        let held = self.replica(channel)?.held_keys(me);
        recipients.sort_by(|a, b| a.0.cmp(&b.0));
        let slot = Slot {
            channel,
            author: me,
            seq,
        };
        let mut wraps = Vec::with_capacity(recipients.len());
        for (recipient, kem, earlier) in recipients {
            let earlier = match earlier {
                Earlier::None => Vec::new(),
                Earlier::Control => held
                    .iter()
                    .map(|(id, keys)| (id.clone(), keys.control_only()))
                    .collect(),
                Earlier::All => held.clone(),
            };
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
        let owner = &self.locals.get(me).ok_or(Error::UnknownIdentity)?.owner;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let items = replica
            .read(me, after, limit, &self.registry)
            .into_iter()
            .map(|(position, id, body)| {
                let envelope = replica
                    .entry(&id)
                    .expect("read returns held entries")
                    .envelope
                    .clone();
                Item {
                    position,
                    addressed: envelope.addresses(&body, me, owner),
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
        let cursor = self
            .cursors
            .entry((me.clone(), channel.clone()))
            .or_insert(0);
        *cursor = (*cursor).max(position);
    }

    /// Read cursor of `me` in `channel`.
    pub fn cursor(&self, me: &PublicKey, channel: &ChannelId) -> u64 {
        self.cursors
            .get(&(me.clone(), channel.clone()))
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
    /// Creates missing key epochs (see `maintain`). Reserved also for the
    /// entries a node writes without its agent in the loop under coordination
    /// contracts.
    pub fn tick(&mut self, now_ms: u64) {
        self.maintain(now_ms);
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
                        self.on_envelope(from, signed);
                    }
                }
                Ok(())
            }
            Wire::Fork { first, second } => {
                self.on_fork(from, first, second);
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
                for (author, fork) in replica.forks() {
                    let stale = summary.have.iter().any(|log| {
                        log.author == *author && log.ranges.iter().any(|(_, end)| *end >= fork.seq)
                    });
                    if stale {
                        out.push(Wire::Fork {
                            first: fork.first.clone(),
                            second: fork.second.clone(),
                        });
                    }
                }
            }
        }
        if !reply {
            out.push(self.sync_message(from, true, now_ms)?);
        }
        out.iter().try_for_each(|wire| self.emit(from, wire))
    }

    fn on_envelope(&mut self, from: &PeerId, signed: Signed<Envelope>) {
        let Ok(verified) = Envelope::open(&signed, &self.registry) else {
            return;
        };
        let channel = verified.envelope.channel.clone();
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
                .map(|e| e.signed.clone()),
        );
        let mut out = Vec::new();
        for (peer, identities) in &self.peers {
            if Some(peer) == source {
                continue;
            }
            let mut readable: Vec<Signed<Envelope>> = Vec::new();
            for id in ids {
                if identities.iter().any(|i| replica.sent_to(i, id)) {
                    readable.extend(replica.entry(id).map(|e| e.signed.clone()));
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
            .values_mut()
            .filter_map(|replica| {
                (replica.awaiting_genesis() || replica.shared_with(&identities))
                    .then(|| replica.summary())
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
