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

use super::ingest::Arrived;
use super::{Arrival, BINDING_TTL_MS, MAX_JOIN_REQUESTS, Node, OutboundDatagram, Stored, bounded};
use crate::channel::{MailboxAccess, Pacing};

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

/// Held ranges one summary page reports, at most: a channel's windows are
/// cut every this many ranges.
pub const PAGE_RANGES: usize = 128;
/// Subscriptions one summary page names, at most: a window is summarized
/// once per this many subscriptions.
pub const PAGE_SUBSCRIPTIONS: usize = 128;
/// Summary pages one round sends a peer, across the channels shared with
/// it; a per-peer offset rotates through the rest.
pub const PAGES_PER_SYNC: usize = 4;
const BINDINGS_PER_FRAME: usize = 32;
/// Longest time a peer goes without this node's transport bindings while
/// rounds continue, in case a frame that carried them was lost.
const BINDINGS_RESEND_MS: u64 = 60_000;

/// When this node last sent its transport bindings to a peer.
pub(super) struct BindingsSent {
    at_ms: u64,
    /// The identities bound then, with their expiries.
    bound: Vec<(PublicKey, u64)>,
    /// Whether the peer has since summarized a page with held positions,
    /// which it does only for a channel it shares with an identity it
    /// knows of this node.
    acknowledged: bool,
}
/// Retry direct channel discovery if a peer restores an older journal.
const DIRECT_SUMMARY_TTL_MS: u64 = 60_000;
/// The daemon's interval between maintenance rounds. A node that started
/// a round with a peer within it sends that peer no counter-summary: its
/// own round already asks for what it lacks (ADR 0086).
const ROUND_INTERVAL_MS: u64 = 2_000;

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

/// How long after its author wrote it an entry received from a peer is
/// passed on to other peers: the longest a datagram waits to be sent, 30
/// seconds, twice over, for a few hops. An older entry, as a returning
/// member's catch-up is, reaches each peer through that peer's own sync.
pub const RELAY_WINDOW_MS: u64 = 2 * IN_TRANSIT_MS;

/// Entries stored in one event, to be forwarded together.
pub(super) struct QueuedPush {
    channel: ChannelId,
    ids: Vec<MsgId>,
    source: Option<PeerId>,
    now_ms: u64,
}

/// The signature an envelope's verification checks: its run's, which one
/// batch carries once, or its own.
fn signature_to_verify(envelope: &Signed<Envelope>) -> airc_crypto::Signature {
    if envelope.payload().first() == Some(&airc_proto::RUN_ENVELOPE_VERSION)
        && let Ok(proof) = airc_proto::RunProof::decode(envelope.signature())
    {
        return proof.signature;
    }
    envelope.signature().clone()
}

/// `wire` as a peer of sync `version` takes it: a batch of more than
/// [`limits::MAX_BATCH`] envelopes, which sync 11 takes, in batches of that
/// many for an earlier version.
fn for_version(wire: &Wire, version: u8) -> Vec<std::borrow::Cow<'_, Wire>> {
    match wire {
        Wire::Envelopes(batch)
            if batch.len() > limits::MAX_BATCH && version < airc_proto::KEYLESS_WIRE_VERSION =>
        {
            batch
                .chunks(limits::MAX_BATCH)
                .map(|chunk| std::borrow::Cow::Owned(Wire::Envelopes(chunk.to_vec())))
                .collect()
        }
        wire => vec![std::borrow::Cow::Borrowed(wire)],
    }
}

