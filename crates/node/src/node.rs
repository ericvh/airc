//! Identities, channel replicas, and the sync protocol.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry, SecretKey};
use airc_net::{Datagram, PeerId};
use airc_proto::{
    AclOp, Body, ChannelId, Content, Delegation, Envelope, Genesis, Grant, HistoryAccess, IdemKey,
    MsgId, Observer, Role, Signed, Summary, TransportBinding, TransportKind, Wire, decode_strict,
    encode, limits, verify_chain,
};

use crate::acl::Member;
use crate::channel::{Channel, Outcome, Reject};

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
    /// The envelope. Content from other owners is untrusted input.
    pub envelope: Envelope,
    /// Whether the envelope addresses the reader.
    pub addressed: bool,
}

struct Local {
    secret: SecretKey,
    owner: PublicKey,
    binding: Option<(u64, Signed<TransportBinding>)>,
}

/// A protocol participant holding one or more identities.
pub struct Node {
    registry: Registry,
    peer: PeerId,
    transport: TransportKind,
    locals: BTreeMap<PublicKey, Local>,
    channels: BTreeMap<ChannelId, Channel>,
    /// Identities each endpoint has proven it speaks for.
    peers: BTreeMap<PeerId, BTreeSet<PublicKey>>,
    cursors: BTreeMap<(PublicKey, ChannelId), u64>,
    outbox: Vec<Datagram>,
}

impl Node {
    /// Node reachable at `peer` over `transport`.
    pub fn new(registry: Registry, peer: PeerId, transport: TransportKind) -> Self {
        Self {
            registry,
            peer,
            transport,
            locals: BTreeMap::new(),
            channels: BTreeMap::new(),
            peers: BTreeMap::new(),
            cursors: BTreeMap::new(),
            outbox: Vec::new(),
        }
    }

    /// Transport endpoint of this node.
    pub fn peer_id(&self) -> &PeerId {
        &self.peer
    }

    /// Adds an identity. `chain` is its delegation chain, root first, and is
    /// empty for an owner key.
    pub fn add_identity(
        &mut self,
        secret: SecretKey,
        chain: &[Signed<Delegation>],
        now_ms: u64,
    ) -> crate::Result<PublicKey> {
        let public = self.registry.get(secret.suite)?.sig_public(&secret)?;
        let principal = verify_chain(chain, &public, None, now_ms, &self.registry)?;
        self.locals.insert(
            public.clone(),
            Local {
                secret,
                owner: principal.owner,
                binding: None,
            },
        );
        Ok(public)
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

    /// Creates a group channel. Repeating the call with the same arguments
    /// returns the same channel and writes nothing.
    ///
    /// `observers` read everything in the channel for its whole life and
    /// cannot be changed later.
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
        let genesis = Genesis {
            suite: me.suite,
            creator: me.clone(),
            name: name.to_owned(),
            nonce: idem.0,
            observers,
        };
        let id = genesis.channel_id(&self.registry)?;
        if !self.channels.contains_key(&id) {
            self.channels.insert(id.clone(), Channel::group(id.clone()));
        }
        if self.channels[&id].awaiting_genesis() {
            self.author(
                me,
                &id,
                Body::Acl(AclOp::Create(genesis)),
                Some(idem),
                now_ms,
            )?;
        }
        Ok(id)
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
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        chain: &[Signed<Delegation>],
        role: Role,
        history: HistoryAccess,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let grant = Grant {
            subject: subject.clone(),
            chain: chain.to_vec(),
            role,
            history,
        };
        self.author(
            me,
            channel,
            Body::Acl(AclOp::Grant(grant)),
            Some(idem),
            now_ms,
        )
    }

    /// Removes `subject`. The subject's entries held by this node stay valid;
    /// later ones that do not acknowledge the revoke are void.
    pub fn revoke(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let through_seq = self
            .channels
            .get(channel)
            .ok_or(Error::UnknownChannel)?
            .last_seq(subject)
            .map(|(seq, _)| seq);
        let op = AclOp::Revoke {
            subject: subject.clone(),
            through_seq,
        };
        self.author(me, channel, Body::Acl(op), Some(idem), now_ms)
    }

