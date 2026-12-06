//! Anti-entropy, envelope transfer, and fork propagation.

use std::collections::BTreeSet;

use airc_crypto::PublicKey;
use airc_net::{Datagram, MAX_DATAGRAM_BYTES, PeerId};
use airc_proto::{
    Body, ChannelId, Envelope, MsgId, Signed, Summary, TransportBinding, Wire, limits,
};

use super::{BINDING_TTL_MS, MAX_JOIN_REQUESTS, Node, Stored};
use crate::channel::{Channel, MailboxAccess};

const PAGE_RANGES: usize = 128;
const PAGE_SUBSCRIPTIONS: usize = 128;
const PAGES_PER_SYNC: usize = 4;
const BINDINGS_PER_FRAME: usize = 32;

fn envelope_batches(envelopes: Vec<Signed<Envelope>>) -> Vec<Wire> {
    let mut frames = Vec::new();
    let mut batch = Vec::new();
    // Postcard length prefixes, version, suite tag, and enum discriminator.
    const FRAME_OVERHEAD: usize = 16;
    const ITEM_OVERHEAD: usize = 16;
    let mut bytes = FRAME_OVERHEAD;
    for envelope in envelopes {
        let size = envelope.payload().len() + envelope.signature().bytes.len() + ITEM_OVERHEAD;
        if batch.len() == limits::MAX_BATCH || bytes + size > MAX_DATAGRAM_BYTES {
            frames.push(Wire::Envelopes(std::mem::take(&mut batch)));
            bytes = FRAME_OVERHEAD;
        }
        bytes += size;
        batch.push(envelope);
    }
    if !batch.is_empty() {
        frames.push(Wire::Envelopes(batch));
    }
    frames
}

pub(super) struct PeerInterest {
    subscribed: BTreeSet<MsgId>,
    retain_since_ms: Option<u64>,
    retain_from_ms: Option<u64>,
}

struct ChannelPages {
    windows: Vec<Summary>,
    subscriptions: Vec<MsgId>,
}

impl ChannelPages {
    fn len(&self) -> usize {
        self.windows.len() * self.subscriptions.len().div_ceil(PAGE_SUBSCRIPTIONS).max(1)
    }

    fn page(&self, index: usize) -> Summary {
        let mut summary = self.windows[index % self.windows.len()].clone();
        let chunk = index / self.windows.len();
        let start = chunk * PAGE_SUBSCRIPTIONS;
        let end = (start + PAGE_SUBSCRIPTIONS).min(self.subscriptions.len());
        summary.subscribed = self.subscriptions[start..end].iter().cloned().collect();
        summary.main = chunk == 0;
        if !summary.main {
            summary.forks.clear();
        }
        summary
    }
}

impl Node {
    /// Starts an anti-entropy round with `peer`.
    pub fn sync(&mut self, peer: &PeerId, now_ms: u64) -> crate::Result<()> {
        let frames = self.sync_messages(peer, false, now_ms)?;
        frames.iter().try_for_each(|wire| self.emit(peer, wire))
    }