fn envelope_batches(envelopes: Vec<WithProof<Signed<Envelope>>>) -> Vec<WithProof<Wire>> {
    let mut frames = Vec::new();
    let mut batch = Vec::new();
    // Postcard length prefixes, version, suite tag, and enum discriminator.
    const FRAME_OVERHEAD: usize = 16;
    const ITEM_OVERHEAD: usize = 16;
    let mut bytes = FRAME_OVERHEAD;
    let mut required_proof = None;
    // At most [`limits::MAX_BATCH`] signatures to verify in a frame, a run's
    // counted once, and at most [`limits::MAX_BATCH`] envelopes unless they
    // belong to runs: only peers that read runs, which take sync 11
    // batches, receive them (ADR 0090).
    let mut signatures: Vec<airc_crypto::Signature> = Vec::new();
    let mut singles = 0;
    for (envelope, proof) in envelopes {
        let size = envelope.payload().len() + envelope.signature().bytes.len() + ITEM_OVERHEAD;
        let signature = signature_to_verify(&envelope);
        let single = signature == *envelope.signature();
        let new_signature = !signatures.contains(&signature);
        if !batch.is_empty()
            && (required_proof != proof
                || batch.len() == limits::MAX_BATCH_ENTRIES
                || (single && singles + 1 > limits::MAX_BATCH)
                || (new_signature && signatures.len() == limits::MAX_BATCH)
                || (batch.len() >= limits::MAX_BATCH && (single || singles > 0))
                || bytes + size > MAX_DATAGRAM_BYTES)
        {
            frames.push((Wire::Envelopes(std::mem::take(&mut batch)), required_proof));
            bytes = FRAME_OVERHEAD;
            signatures.clear();
            singles = 0;
        }
        required_proof = proof;
        bytes += size;
        if !signatures.contains(&signature) {
            signatures.push(signature);
        }
        singles += usize::from(single);
        batch.push(envelope);
    }
    if !batch.is_empty() {
        frames.push((Wire::Envelopes(batch), required_proof));
    }
    frames
}

/// The first bytes of a channel ID in hexadecimal, for diagnostics.
struct ShortChannel<'a>(&'a ChannelId);

impl std::fmt::Display for ShortChannel<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in self.0.digest().bytes.iter().take(4) {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Entries that left [`InTransit`] on one summary, for diagnostics.
#[derive(Clone, Copy, Default)]
struct Pruned {
    /// The peer reported holding them.
    held: usize,
    /// Covered by enough summaries without being reported.
    lost: usize,
    /// Dropped with the rest once the oldest was too old.
    expired: usize,
}

/// How long entries sent to a peer are passed over in later responses to
/// it, at most: the transport's limit for one send. A summary page kept to
/// continue is forgotten once more than this has passed since it arrived.
pub const IN_TRANSIT_MS: u64 = 30_000;
/// Most summary pages kept per peer to continue once responses leave.
const MAX_PENDING_PAGES: usize = 16;
/// Entries remembered as sent to one peer in one channel at which no
/// further entries are sent to it in that channel until some leave. One
/// response can pass the bound by at most [`crate::MAX_SYNC_RESPONSE`].
pub const MAX_IN_TRANSIT: usize = 4_096;
/// Summaries of a peer that ask for an entry without reporting it, after
/// which the entry counts as lost and is offered again.
const LOST_AFTER_SUMMARIES: u8 = 2;

/// A peer's summary page whose response was full or held back, answered
/// again once earlier responses to that peer have left (ADR 0086).
pub(super) struct KeptPage {
    /// The sync version the peer summarized with.
    version: u8,
    summary: Summary,
    /// When the summary arrived. A page is not continued once more than
    /// [`IN_TRANSIT_MS`] have passed since: a connected peer summarizes
    /// more often, so it has stalled or left.
    received_ms: u64,
}

/// Entries sent to one peer in one channel that later responses to it pass
/// over while they may still be in transit (ADR 0086): those of responses,
/// and those pushed while the peer catches up. An entry leaves when the
/// peer reports holding it, when [`LOST_AFTER_SUMMARIES`] of its summaries
/// ask for it without reporting it, or with every other entry
/// [`IN_TRANSIT_MS`] after the oldest was sent.
pub(super) struct InTransit {
    /// What `missing_for` passes over and adds to.
    sent: BTreeSet<MsgId>,
    /// Where each sent entry belongs and the summaries since that asked
    /// for it.
    positions: BTreeMap<MsgId, SentEntry>,
    /// When the oldest entry in `sent` was sent, or when `sent` was last
    /// found empty.
    since_ms: u64,
}

/// Where an entry in transit belongs, and how often the peer has asked for
/// it since it was sent.
struct SentEntry {
    author: PublicKey,
    seq: u64,
    sub: Option<MsgId>,
    asked: u8,
}

impl SentEntry {
    fn new(envelope: &Envelope) -> Self {
        Self {
            author: envelope.author.clone(),
            seq: envelope.seq,
            sub: envelope.sub.clone(),
            asked: 0,
        }
    }
}

impl InTransit {
    /// No entries in transit, as of `now_ms`.
    fn new(now_ms: u64) -> Self {
        Self {
            sent: BTreeSet::new(),
            positions: BTreeMap::new(),
            since_ms: now_ms,
        }
    }