    /// Leaves a group channel.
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

    /// Posts a chat message in the direct channel with `to`, opening the
    /// channel if needed. Returns the channel and the message.
    pub fn dm(
        &mut self,
        me: &PublicKey,
        to: &PublicKey,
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
        let id = self.send(me, &channel, content, None, idem, now_ms)?;
        Ok((channel, id))
    }

    /// Writes any body as the next entry of `me` in `channel`.
    ///
    /// With a retry key that `me` already used in the channel, returns the
    /// existing entry and writes nothing.
    pub fn author(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let replica = self.channels.get(channel).ok_or(Error::UnknownChannel)?;
        if let Some(existing) = idem.and_then(|key| replica.by_idem(me, &key)) {
            return Ok(existing.clone());
        }
        let last = replica.last_seq(me);
        let is_create = matches!(body, Body::Acl(AclOp::Create(_)));
        let mut auth = replica.acl_heads();
        auth.truncate(limits::MAX_AUTH);
        if !channel.is_direct() && !is_create && auth.is_empty() {
            return Err(Error::NotSynced);
        }
        let mut skip = auth.clone();
        skip.extend(last.map(|(_, id)| id.clone()));
        let envelope = Envelope {
            seq: last.map_or(0, |(seq, _)| seq + 1),
            prev: last.map(|(_, id)| id.clone()),
            parents: replica.parents(&skip),
            auth: if channel.is_direct() || is_create {
                Vec::new()
            } else {
                auth
            },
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
        let ingested = replica.ingest(verified, signed, &self.registry);
        match ingested.outcome {
            Outcome::Accepted => {}
            Outcome::Rejected(reject) => return Err(reject.into()),
            Outcome::Pending => return Err(Error::NotSynced),
            Outcome::Duplicate | Outcome::Fork => return Err(Reject::Forked.into()),
        }
        self.push(channel, &ingested.accepted, None);
        Ok(id)
    }

    // ---- reading ----------------------------------------------------------

    /// Valid entries of `channel` after read position `after` that `me` may
    /// see, oldest first, at most `limit`.
    ///
    /// Positions are local to this node. An entry returned once can later be
    /// voided by a revoke or a fork proof and then stops being returned.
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
            .read(me, after, limit)
            .into_iter()
            .map(|(position, id)| {
                let envelope = replica
                    .entry(&id)
                    .expect("read returns held entries")
                    .envelope
                    .clone();
                Item {
                    position,
                    addressed: envelope.addresses(me, owner),
                    id,
                    envelope,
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
    /// Reserved for the entries a node writes without its agent in the loop
    /// under coordination contracts: acknowledgements, time witnesses, and
    /// lease renewals. It currently does nothing.
    pub fn tick(&mut self, now_ms: u64) {
        let _ = now_ms;
    }

    /// Starts an anti-entropy round with `peer`.
    pub fn sync(&mut self, peer: &PeerId, now_ms: u64) -> crate::Result<()> {
        let wire = self.sync_message(peer, false, now_ms)?;
        self.emit(peer, &wire)
    }

    /// Processes a datagram. Malformed or unverifiable input is dropped.
    pub fn handle(&mut self, datagram: &Datagram, now_ms: u64) {
        let Ok(wire) = decode_strict::<Wire>(&datagram.bytes) else {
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
        let ingested = replica.ingest(verified, signed, &self.registry);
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
        let mut out = Vec::new();
        for (peer, identities) in &self.peers {
            if Some(peer) == source {
                continue;
            }
            let mut readable: Vec<Signed<Envelope>> = Vec::new();
            for id in ids {
                if identities.iter().any(|i| replica.readable_by(i, id)) {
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
            bytes: encode(wire)?,
        });
        Ok(())
    }
}
