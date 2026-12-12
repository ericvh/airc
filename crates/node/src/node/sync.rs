//! Anti-entropy, envelope transfer, and fork propagation.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KeyFingerprint, PublicKey, Registry};
use airc_net::{Bytes, Datagram, MAX_DATAGRAM_BYTES, PeerId};
use airc_proto::NameAdvertisement;
use airc_proto::lifecycle::{ArchiveClaim, DeletionClaim, LifecycleExchange};
use airc_proto::migration::MigrationExchange;
use airc_proto::owner::OwnerExchange;
use airc_proto::{
    Body, ChannelId, Envelope, MsgId, Signed, Summary, TransportBinding, Wire, limits,
};

use super::{Arrival, BINDING_TTL_MS, MAX_JOIN_REQUESTS, Node, OutboundDatagram, Stored};
use crate::channel::MailboxAccess;

/// Bound on the bytes a signed envelope adds to its payload: the payload's
/// length prefix, and a signature of a built-in suite (at most 3,413 bytes)
/// with its suite ID and length prefix.
const SIGNED_FRAMING_BYTES: usize = 16 * 1024;

// A fork proof is one datagram: the wire version, the `Wire::Fork` tag, and
// two signed envelopes of up to `MAX_ENVELOPE_BYTES` each.
const _: () = assert!(
    2 + 2 * (limits::MAX_ENVELOPE_BYTES + SIGNED_FRAMING_BYTES) <= MAX_DATAGRAM_BYTES,
    "a datagram cannot carry a fork proof of two envelopes of the largest size"
);

/// Transport bindings whose signature verified, by their exact bytes,
/// least recently received dropped first. Holds no binding that failed to
/// verify.
pub(super) struct OpenedBindings(hashlink::LruCache<Signed<TransportBinding>, TransportBinding>);

/// Verified transport bindings [`OpenedBindings`] keeps.
const OPENED_BINDINGS: usize = 256;

impl Default for OpenedBindings {
    fn default() -> Self {
        Self(hashlink::LruCache::new(OPENED_BINDINGS))
    }
}

impl OpenedBindings {
    /// The binding `signed` carries when its signature verifies. The same
    /// bytes verify alike: a binding seen before is not verified again.
    fn open(
        &mut self,
        signed: &Signed<TransportBinding>,
        registry: &Registry,
    ) -> Option<TransportBinding> {
        if let Some(binding) = self.0.get(signed) {
            return Some(binding.clone());
        }
        let binding = signed.open(registry).ok()?.value;
        self.0.insert(signed.clone(), binding.clone());
        Some(binding)
    }
}

const PAGE_RANGES: usize = 128;
const PAGE_SUBSCRIPTIONS: usize = 128;
const PAGES_PER_SYNC: usize = 4;
const BINDINGS_PER_FRAME: usize = 32;
/// Retry direct channel discovery if a peer restores an older journal.
const DIRECT_SUMMARY_TTL_MS: u64 = 60_000;

pub(super) fn live_signers(
    bindings: &BTreeMap<PublicKey, u64>,
    now_ms: u64,
) -> impl Iterator<Item = &PublicKey> {
    bindings
        .iter()
        .filter_map(move |(key, expires)| (now_ms < *expires).then_some(key))
}

/// The identities `peer` holds live bindings for at `now_ms`.
pub(super) fn peer_signers<'a>(
    peers: &'a BTreeMap<PeerId, BTreeMap<PublicKey, u64>>,
    peer: &PeerId,
    now_ms: u64,
) -> impl Iterator<Item = &'a PublicKey> {
    peers
        .get(peer)
        .into_iter()
        .flat_map(move |bindings| live_signers(bindings, now_ms))
}

type WithProof<T> = (T, Option<KeyFingerprint>);

