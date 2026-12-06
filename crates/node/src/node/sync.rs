//! Anti-entropy, envelope transfer, and fork propagation.

use std::collections::BTreeMap;

use airc_crypto::PublicKey;
use airc_net::{Datagram, PeerId};
use airc_proto::{ChannelId, Envelope, MsgId, Signed, Summary, TransportBinding, Wire, limits};

use super::{BINDING_TTL_MS, MAX_JOIN_REQUESTS, Node, Stored};
use crate::channel::Channel;

impl Node {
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
        if let Some(sub) = &verified.envelope.sub
            && metered.is_some()
            && !self.interested_in(&channel, sub)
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
                    if let Some(subscriptions) = self.subscriptions.get(channel) {
                        summary.subscribed = Self::interest(subscriptions, replica, &self.registry);
                    }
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

    pub(super) fn emit(&mut self, to: &PeerId, wire: &Wire) -> crate::Result<()> {
        self.outbox.push(Datagram {
            from: self.peer.clone(),
            to: to.clone(),
            bytes: wire.to_bytes()?,
        });
        Ok(())
    }
}