    /// Processes a datagram. Malformed or unverifiable input is dropped.
    pub fn handle(&mut self, datagram: &Datagram, now_ms: u64) {
        if datagram.bytes.len() > MAX_DATAGRAM_BYTES {
            return;
        }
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
            Wire::Fetch { channel, message } => self.on_fetch(from, &channel, &message),
            Wire::History(signed) => {
                self.on_history(signed, now_ms);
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
        let mut out = Vec::new();
        // A peer that has not yet opened a direct channel cannot summarize it.
        let mut unopened: Vec<Summary> = Vec::new();
        for (id, replica) in &mut self.channels {
            if !reply
                && replica.is_direct()
                && replica.shared_with(&identities)
                && !summaries.iter().any(|s| s.channel == *id)
            {
                unopened.push(replica.empty_summary());
            }
        }
        for summary in summaries.iter().chain(&unopened) {
            if !self.mailbox_tracks(&summary.channel) {
                continue;
            }
            let Some(replica) = self.channels.get_mut(&summary.channel) else {
                continue;
            };
            if self.mailbox && !replica.allows_mailbox(self.transport, &self.peer.0) {
                continue;
            }
            let mailbox = replica.mailbox_access(self.transport, &from.0);
            if mailbox == MailboxAccess::Active {
                self.peers.entry(from.clone()).or_default();
            }
            let missing = replica.missing_for(summary, &identities, mailbox);
            out.extend(envelope_batches(missing));
            if (mailbox == MailboxAccess::Active || replica.shared_with(&identities))
                && summary.main
                && summary.window.after.is_none()
            {
                self.peer_interest.entry(from.clone()).or_default().insert(
                    summary.channel.clone(),
                    PeerInterest {
                        subscribed: summary.subscribed.clone(),
                        retain_since_ms: summary.retain_since_ms,
                        retain_from_ms: summary.retain_from_ms,
                    },
                );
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
        if !reply {
            out.extend(self.sync_messages(from, true, now_ms)?);
        }
        out.iter().try_for_each(|wire| self.emit(from, wire))
    }

    /// Offers an envelope to its channel's replica. With `metered`, the
    /// time of arrival, the envelope counts against its owner's quota.
    pub(super) fn on_envelope(
        &mut self,
        from: &PeerId,
        signed: Signed<Envelope>,
        metered: Option<u64>,
    ) {
        let Ok(verified) = Envelope::open(&signed, &self.registry) else {
            return;
        };
        let channel = verified.envelope.channel.clone();
        if metered.is_some() && !self.mailbox_tracks(&channel) {
            return;
        }
        if metered.is_some() {
            if self.mailbox {
                let Some(replica) = self.channels.get_mut(&channel) else {
                    return;
                };
                if !matches!(verified.envelope.body, Body::Acl(_))
                    && !replica.allows_mailbox(self.transport, &self.peer.0)
                {
                    return;
                }
            } else if let Some(sub) = &verified.envelope.sub
                && !self.interested_in(&channel, sub)
            {
                return;
            }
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
        let ingested = replica.ingest(
            verified,
            signed,
            &self.registry,
            &self.kem_secrets,
            metered.is_some(),
        );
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

    pub(super) fn on_fork(
        &mut self,
        from: &PeerId,
        first: Signed<Envelope>,
        second: Signed<Envelope>,
    ) {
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
        if !self.mailbox_tracks(&x.channel) {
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
    pub(super) fn push(&mut self, channel: &ChannelId, ids: &[MsgId], source: Option<&PeerId>) {
        if !self.mailbox_tracks(channel) {
            return;
        }
        let Some(replica) = self.channels.get_mut(channel) else {
            return;
        };
        self.stored.extend(
            ids.iter()
                .filter_map(|id| replica.entry(id))
                .filter_map(|e| e.signed.clone())
                .map(Stored::Envelope),
        );
        if self.mailbox && !replica.allows_mailbox(self.transport, &self.peer.0) {
            return;
        }
        let mut out = Vec::new();
        for (peer, identities) in &self.peers {
            if Some(peer) == source {
                continue;
            }
            let mailbox = replica.allows_mailbox(self.transport, &peer.0);
            let interest = self
                .peer_interest
                .get(peer)
                .and_then(|channels| channels.get(channel));
            let floor = replica
                .retention_floor(interest.and_then(|policy| policy.retain_since_ms))
                .max(interest.and_then(|policy| policy.retain_from_ms));
            let mut readable: Vec<Signed<Envelope>> = Vec::new();
            for id in ids {
                let Some(entry) = replica.entry(id) else {
                    continue;
                };
                let wanted = replica.retains_at(&entry.envelope, floor)
                    && entry.envelope.sub.as_ref().is_none_or(|sub| {
                        interest.is_some_and(|policy| policy.subscribed.contains(sub))
                    });
                let removes_mailbox = matches!(
                    &entry.envelope.body,
                    Body::Acl(airc_proto::AclOp::Mailbox { transport, endpoint, enabled: false })
                        if *transport == self.transport && endpoint == &peer.0
                );
                if mailbox
                    || removes_mailbox
                    || (wanted && identities.iter().any(|i| replica.sent_to(i, id)))
                {
                    readable.extend(replica.entry(id).and_then(|entry| entry.signed.clone()));
                }
            }
            out.extend(
                envelope_batches(readable)
                    .into_iter()
                    .map(|wire| (peer.clone(), wire)),
            );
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
        if self.mailbox && !replica.allows_mailbox(self.transport, &self.peer.0) {
            return;
        }
        let targets: Vec<PeerId> = self
            .peers
            .iter()
            .filter(|(peer, identities)| {
                Some(*peer) != source
                    && (replica.shared_with(identities)
                        || replica.allows_mailbox(self.transport, &peer.0))
            })
            .map(|(peer, _)| peer.clone())
            .collect();
        for peer in targets {
            let _ = self.emit(&peer, &wire);
        }
    }

    /// Bindings for every local identity and summaries of the channels shared
    /// with `peer`. A channel still awaiting its genesis is summarized to
    /// every peer, since its members are not yet known.
    fn sync_messages(
        &mut self,
        peer: &PeerId,
        reply: bool,
        now_ms: u64,
    ) -> crate::Result<Vec<Wire>> {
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
        let mailbox_scope = self.mailbox_scope.as_ref();
        let pages: Vec<_> = self
            .channels
            .iter_mut()
            .filter(|(channel, _)| mailbox_scope.is_none_or(|scope| scope.contains(*channel)))
            .filter_map(|(channel, replica)| {
                ((replica.awaiting_genesis() && (!self.mailbox || !reply))
                    || replica.shared_with(&identities)
                    || replica.mailbox_access(self.transport, &peer.0) != MailboxAccess::None)
                    .then(|| {
                        let subscriptions = self
                            .subscriptions
                            .get(channel)
                            .map(|settings| {
                                Self::interest(settings, replica, &self.registry)
                                    .into_iter()
                                    .collect()
                            })
                            .unwrap_or_default();
                        ChannelPages {
                            windows: replica.summary_windows(PAGE_RANGES),
                            subscriptions,
                        }
                    })
            })
            .collect();
        let total = pages.iter().map(ChannelPages::len).sum::<usize>();
        let mut frames = Vec::new();
        let first_bindings = &bindings[..bindings.len().min(BINDINGS_PER_FRAME)];
        if total == 0 {
            frames.push(Wire::Sync {
                bindings: first_bindings.to_vec(),
                summaries: Vec::new(),
                reply,
            });
        } else {
            let offset =
                &mut self.sync_offsets.entry(peer.clone()).or_default()[usize::from(reply)];
            let count = total.min(PAGES_PER_SYNC);
            for step in 0..count {
                let mut index = (*offset + step) % total;
                for channel in &pages {
                    if index < channel.len() {
                        frames.push(Wire::Sync {
                            bindings: first_bindings.to_vec(),
                            summaries: vec![channel.page(index)],
                            reply: reply || step != 0,
                        });
                        break;
                    }
                    index -= channel.len();
                }
            }
            *offset = (*offset + count) % total;
        }
        frames.extend(
            bindings
                .chunks(BINDINGS_PER_FRAME)
                .skip(1)
                .map(|bindings| Wire::Sync {
                    bindings: bindings.to_vec(),
                    summaries: Vec::new(),
                    reply: true,
                }),
        );
        Ok(frames)
    }

    pub(super) fn emit(&mut self, to: &PeerId, wire: &Wire) -> crate::Result<()> {
        self.outbox.push(Datagram {
            from: self.peer.clone(),
            to: to.clone(),
            bytes: wire.to_bytes()?,
        });
        Ok(())
    }
}