fn envelope_batches(envelopes: Vec<WithProof<Signed<Envelope>>>) -> Vec<WithProof<Wire>> {
    let mut frames = Vec::new();
    let mut batch = Vec::new();
    // Postcard length prefixes, version, suite tag, and enum discriminator.
    const FRAME_OVERHEAD: usize = 16;
    const ITEM_OVERHEAD: usize = 16;
    let mut bytes = FRAME_OVERHEAD;
    let mut required_proof = None;
    for (envelope, proof) in envelopes {
        let size = envelope.payload().len() + envelope.signature().bytes.len() + ITEM_OVERHEAD;
        if !batch.is_empty()
            && (required_proof != proof
                || batch.len() == limits::MAX_BATCH
                || bytes + size > MAX_DATAGRAM_BYTES)
        {
            frames.push((Wire::Envelopes(std::mem::take(&mut batch)), required_proof));
            bytes = FRAME_OVERHEAD;
        }
        required_proof = proof;
        bytes += size;
        batch.push(envelope);
    }
    if !batch.is_empty() {
        frames.push((Wire::Envelopes(batch), required_proof));
    }
    frames
}

pub(super) struct PeerInterest {
    received_ms: u64,
    subscribed: BTreeSet<MsgId>,
    retain_since_ms: Option<u64>,
    retain_from_ms: Option<u64>,
}