    /// Whether the next summary would offer every entry again: none are in
    /// transit, or the oldest was sent more than [`IN_TRANSIT_MS`] ago.
    fn expired(&self, now_ms: u64) -> bool {
        self.sent.is_empty() || now_ms.saturating_sub(self.since_ms) > IN_TRANSIT_MS
    }

    /// Prepares for a response to `summary`: drops entries the peer now
    /// holds or has lost, and all of them once the oldest is old.
    ///
    /// The pages of one round that split a peer's subscriptions share a
    /// window, and each entry is asked for by one of them, so a round
    /// counts once towards the loss of an entry. With `every_stream`, for a
    /// mailbox, which is sent sub-channels it does not name, each page asks
    /// for every entry of its window.
    fn prune(&mut self, summary: &Summary, every_stream: bool, now_ms: u64) -> Pruned {
        let mut pruned = Pruned::default();
        if self.expired(now_ms) {
            pruned.expired = self.sent.len();
            self.sent.clear();
            self.positions.clear();
        }
        let sent = &mut self.sent;
        self.positions.retain(|id, entry| {
            if !summary.window.contains(&entry.author, entry.seq) {
                return true;
            }
            let held = summary
                .have
                .iter()
                .find(|log| log.author == entry.author)
                .is_some_and(|log| {
                    log.ranges
                        .iter()
                        .any(|(a, b)| (*a..=*b).contains(&entry.seq))
                });
            if every_stream || summary.asks_for(entry.sub.as_ref()) {
                entry.asked += 1;
            }
            let keep = !held && entry.asked < LOST_AFTER_SUMMARIES;
            if !keep {
                sent.remove(id);
                if held {
                    pruned.held += 1;
                } else {
                    pruned.lost += 1;
                }
            }
            keep
        });
        if self.sent.is_empty() {
            self.since_ms = now_ms;
        }
        pruned
    }

    /// Entries in transit passed over, or none sent at all while the
    /// bound is reached.
    fn pacing(&mut self) -> Pacing<'_> {
        if self.sent.len() >= MAX_IN_TRANSIT {
            Pacing::WitnessesOnly
        } else {
            Pacing::InTransit(&mut self.sent)
        }
    }

    /// Whether no further entries are sent until some leave.
    fn full(&self) -> bool {
        self.sent.len() >= MAX_IN_TRANSIT
    }

    /// Records the position of entries `missing_for` added.
    fn sent_from(&mut self, replica: &crate::channel::Channel) {
        for id in &self.sent {
            if !self.positions.contains_key(id)
                && let Some(entry) = replica.entry(id)
            {
                self.positions
                    .insert(id.clone(), SentEntry::new(&entry.envelope));
            }
        }
    }

    /// Records an entry pushed at `now_ms`, unless the bound is reached.
    fn pushed(&mut self, id: &MsgId, envelope: &Envelope, now_ms: u64) {
        if self.full() {
            return;
        }
        if self.sent.is_empty() {
            self.since_ms = now_ms;
        }
        if self.sent.insert(id.clone()) {
            self.positions.insert(id.clone(), SentEntry::new(envelope));
        }
    }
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
        self.expire_pacing(now_ms);
        let frames = self.sync_messages(peer, false, now_ms)?;
        let pages: usize = frames
            .iter()
            .map(|(wire, _)| match wire {
                Wire::Sync { summaries, .. } => summaries.len(),
                _ => 0,
            })
            .sum();
        tracing::debug!(node = %self.peer.short(), peer = %peer.short(), now_ms, pages, "round started");
        // A round that summarized nothing, as before the peer's identities
        // are known, asks for nothing, and the peer's counter-summary
        // stays due.
        if pages > 0 {
            self.own_rounds.insert(peer.clone(), now_ms);
        }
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

    /// Forgets pacing state no rule uses any longer (ADR 0086): a kept page
    /// more than [`IN_TRANSIT_MS`] after its summary arrived, a peer's
    /// entries in transit in a channel once its next summary would offer
    /// them all again and no page of the channel is kept, and the time of a
    /// round once it no longer holds back a counter-summary. The node is not
    /// told when a peer leaves, so the state of one that left goes when it
    /// expires, and a peer that returns sooner is paced as if it had stayed.
    pub(super) fn expire_pacing(&mut self, now_ms: u64) {
        self.pending_pages.retain(|_, pages| {
            pages.retain(|page| now_ms.saturating_sub(page.received_ms) <= IN_TRANSIT_MS);
            !pages.is_empty()
        });
        let kept = &self.pending_pages;
        self.in_transit.retain(|(peer, channel), transit| {
            !transit.expired(now_ms)
                || kept
                    .get(peer)
                    .is_some_and(|pages| pages.iter().any(|page| page.summary.channel == *channel))
        });
        self.own_rounds
            .retain(|_, at| now_ms.saturating_sub(*at) <= ROUND_INTERVAL_MS);
    }

    /// Whether the node holds pacing state for `peer`: entries in transit,
    /// kept summary pages, or a recent round (ADR 0086).
    #[cfg(any(test, feature = "test-utils"))]
    pub fn keeps_pacing_state(&self, peer: &PeerId) -> bool {
        self.own_rounds.contains_key(peer)
            || self.pending_pages.contains_key(peer)
            || self.in_transit.keys().any(|(paced, _)| paced == peer)
    }

    /// Tells the node whether responses it produced earlier for `peer` still
    /// wait to be sent. Until they have left, the node answers the peer's
    /// summaries without envelopes, so that it produces responses no faster
    /// than the connection carries them (ADR 0086). A driver calls this
    /// before handing the node a datagram from `peer`.
    pub fn set_bulk_waiting(&mut self, peer: &PeerId, waiting: bool) {
        let changed = if waiting {
            self.bulk_waiting.insert(peer.clone())
        } else {
            self.bulk_waiting.remove(peer)
        };
        if changed {
            tracing::debug!(node = %self.peer.short(), peer = %peer.short(), waiting, "responses waiting");
        }
    }