struct ChannelPages {
    windows: Vec<Summary>,
    subscriptions: Vec<MsgId>,
    required_proof: Option<KeyFingerprint>,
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
        self.lifecycle_transfers.expire(now_ms);
        let frames = self.sync_messages(peer, false, now_ms)?;
        self.emit_frames(peer, &frames)?;
        let retired: Vec<_> = self
            .retired_channels
            .keys()
            .chain(self.purged_groups.keys())
            .cloned()
            .collect();
        for channel in retired {
            self.offer_lifecycle(peer, &channel, now_ms);
        }
        self.sync_owner_contact(peer, now_ms)
    }

    /// Processes a datagram. Malformed or unverifiable input is dropped.
    pub fn handle(&mut self, datagram: &Datagram, now_ms: u64) {
        self.handle_with_address_check(datagram, now_ms, || false);
    }

    /// Processes only a detached owner proof on a paired endpoint.
    pub fn handle_owner_contact(&mut self, datagram: &Datagram, now_ms: u64) {
        if datagram.bytes.len() <= MAX_DATAGRAM_BYTES
            && self.owner_exchanges.paired(&datagram.from)
            && let Ok(frame) = OwnerExchange::from_bytes(&datagram.bytes)
        {
            self.on_owner_exchange(&datagram.from, frame, now_ms);
        }
    }

    /// Processes an authenticated datagram. Version warnings can also
    /// use the driver's knowledge of which endpoints it added by address.
    pub fn handle_with_address_check(
        &mut self,
        datagram: &Datagram,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        self.handle_with_peer_key(datagram, None, now_ms, known_address);
    }

    /// Processes a datagram using the proof on its receiving connection for
    /// that endpoint. Fanout to other peers uses the outbound proof snapshot.
    pub fn handle_with_peer_key(
        &mut self,
        datagram: &Datagram,
        peer_key: Option<PublicKey>,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        let from = &datagram.from;
        let original = match peer_key {
            Some(key) => self.mailbox_peer_keys.insert(from.clone(), key),
            None => self.mailbox_peer_keys.remove(from),
        };
        self.dispatch_datagram(datagram, now_ms, known_address);
        match original {
            Some(key) => self.mailbox_peer_keys.insert(from.clone(), key),
            None => self.mailbox_peer_keys.remove(from),
        };
    }

    fn dispatch_datagram(
        &mut self,
        datagram: &Datagram,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        if datagram.bytes.len() > MAX_DATAGRAM_BYTES {
            return;
        }
        if OwnerExchange::recognizes(&datagram.bytes) {
            self.handle_owner_contact(datagram, now_ms);
            return;
        }
        if MigrationExchange::recognizes(&datagram.bytes) {
            if let Ok(frame) = MigrationExchange::from_bytes(&datagram.bytes) {
                self.on_migration_exchange(&datagram.from, frame, now_ms);
            }
            return;
        }
        if DeletionClaim::recognizes(&datagram.bytes) {
            self.receive_claim::<false>(&datagram.from, &datagram.bytes, now_ms);
            return;
        }
        if ArchiveClaim::recognizes(&datagram.bytes) {
            self.receive_claim::<true>(&datagram.from, &datagram.bytes, now_ms);
            return;
        }
        if LifecycleExchange::recognizes(&datagram.bytes) {
            if let Ok(frame) = LifecycleExchange::from_bytes(&datagram.bytes) {
                self.on_lifecycle_exchange(&datagram.from, frame, now_ms);
            }
            return;
        }
        if NameAdvertisement::recognizes(&datagram.bytes) {
            self.received_name_frame(datagram, now_ms, known_address);
            return;
        }
        if airc_proto::MailboxRegistrationFrame::recognizes(&datagram.bytes) {
            if let Ok(frame) = airc_proto::MailboxRegistrationFrame::from_bytes(&datagram.bytes) {
                self.receive_mailbox_registration_frame(&datagram.from, frame.0, now_ms);
            }
            return;
        }
        if airc_proto::MailboxStatisticsFrame::recognizes(&datagram.bytes) {
            if !self.mailbox
                && let Ok(report) = airc_proto::MailboxStatisticsFrame::from_bytes(&datagram.bytes)
            {
                self.receive_mailbox_statistics(&datagram.from, report, now_ms);
            }
            return;
        }
        let Ok(wire) = Wire::from_bytes(&datagram.bytes) else {
            if datagram
                .bytes
                .first()
                .is_some_and(|first| !airc_proto::supports_wire_version(*first))
            {
                self.received_version_frame(datagram, now_ms, known_address);
            }
            return;
        };
        let from = &datagram.from;
        // A datagram that decodes has a first byte.
        let version = datagram.bytes[0];
        self.inspect_wire_versions(&wire, version, from, now_ms, known_address);
        // Failures here are local encoding or signing errors, not peer input.
        let _ = match wire {
            Wire::Sync {
                bindings,
                summaries,
                reply,
            } => self.on_sync(from, version, &bindings, &summaries, reply, now_ms),
            Wire::Envelopes(items) => {
                for signed in items {
                    self.on_envelope(signed, Arrival::Network { from, now_ms });
                }
                Ok(())
            }
            Wire::Fork { first, second } => {
                self.on_fork(Some(from), first, second);
                Ok(())
            }
            Wire::Fetch { channel, message } => self.on_fetch(from, &channel, &message, now_ms),
            Wire::History(signed) => {
                self.on_history(signed, now_ms);
                Ok(())
            }
            Wire::Join(signed) => {
                if !self.mailbox
                    && self.joins.len() < MAX_JOIN_REQUESTS
                    && let Ok(opened) = signed.open(&self.registry)
                {
                    self.joins.push((from.clone(), opened.value));
                }
                Ok(())
            }
        };
        self.maintain(now_ms);
    }

    fn on_sync(
        &mut self,
        from: &PeerId,
        version: u8,
        bindings: &[Signed<TransportBinding>],
        summaries: &[Summary],
        reply: bool,
        now_ms: u64,
    ) -> crate::Result<()> {
        for signed in bindings {
            // Expiry and the endpoint are checked here, not by the cache.
            let Some(binding) = self.opened_bindings.open(signed, &self.registry) else {
                continue;
            };
            if binding.transport == self.transport
                && binding.node_id == from.0
                && now_ms < binding.not_after_ms
                && self.contacts.accepts_signing_key(&binding.identity)
            {
                self.peers
                    .entry(from.clone())
                    .or_default()
                    .entry(binding.identity)
                    .and_modify(|expires| *expires = (*expires).max(binding.not_after_ms))
                    .or_insert(binding.not_after_ms);
            }
        }
        let identities: BTreeSet<_> = peer_signers(&self.peers, from, now_ms).cloned().collect();
        let mut out = Vec::new();
        let mut mailbox_reports = Vec::new();
        // A peer cannot summarize an unopened direct channel. For an open
        // channel its summary may arrive in another datagram or round.
        let interest = self.peer_interest.get(from);
        let mut unopened: Vec<Summary> = Vec::new();
        let mut offers = Vec::new();
        for (id, replica) in &mut self.channels {
            if !reply
                && replica.is_direct()
                && !summaries.iter().any(|s| s.channel == *id)
                && interest
                    .and_then(|channels| channels.get(id))
                    .is_none_or(|last| {
                        now_ms.saturating_sub(last.received_ms) >= DIRECT_SUMMARY_TTL_MS
                    })
                && replica.shared_with(&identities)
            {
                unopened.push(replica.empty_summary());
            }
        }
        let received = summaries.len();
        for (index, summary) in summaries.iter().chain(&unopened).enumerate() {
            if !self.mailbox_tracks(&summary.channel) {
                continue;
            }
            if index < received && summary.main && summary.window.after.is_none() {
                self.offer_lifecycle(from, &summary.channel, now_ms);
            }
            if !self.archived_peer_ready(from, &summary.channel, now_ms) {
                continue;
            }
            let seat = self.seat_access(&summary.channel, &identities);
            let Some(replica) = self.channels.get_mut(&summary.channel) else {
                continue;
            };
            if self.mailbox
                && !replica.allows_authenticated_mailbox(
                    self.transport,
                    &self.peer.0,
                    self.mailbox_key.as_ref(),
                )
            {
                continue;
            }
            let mailbox = replica.authenticated_mailbox_access(
                self.transport,
                &from.0,
                self.mailbox_peer_keys.get(from),
            );
            // A peer's own summary of a channel it shares, or a mailbox's,
            // is evidence for a signing hold.
            let member = replica.shared_with(&identities);
            let evidence =
                index < received && self.hold.is_some() && (mailbox.is_active() || member);
            if mailbox.is_active() {
                self.peers.entry(from.clone()).or_default();
            }
            let missing =
                replica.missing_for(summary, version, &identities, seat.as_ref(), mailbox);
            if self.mailbox {
                replica.note_mailbox_transfer(0, missing.len() as u64, now_ms);
                if !reply && summary.main && summary.window.after.is_none() {
                    mailbox_reports.extend(replica.mailbox_reports(
                        self.transport,
                        &self.peer.0,
                        self.mailbox_key.as_ref(),
                        &identities,
                        self.mailbox_stalled,
                        now_ms,
                    ));
                }
            }
            out.extend(envelope_batches(missing));
            if (mailbox.is_active() || member || seat.is_some())
                && summary.main
                && summary.window.after.is_none()
            {
                if index < received {
                    self.peer_interest.entry(from.clone()).or_default().insert(
                        summary.channel.clone(),
                        PeerInterest {
                            received_ms: now_ms,
                            subscribed: summary.subscribed.clone(),
                            retain_since_ms: summary.retain_since_ms,
                            retain_from_ms: summary.retain_from_ms,
                        },
                    );
                }
                let proof = if member || seat.is_some() {
                    None
                } else {
                    mailbox.required_proof()
                };
                for (author, fork) in replica.forks() {
                    if !replica.is_archived()
                        && summary.forks.get(author).is_none_or(|seq| *seq > fork.seq)
                    {
                        out.push((
                            Wire::Fork {
                                first: fork.first.clone(),
                                second: fork.second.clone(),
                            },
                            proof,
                        ));
                    }
                }
                if !self.mailbox {
                    offers.push((summary.channel.clone(), proof));
                }
            }
            if evidence {
                self.note_hold_evidence(from, summary, mailbox.is_active());
            }
        }
        for report in mailbox_reports {
            self.send_bytes(from, report.to_bytes()?);
        }
        self.send_mailbox_registrations(from, &identities);
        for (source, proof) in offers {
            self.offer_cutovers(from, &source, proof);
        }
        if !reply {
            out.extend(self.sync_messages(from, true, now_ms)?);
        }
        self.emit_frames(from, &out)
    }

    pub(super) fn on_fork(
        &mut self,
        source: Option<&PeerId>,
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
        if !replica.archived_position(&x.author, x.seq) || !replica.concerns(&x.author) {
            return;
        }
        if replica.record_fork(x.author.clone(), x.seq, first, second) {
            if source.is_some() {
                if replica.is_archived() {
                    self.invalidate_archive_streams(&x.channel);
                } else {
                    self.addressing_pending.insert(x.channel.clone());
                }
            }
            self.announce_fork(&x.channel, &x.author, source);
        }
    }

    /// Forwards newly stored entries to every connected endpoint that may
    /// read them, except `source`.
    pub(super) fn push(
        &mut self,
        channel: &ChannelId,
        ids: &[MsgId],
        source: Option<&PeerId>,
        now_ms: Option<u64>,
    ) {
        if !self.mailbox_tracks(channel) {
            return;
        }
        if !ids.is_empty() {
            self.recheck_archive_after_history(channel);
        }
        let archive = self
            .channels
            .get(channel)
            .filter(|replica| replica.is_archived())
            .and_then(|_| {
                self.offered_lifecycle_proof(channel)
                    .map(|(proof, _)| proof.clone())
            });
        let Some(replica) = self.channels.get_mut(channel) else {
            return;
        };
        for id in ids {
            let Some(entry) = replica.entry(id) else {
                continue;
            };
            let Some(signed) = entry.signed.clone() else {
                continue;
            };
            self.stored_envelopes.push((channel.clone(), id.clone()));
            self.stored.push(match entry.arrived_ms {
                Some(arrived_ms) => Stored::TimedEnvelope { signed, arrived_ms },
                None => Stored::Envelope(signed),
            });
        }
        // Journal replay rebuilds the replica without authorizing transfers.
        let Some(now_ms) = now_ms else { return };
        if self.mailbox
            && !replica.allows_authenticated_mailbox(
                self.transport,
                &self.peer.0,
                self.mailbox_key.as_ref(),
            )
        {
            return;
        }
        let mut out = Vec::new();
        for (peer, identities) in &self.peers {
            if Some(peer) == source
                || (replica.is_archived()
                    && archive.as_ref().is_none_or(|proof| {
                        !self.lifecycle_transfers.peer_knows(peer, proof, now_ms)
                    }))
            {
                continue;
            }
            let mailbox = replica.authenticated_mailbox_access(
                self.transport,
                &peer.0,
                self.mailbox_peer_keys.get(peer),
            );
            let interest = self
                .peer_interest
                .get(peer)
                .and_then(|channels| channels.get(channel));
            let floor = replica
                .retention_floor(interest.and_then(|policy| policy.retain_since_ms))
                .max(interest.and_then(|policy| policy.retain_from_ms));
            let mut readable = Vec::new();
            let mut positions = Vec::new();
            for (index, id) in ids.iter().enumerate() {
                let Some(entry) = replica.entry(id) else {
                    continue;
                };
                // Held past a cutover's boundary, and not passed on.
                if replica.outside_boundary(&entry.envelope.author, entry.envelope.seq) {
                    continue;
                }
                let wanted = replica.retains_at(&entry.envelope, floor)
                    && entry.envelope.sub.as_ref().is_none_or(|sub| {
                        interest.is_some_and(|policy| policy.subscribed.contains(sub))
                    });
                let removes_mailbox = matches!(
                    &entry.envelope.body,
                    Body::Acl(airc_proto::AclOp::Mailbox { transport, endpoint, enabled: false })
                        if *transport == self.transport && endpoint == &peer.0
                );
                // Send the ACL change that withdrew sponsorship before the
                // driver drops the mailbox's derived route and pin.
                let ordinary = mailbox == MailboxAccess::Active
                    || (mailbox == MailboxAccess::Revoked
                        && matches!(&entry.envelope.body, Body::Acl(_)))
                    || removes_mailbox
                    || (wanted && live_signers(identities, now_ms).any(|i| replica.sent_to(i, id)));
                if (ordinary || mailbox.is_active())
                    && let Some(signed) = replica.archive_transfer(id)
                {
                    let proof = if ordinary {
                        None
                    } else {
                        mailbox.required_proof()
                    };
                    readable.push((signed, proof));
                    if self.peers.len() > 1 {
                        positions.push(index);
                    }
                }
            }
            if !readable.is_empty() {
                out.push((peer.clone(), positions, envelope_batches(readable)));
            }
        }
        // Within this push each input position has exactly one transferable
        // representation, including detached bodies. Share only encoded
        // bytes, after each peer's filtering and proof boundaries are known.
        let mut encoded = BTreeMap::new();
        for (peer, positions, batches) in &out {
            let version = self.sync_version_for(peer);
            let mut remaining = positions.as_slice();
            for (wire, proof) in batches {
                if out.len() == 1 {
                    let _ = self.emit_with_proof(peer, wire, *proof);
                    continue;
                }
                let Wire::Envelopes(items) = wire else {
                    unreachable!()
                };
                let (batch, rest) = remaining.split_at(items.len());
                remaining = rest;
                let bytes = encoded
                    .entry((version, batch))
                    .or_insert_with(|| wire.to_bytes_as(version).ok().map(Bytes::from));
                if let Some(bytes) = bytes {
                    self.send_bytes_with_proof(peer, bytes.clone(), *proof);
                }
            }
        }
    }

    pub(super) fn announce_fork(
        &mut self,
        channel: &ChannelId,
        author: &PublicKey,
        source: Option<&PeerId>,
    ) {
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
        if replica.is_archived() {
            return;
        }
        if self.mailbox
            && !replica.allows_authenticated_mailbox(
                self.transport,
                &self.peer.0,
                self.mailbox_key.as_ref(),
            )
        {
            return;
        }
        let targets: Vec<_> = self
            .peers
            .iter()
            .filter(|(peer, _)| Some(*peer) != source)
            .filter_map(|(peer, identities)| {
                if replica.shared_with(identities.keys()) {
                    return Some((peer.clone(), None));
                }
                let mailbox = replica.authenticated_mailbox_access(
                    self.transport,
                    &peer.0,
                    self.mailbox_peer_keys.get(peer),
                );
                mailbox
                    .is_active()
                    .then(|| (peer.clone(), mailbox.required_proof()))
            })
            .collect();
        for (peer, proof) in targets {
            let _ = self.emit_with_proof(&peer, &wire, proof);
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
    ) -> crate::Result<Vec<WithProof<Wire>>> {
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
        let peers = &self.peers;
        let mailbox_scope = self.mailbox_scope.as_ref();
        let pages: Vec<_> = self
            .channels
            .iter_mut()
            .filter(|(channel, _)| mailbox_scope.is_none_or(|scope| scope.contains(*channel)))
            .filter_map(|(channel, replica)| {
                let required_proof = if (replica.awaiting_genesis() && (!self.mailbox || !reply))
                    || replica.shared_with(peer_signers(peers, peer, now_ms))
                {
                    None
                } else {
                    let mailbox = replica.authenticated_mailbox_access(
                        self.transport,
                        &peer.0,
                        self.mailbox_peer_keys.get(peer),
                    );
                    if mailbox == MailboxAccess::None {
                        return None;
                    }
                    mailbox.required_proof()
                };
                let subscriptions = self.subscriptions.get(channel).map_or_default(|settings| {
                    Self::interest(settings, replica, &self.registry)
                        .into_iter()
                        .collect()
                });
                Some(ChannelPages {
                    windows: replica.summary_windows(PAGE_RANGES),
                    subscriptions,
                    required_proof,
                })
            })
            .collect();
        let total = pages.iter().map(ChannelPages::len).sum::<usize>();
        let mut frames = Vec::new();
        let first_bindings = &bindings[..bindings.len().min(BINDINGS_PER_FRAME)];
        if total == 0 {
            frames.push((
                Wire::Sync {
                    bindings: first_bindings.to_vec(),
                    summaries: Vec::new(),
                    reply,
                },
                None,
            ));
        } else {
            let offset =
                &mut self.sync_offsets.entry(peer.clone()).or_default()[usize::from(reply)];
            let count = total.min(PAGES_PER_SYNC);
            for step in 0..count {
                let mut index = (*offset + step) % total;
                for channel in &pages {
                    if index < channel.len() {
                        frames.push((
                            Wire::Sync {
                                bindings: first_bindings.to_vec(),
                                summaries: vec![channel.page(index)],
                                reply: reply || step != 0,
                            },
                            channel.required_proof,
                        ));
                        break;
                    }
                    index -= channel.len();
                }
            }
            *offset = (*offset + count) % total;
        }
        // A joined direct channel without a replica asks every peer, as a
        // group channel awaiting its genesis does.
        if !self.mailbox && !reply {
            frames.extend(self.awaited_direct.iter().map(|channel| {
                (
                    Wire::Sync {
                        bindings: first_bindings.to_vec(),
                        summaries: vec![Summary::empty(channel.clone())],
                        reply: true,
                    },
                    None,
                )
            }));
        }
        frames.extend(bindings.chunks(BINDINGS_PER_FRAME).skip(1).map(|bindings| {
            (
                Wire::Sync {
                    bindings: bindings.to_vec(),
                    summaries: Vec::new(),
                    reply: true,
                },
                None,
            )
        }));
        Ok(frames)
    }

    /// Queues `wire` to `to` in the sync version `to` uses.
    pub(super) fn emit(&mut self, to: &PeerId, wire: &Wire) -> crate::Result<()> {
        self.emit_with_proof(to, wire, None)
    }

    fn emit_frames(&mut self, to: &PeerId, frames: &[WithProof<Wire>]) -> crate::Result<()> {
        frames
            .iter()
            .try_for_each(|(wire, proof)| self.emit_with_proof(to, wire, *proof))
    }

    fn emit_with_proof(
        &mut self,
        to: &PeerId,
        wire: &Wire,
        required_proof: Option<KeyFingerprint>,
    ) -> crate::Result<()> {
        let version = self.sync_version_for(to);
        self.send_bytes_with_proof(to, wire.to_bytes_as(version)?, required_proof);
        Ok(())
    }

    /// Queues a datagram from this endpoint to `to`.
    pub(super) fn send_bytes(&mut self, to: &PeerId, bytes: impl Into<Bytes>) {
        self.send_bytes_with_proof(to, bytes, None);
    }

    pub(super) fn send_bytes_with_proof(
        &mut self,
        to: &PeerId,
        bytes: impl Into<Bytes>,
        required_proof: Option<KeyFingerprint>,
    ) {
        self.outbox.push(OutboundDatagram {
            datagram: Datagram {
                from: self.peer.clone(),
                to: to.clone(),
                bytes: bytes.into(),
            },
            required_proof,
            permit: self.outbound_permit.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Registry, SeededEntropy};

    use super::SIGNED_FRAMING_BYTES;

    #[test]
    fn push_shares_only_matching_authorized_batches() {
        use airc_crypto::{Suite, suites::Classic};
        use airc_net::PeerId;
        use airc_proto::{Content, IdemKey, MIN_WIRE_VERSION, TransportKind, WIRE_VERSION, Wire};

        let mut entropy = SeededEntropy::new(b"shared envelope batches");
        let (signing, _) = Classic.sig_keygen(&mut entropy).unwrap();
        let (kem, _) = Classic.kem_keygen(&mut entropy).unwrap();
        let mut node = super::Node::new(
            Registry::default(),
            PeerId(vec![0]),
            TransportKind::InMemory,
            Box::new(entropy),
        );
        let me = node.add_identity(signing, kem, &[], 0).unwrap();
        let channel = node
            .create_channel(&me, "group", &[], IdemKey([1; 16]), 1)
            .unwrap();
        let peers = [1, 2, 3, 4].map(|id| PeerId(vec![id]));
        for peer in &peers[..3] {
            node.peers
                .entry(peer.clone())
                .or_default()
                .insert(me.clone(), 100);
        }
        node.peers.entry(peers[3].clone()).or_default();
        let request = Wire::Sync {
            bindings: vec![],
            summaries: vec![],
            reply: true,
        };
        node.inspect_wire_versions(&request, MIN_WIRE_VERSION, &peers[2], 1, || true);
        node.send(
            &me,
            &channel,
            Content::text("one"),
            None,
            IdemKey([2; 16]),
            2,
        )
        .unwrap();
        let frames = node.take_outbox();
        let bytes = |peer: &PeerId| &frames.iter().find(|f| &f.to == peer).unwrap().bytes;
        assert_eq!(frames.len(), 3);
        assert!(std::ptr::eq(
            bytes(&peers[0]).as_ref(),
            bytes(&peers[1]).as_ref()
        ));
        assert_eq!(bytes(&peers[0])[0], WIRE_VERSION);
        assert_eq!(bytes(&peers[2])[0], MIN_WIRE_VERSION);
        assert_eq!(&bytes(&peers[0])[1..], &bytes(&peers[2])[1..]);
    }

    #[test]
    fn signatures_fit_the_framing_bound() {
        let registry = Registry::default();
        for id in registry.ids() {
            let suite = registry.get(id).unwrap();
            let (secret, _) = suite
                .sig_keygen(&mut SeededEntropy::new(b"framing"))
                .unwrap();
            let signature = suite.sign(&secret, b"fork").unwrap();
            let framed = airc_proto::encode(&signature).unwrap().len() + 10;
            assert!(framed <= SIGNED_FRAMING_BYTES, "suite {id}");
        }
    }
}