    /// Tells the node that every response it produced for `peer` has left
    /// the driver's queue. The node answers again the peer's last summary
    /// of each page whose response was full or held back, passing over the
    /// entries in transit, so that a connection stays busy without waiting
    /// for the next round (ADR 0086). Pages with nothing left are
    /// forgotten; pages of a channel whose entries in transit reached
    /// their bound wait for the peer's next summary.
    pub fn responses_sent(&mut self, peer: &PeerId, now_ms: u64) {
        if self.bulk_waiting.remove(peer) {
            tracing::debug!(node = %self.peer.short(), peer = %peer.short(), waiting = false, "responses waiting");
        }
        let Some(pages) = self.pending_pages.remove(peer) else {
            return;
        };
        tracing::debug!(node = %self.peer.short(), peer = %peer.short(), now_ms, pages = pages.len(), "continuing pages");
        let identities: BTreeSet<_> = peer_signers(&self.peers, peer, now_ms).cloned().collect();
        let mut keep = Vec::new();
        let mut witnesses = Vec::new();
        let mut bulk = Vec::new();
        for page in pages {
            let KeptPage {
                version,
                ref summary,
                received_ms,
            } = page;
            if now_ms.saturating_sub(received_ms) > IN_TRANSIT_MS
                || !self.mailbox_tracks(&summary.channel)
                || !self.archived_peer_ready(peer, &summary.channel, now_ms)
            {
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
                &peer.0,
                self.mailbox_peer_keys.get(peer),
            );
            // A page kept while responses waited may have no entries in
            // transit yet: those sent now are the oldest.
            let transit = self
                .in_transit
                .entry((peer.clone(), summary.channel.clone()))
                .or_insert_with(|| InTransit::new(now_ms));
            if transit.full() {
                tracing::debug!(
                    node = %self.peer.short(), peer = %peer.short(),
                    channel = %ShortChannel(&summary.channel),
                    in_transit = transit.sent.len(),
                    "page waits: entries in transit at their bound"
                );
                keep.push(page);
                continue;
            }
            let missing = replica.missing_for(
                summary,
                version,
                &identities,
                seat.as_ref(),
                mailbox,
                transit.pacing(),
            );
            transit.sent_from(replica);
            tracing::debug!(
                node = %self.peer.short(), peer = %peer.short(),
                channel = %ShortChannel(&summary.channel),
                in_transit = transit.sent.len(),
                witnesses = missing.witnesses.len(),
                entries = missing.entries.len(),
                "page continued"
            );
            if self.mailbox {
                replica.note_mailbox_transfer(0, missing.len() as u64, now_ms);
            }
            if missing.len() >= crate::channel::MAX_SYNC_RESPONSE {
                keep.push(page);
            }
            witnesses.extend(envelope_batches(missing.witnesses));
            bulk.extend(envelope_batches(missing.entries));
        }
        if !keep.is_empty() {
            self.pending_pages.insert(peer.clone(), keep);
        }
        let _ = self.emit_frames(peer, &witnesses);
        self.sending = crate::SendClass::Bulk;
        let _ = self.emit_frames(peer, &bulk);
        self.sending = crate::SendClass::Control;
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
        // Each datagram checks each run signature it holds at most once.
        airc_proto::begin_batch();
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
            Wire::NamedSync {
                bindings,
                summaries,
                reply,
            } => {
                let summaries: Vec<Summary> = summaries
                    .into_iter()
                    .map(|named| match self.channels.get(&named.channel) {
                        Some(replica) => named.resolve(|name| replica.author_key(name)),
                        None => named.resolve(|_| None),
                    })
                    .collect();
                self.on_sync(from, version, &bindings, &summaries, reply, now_ms)
            }
            Wire::Envelopes(items) => {
                let received = items.len();
                let (mut stored, mut outcomes) = (0, BTreeMap::<&str, usize>::new());
                for signed in items {
                    let (outcome, count) =
                        match self.on_envelope(signed, Arrival::Network { from, now_ms }) {
                            Arrived::Skipped(reason) => (reason, 0),
                            Arrived::Judged(outcome, count) => (outcome, count),
                        };
                    *outcomes.entry(outcome).or_default() += 1;
                    stored += count;
                }
                tracing::debug!(
                    node = %self.peer.short(), peer = %from.short(),
                    now_ms,
                    received,
                    stored,
                    ?outcomes,
                    "envelopes received"
                );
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
        // A participant's page with held positions shows it knows an
        // identity of this node. A keyless mailbox has no identities and
        // summarizes to any peer it serves, so it never acknowledges. A
        // peer that summarizes nothing although they share a channel does
        // not know this node: it restarted or missed the frame with them.
        if let Some(sent) = self.bindings_sent.get_mut(from) {
            if !identities.is_empty() && summaries.iter().any(|summary| !summary.have.is_empty()) {
                sent.acknowledged = true;
            } else if !reply
                && summaries.is_empty()
                && self
                    .channels
                    .values_mut()
                    .any(|replica| replica.shared_with(&identities))
            {
                sent.acknowledged = false;
            }
        }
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
        // Pages saved from earlier summaries of these channels may name
        // windows that have since moved.
        if let Some(pages) = self.pending_pages.get_mut(from) {
            pages.retain(|page| !summaries.iter().any(|s| s.channel == page.summary.channel));
        }
        // Envelopes answering the pages, sent after the control frames.
        let mut bulk = Vec::new();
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
            let waiting = self.bulk_waiting.contains(from);
            let mut pruned = Pruned::default();
            let pacing = if waiting {
                Pacing::WitnessesOnly
            } else if index < received {
                let transit = self
                    .in_transit
                    .entry((from.clone(), summary.channel.clone()))
                    .or_insert_with(|| InTransit::new(now_ms));
                pruned = transit.prune(summary, mailbox.is_active(), now_ms);
                transit.pacing()
            } else {
                Pacing::Unpaced
            };
            let mode = match &pacing {
                Pacing::Unpaced => "unpaced",
                Pacing::InTransit(_) => "passing over entries in transit",
                Pacing::WitnessesOnly if waiting => "witnesses only: responses wait",
                Pacing::WitnessesOnly => "witnesses only: entries in transit at their bound",
            };
            let missing = replica.missing_for(
                summary,
                version,
                &identities,
                seat.as_ref(),
                mailbox,
                pacing,
            );
            if index < received
                && let Some(transit) = self
                    .in_transit
                    .get_mut(&(from.clone(), summary.channel.clone()))
            {
                transit.sent_from(replica);
            }
            if index < received {
                let unanswered = self.bulk_waiting.contains(from)
                    || missing.len() >= crate::channel::MAX_SYNC_RESPONSE;
                let pages = self.pending_pages.entry(from.clone()).or_default();
                let saved = unanswered && pages.len() < MAX_PENDING_PAGES;
                if saved {
                    pages.push(KeptPage {
                        version,
                        summary: summary.clone(),
                        received_ms: now_ms,
                    });
                }
                tracing::debug!(
                    node = %self.peer.short(), peer = %from.short(),
                    channel = %ShortChannel(&summary.channel),
                    now_ms,
                    reply,
                    page = index,
                    window_after = ?summary.window.after.as_ref().map(|(_, seq)| *seq),
                    window_through = ?summary.window.through.as_ref().map(|(_, seq)| *seq),
                    held = pruned.held,
                    lost = pruned.lost,
                    expired = pruned.expired,
                    in_transit = self
                        .in_transit
                        .get(&(from.clone(), summary.channel.clone()))
                        .map_or(0, |transit| transit.sent.len()),
                    mode,
                    witnesses = missing.witnesses.len(),
                    entries = missing.entries.len(),
                    saved,
                    "summary answered"
                );
            }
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
            // Fork witnesses go with the control frames.
            out.extend(envelope_batches(missing.witnesses));
            bulk.extend(envelope_batches(missing.entries));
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
        let own_round_ms_ago = self
            .own_rounds
            .get(from)
            .map(|at| now_ms.saturating_sub(*at));
        let recent_round = own_round_ms_ago.is_some_and(|ago| ago <= ROUND_INTERVAL_MS);
        if !reply && !recent_round {
            out.extend(self.sync_messages(from, true, now_ms)?);
        }
        if !reply {
            tracing::debug!(
                node = %self.peer.short(), peer = %from.short(),
                now_ms,
                own_round_ms_ago,
                sent = !recent_round,
                "counter-summary"
            );
        }
        self.emit_frames(from, &out)?;
        self.sending = crate::SendClass::Bulk;
        let sent = self.emit_frames(from, &bulk);
        self.sending = crate::SendClass::Control;
        sent
    }

    pub(super) fn on_fork(
        &mut self,
        source: Option<&PeerId>,
        first: Signed<Envelope>,
        second: Signed<Envelope>,
    ) {
        // A proof of a fork already proven at or before its position
        // changes nothing; it is recognised before the two signature checks.
        if let Ok(peeked) = first.peek(&self.registry) {
            let header = peeked.value();
            if self
                .channels
                .get(&header.channel)
                .is_some_and(|replica| replica.forked_at(&header.author, header.seq))
            {
                return;
            }
        }
        // Without a source the proof is restored from this node's own
        // journal, written after both envelopes verified (ADR 0089).
        let open = |signed: &Signed<Envelope>| match source {
            Some(_) => Envelope::open(signed, &self.registry),
            None => signed
                .peek(&self.registry)
                .and_then(|peeked| Envelope::reopen_peeked(peeked, &self.registry)),
        };
        let (Ok(a), Ok(b)) = (open(&first), open(&second)) else {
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

    /// Records newly stored entries for the journal and queues them to be
    /// forwarded to every connected endpoint that may read them, except
    /// `source`. Entries queued in one event share frames: they are sent
    /// when the driver takes the outbound datagrams (ADR 0089).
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
        let Some(replica) = self.channels.get(channel) else {
            return;
        };
        for id in ids {
            let Some(entry) = replica.entry(id) else {
                continue;
            };
            let Some(signed) = replica.signed(id) else {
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
        // An entry from a peer is passed on while it is new; an older one,
        // as a returning member's catch-up is, reaches each other peer
        // through that peer's own sync (ADR 0089).
        let forwarded: Vec<MsgId> = match source {
            None => ids.to_vec(),
            Some(_) => ids
                .iter()
                .filter(|id| {
                    replica.entry(id).is_some_and(|entry| {
                        now_ms.saturating_sub(entry.envelope.timestamp_ms) <= RELAY_WINDOW_MS
                    })
                })
                .cloned()
                .collect(),
        };
        if forwarded.is_empty() {
            return;
        }
        match self.pushes.last_mut() {
            Some(queued) if &queued.channel == channel && queued.source.as_ref() == source => {
                queued.ids.extend(forwarded);
                queued.now_ms = now_ms;
            }
            _ => self.pushes.push(QueuedPush {
                channel: channel.clone(),
                ids: forwarded,
                source: source.cloned(),
                now_ms,
            }),
        }
    }

    /// Sends the entries [`Node::push`] queued, in the order queued.
    pub(super) fn send_pushes(&mut self) {
        for queued in std::mem::take(&mut self.pushes) {
            self.send_push(
                &queued.channel,
                &queued.ids,
                queued.source.as_ref(),
                queued.now_ms,
            );
        }
    }

    fn send_push(
        &mut self,
        channel: &ChannelId,
        ids: &[MsgId],
        source: Option<&PeerId>,
        now_ms: u64,
    ) {
        if !self.mailbox_tracks(channel) {
            return;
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
                    positions.push(index);
                }
            }
            if !readable.is_empty() {
                // While the peer catches up, its summaries do not yet report
                // a push it holds back, and later responses pass it over. A
                // push to any other peer is not recorded: if it is lost, the
                // peer's next summary brings it again.
                let key = (peer.clone(), channel.clone());
                let kept = self
                    .pending_pages
                    .get(peer)
                    .is_some_and(|pages| pages.iter().any(|page| page.summary.channel == *channel));
                let transit = if kept {
                    Some(
                        self.in_transit
                            .entry(key)
                            .or_insert_with(|| InTransit::new(now_ms)),
                    )
                } else {
                    self.in_transit
                        .get_mut(&key)
                        .filter(|transit| !transit.expired(now_ms))
                };
                if let Some(transit) = transit {
                    for &index in &positions {
                        if let Some(entry) = replica.entry(&ids[index]) {
                            transit.pushed(&ids[index], &entry.envelope, now_ms);
                        }
                    }
                }
                out.push((peer.clone(), positions, envelope_batches(readable)));
            }
        }
        // Within this push each input position has exactly one transferable
        // representation, including detached bodies. Share only encoded
        // bytes, after each peer's filtering and proof boundaries are known.
        let mut encoded = BTreeMap::new();
        self.sending = crate::SendClass::Live;
        for (peer, positions, batches) in &out {
            let version = self.sync_version_for(peer);
            let mut remaining = positions.as_slice();
            for (wire, proof) in batches {
                let Wire::Envelopes(items) = wire else {
                    unreachable!()
                };
                let (batch, rest) = remaining.split_at(items.len());
                remaining = rest;
                if out.len() == 1
                    || items.len() > limits::MAX_BATCH && version < airc_proto::KEYLESS_WIRE_VERSION
                {
                    let mut positions = batch;
                    for part in for_version(wire, version) {
                        let Wire::Envelopes(part_items) = part.as_ref() else {
                            unreachable!()
                        };
                        let (observed, tail) = positions.split_at(part_items.len());
                        positions = tail;
                        if let Ok(bytes) = part.to_bytes_as(version) {
                            self.send_live(peer, bytes, *proof, ids, observed);
                        }
                    }
                    continue;
                }
                let bytes = encoded
                    .entry((version, batch))
                    .or_insert_with(|| wire.to_bytes_as(version).ok().map(Bytes::from));
                if let Some(bytes) = bytes {
                    self.send_live(peer, bytes.clone(), *proof, ids, batch);
                }
            }
        }
        self.sending = crate::SendClass::Control;
    }

    fn send_live(
        &mut self,
        peer: &PeerId,
        bytes: impl Into<Bytes>,
        proof: Option<KeyFingerprint>,
        ids: &[MsgId],
        positions: &[usize],
    ) {
        const OBSERVED_IDS: usize = 8;
        self.send_bytes_with_proof(peer, bytes, proof);
        if !self.mailbox {
            let packet = self.outbox.last_mut().expect("queued datagram");
            packet.observed_messages = positions
                .iter()
                .take(OBSERVED_IDS)
                .map(|&index| ids[index].clone())
                .collect();
            packet.observed_messages_truncated = positions.len() > OBSERVED_IDS;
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
        // A peer keeps bindings until they expire, so they are sent until
        // the peer shows it holds them, when an identity is added, removed
        // or renewed, and at least every minute, not in every frame
        // (ADR 0089).
        let bound: Vec<(PublicKey, u64)> = self
            .locals
            .iter()
            .filter_map(|(identity, local)| {
                local
                    .binding
                    .as_ref()
                    .map(|(expires, _)| (identity.clone(), *expires))
            })
            .collect();
        let due = self.bindings_sent.get(peer).is_none_or(|sent| {
            !sent.acknowledged
                || sent.bound != bound
                || now_ms.saturating_sub(sent.at_ms) >= BINDINGS_RESEND_MS
        });
        if due {
            if bounded::make_room(&mut self.bindings_sent, peer, bounded::MAX_PEERS, |sent| {
                Some(sent.at_ms)
            }) {
                self.bindings_sent.insert(
                    peer.clone(),
                    BindingsSent {
                        at_ms: now_ms,
                        bound,
                        acknowledged: false,
                    },
                );
            }
        } else {
            bindings.clear();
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
        for wire in for_version(wire, version) {
            self.send_bytes_with_proof(to, wire.to_bytes_as(version)?, required_proof);
        }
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
            class: self.sending,
            observed_messages: Vec::new(),
            observed_messages_truncated: false,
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
        // Sync 11 carries the author's key once per batch; both decode to
        // the same envelopes.
        assert_eq!(
            Wire::from_bytes(bytes(&peers[0])).unwrap(),
            Wire::from_bytes(bytes(&peers[2])).unwrap()
        );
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

    /// A batch of up to 64 envelopes, which sync 11 takes, reaches a peer of
    /// an earlier version in batches of at most eight, which it accepts.
    #[test]
    fn a_wide_batch_reaches_an_earlier_peer_in_batches_of_eight() {
        let signature = airc_crypto::Signature::new(airc_crypto::SuiteId(1), vec![0; 64]);
        let entries =
            vec![airc_proto::Signed::<airc_proto::Envelope>::from_parts(vec![1; 8], signature); 20];
        let wire = airc_proto::Wire::Envelopes(entries);
        let sizes = |version| -> Vec<usize> {
            super::for_version(&wire, version)
                .iter()
                .map(|wire| match wire.as_ref() {
                    airc_proto::Wire::Envelopes(batch) => batch.len(),
                    _ => unreachable!("batches of envelopes"),
                })
                .collect()
        };
        assert_eq!(sizes(airc_proto::KEYLESS_WIRE_VERSION), [20]);
        assert_eq!(sizes(airc_proto::BARE_WIRE_VERSION), [8, 8, 4]);
    }
}
