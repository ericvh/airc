//! Recent release advertisements and version mismatches from peer endpoints,
//! and certified cutovers to a successor suite this build lacks.

use std::collections::BTreeMap;

use airc_crypto::SuiteId;
use airc_net::{Datagram, PeerId};
use airc_proto::migration::MigrationId;
use airc_proto::{
    ChannelId, Envelope, MIN_WIRE_VERSION, PeerRelease, Signed, VersionNotice, WIRE_VERSION, Wire,
    supports_wire_version,
};

use super::Node;
use super::bounded::{MAX_PEERS, make_room};

const ACTIVE_MS: u64 = 60_000;
const REPLY_INTERVAL_MS: u64 = 5_000;

/// The protocol layer whose version the endpoint reported or sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionKind {
    /// The version of a peer-to-peer sync datagram.
    Sync,
    /// The first byte of a signed envelope's payload before verification.
    Envelope,
}

/// A recent incompatible version seen from an authenticated endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionObservation {
    /// The version the endpoint reported or put in a header.
    pub version: u8,
    /// The count for the current version and layer while the observation stays active.
    pub count: u64,
    seen_ms: u64,
}

/// A certified cutover, offered by a peer, whose successor channel uses a
/// suite this build cannot use. The certificate and the boundary verified
/// against this replica; the cutover is not applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedSuccessor {
    /// The endpoint that offered the evidence most recently.
    pub peer: PeerId,
    /// The source channel the cutover closes.
    pub source: ChannelId,
    /// The certified migration.
    pub migration: MigrationId,
    /// The successor channel, whose ID carries its suite.
    pub successor: ChannelId,
    /// How often the cutover was offered while the observation stayed active.
    pub count: u64,
    seen_ms: u64,
}

impl UnsupportedSuccessor {
    /// The successor's suite, which this build's registry lacks.
    pub fn suite(&self) -> SuiteId {
        self.successor.suite()
    }
}

#[derive(Default)]
struct PeerObservations {
    sync: Option<VersionObservation>,
    envelope: Option<VersionObservation>,
    last_reply_ms: Option<u64>,
}

/// The latest value each endpoint reported, for at most [`MAX_PEERS`]
/// endpoints, until [`ACTIVE_MS`] after the report.
struct Recent<T>(BTreeMap<PeerId, (T, u64)>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T> Recent<T> {
    /// Records `value` from `peer`, unless the endpoints are at their limit
    /// and `peer` is not among them.
    fn insert(&mut self, peer: &PeerId, value: T, now_ms: u64) {
        if make_room(&mut self.0, peer, MAX_PEERS, |_| None::<u64>) {
            self.0.insert(peer.clone(), (value, now_ms));
        }
    }

    fn get(&self, peer: &PeerId) -> Option<&T> {
        self.0.get(peer).map(|(value, _)| value)
    }

    fn expire(&mut self, now_ms: u64) {
        self.0
            .retain(|_, (_, seen)| now_ms.saturating_sub(*seen) < ACTIVE_MS);
    }
}

#[derive(Default)]
pub(super) struct Observations {
    peers: BTreeMap<PeerId, PeerObservations>,
    releases: Recent<PeerRelease>,
    /// The supported sync version each endpoint last sent.
    current_sync: Recent<u8>,
    successors: BTreeMap<MigrationId, UnsupportedSuccessor>,
    revision: u64,
}

impl Observations {
    fn note(&mut self, peer: &PeerId, kind: VersionKind, version: u8, now_ms: u64) -> bool {
        if !make_room(&mut self.peers, peer, MAX_PEERS, |_| None::<u64>) {
            return false;
        }
        let entry = self.peers.entry(peer.clone()).or_default();
        let observed = match kind {
            VersionKind::Sync => &mut entry.sync,
            VersionKind::Envelope => &mut entry.envelope,
        };
        let count = match *observed {
            Some(previous) if previous.version == version => previous.count.saturating_add(1),
            _ => {
                self.revision = self.revision.wrapping_add(1);
                1
            }
        };
        *observed = Some(VersionObservation {
            version,
            count,
            seen_ms: now_ms,
        });
        true
    }

    fn allow_reply(&mut self, peer: &PeerId, now_ms: u64) -> bool {
        let Some(entry) = self.peers.get_mut(peer) else {
            return false;
        };
        if entry
            .last_reply_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < REPLY_INTERVAL_MS)
        {
            return false;
        }
        entry.last_reply_ms = Some(now_ms);
        true
    }

    fn note_current_sync(&mut self, peer: &PeerId, version: u8, now_ms: u64) {
        self.current_sync.insert(peer, version, now_ms);
        if let Some(entry) = self.peers.get_mut(peer)
            && entry.sync.take().is_some()
        {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Records an authenticated cutover whose successor suite is missing.
    pub(super) fn note_successor(
        &mut self,
        peer: &PeerId,
        source: &ChannelId,
        migration: &MigrationId,
        successor: &ChannelId,
        now_ms: u64,
    ) {
        if self.refresh_successor(peer, migration, now_ms)
            || !make_room(&mut self.successors, migration, MAX_PEERS, |_| None::<u64>)
        {
            return;
        }
        self.successors.insert(
            migration.clone(),
            UnsupportedSuccessor {
                peer: peer.clone(),
                source: source.clone(),
                migration: migration.clone(),
                successor: successor.clone(),
                count: 1,
                seen_ms: now_ms,
            },
        );
        self.revision = self.revision.wrapping_add(1);
    }

    /// Counts a repeated offer of a cutover already found unsupported.
    /// False when the cutover is not recorded.
    pub(super) fn refresh_successor(
        &mut self,
        peer: &PeerId,
        migration: &MigrationId,
        now_ms: u64,
    ) -> bool {
        let Some(observed) = self.successors.get_mut(migration) else {
            return false;
        };
        observed.peer = peer.clone();
        observed.count = observed.count.saturating_add(1);
        observed.seen_ms = now_ms;
        true
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        let successors = self.successors.len();
        self.successors
            .retain(|_, observed| now_ms.saturating_sub(observed.seen_ms) < ACTIVE_MS);
        if self.successors.len() != successors {
            self.revision = self.revision.wrapping_add(1);
        }
        self.releases.expire(now_ms);
        self.current_sync.expire(now_ms);
        self.peers.retain(|_, entry| {
            for observed in [&mut entry.sync, &mut entry.envelope] {
                if observed.is_some_and(|value| now_ms.saturating_sub(value.seen_ms) >= ACTIVE_MS) {
                    *observed = None;
                    self.revision = self.revision.wrapping_add(1);
                }
            }
            entry.sync.is_some()
                || entry.envelope.is_some()
                || entry
                    .last_reply_ms
                    .is_some_and(|last| now_ms.saturating_sub(last) < REPLY_INTERVAL_MS)
        });
    }
}

impl Node {
    /// Queues this daemon's release advertisement for an already connected peer.
    pub fn announce_release(&mut self, peer: &PeerId) {
        self.send_bytes(peer, PeerRelease::current_frame());
    }

    /// A release recently reported by an authenticated transport endpoint.
    pub fn peer_release(&self, peer: &PeerId) -> Option<&PeerRelease> {
        self.versions.releases.get(peer)
    }

    /// The sync version recently observed in traffic from this endpoint.
    pub fn peer_sync_version(&self, peer: &PeerId) -> Option<u8> {
        self.versions
            .peers
            .get(peer)
            .and_then(|observed| observed.sync)
            .map(|notice| notice.version)
            .or_else(|| self.versions.current_sync.get(peer).copied())
    }

    /// The sync version datagrams to `peer` are written in: the higher of
    /// the supported version it last sent and the one its release
    /// advertisement reports, at most this build's; this build's when
    /// neither is known.
    ///
    /// Both peers of a pair write the version last received, so the
    /// advertisement is what lifts an upgraded pair out of sync 9.
    pub(super) fn sync_version_for(&self, peer: &PeerId) -> u8 {
        let sent = self.versions.current_sync.get(peer).copied();
        let advertised = self
            .peer_release(peer)
            .map(|release| release.sync.min(WIRE_VERSION));
        sent.into_iter()
            .chain(advertised)
            .filter(|version| supports_wire_version(*version))
            .max()
            .unwrap_or(WIRE_VERSION)
    }

    /// Changes when a version warning or an unsupported successor appears,
    /// changes version, or clears.
    pub fn version_revision(&self) -> u64 {
        self.versions.revision
    }

    /// Expires stale version observations without running other maintenance.
    pub fn expire_version_observations(&mut self, now_ms: u64) {
        self.versions.expire(now_ms);
    }

    /// Active observations by transport endpoint and protocol layer.
    pub fn version_observations(
        &self,
    ) -> impl Iterator<Item = (&PeerId, VersionKind, VersionObservation)> {
        self.versions.peers.iter().flat_map(|(peer, observed)| {
            [
                (VersionKind::Sync, observed.sync),
                (VersionKind::Envelope, observed.envelope),
            ]
            .into_iter()
            .filter_map(move |(kind, observed)| Some((peer, kind, observed?)))
        })
    }

    /// Active cutovers whose successor suite this build lacks. Each stays
    /// for 60 seconds after a peer last offered it.
    pub fn unsupported_successors(&self) -> impl Iterator<Item = &UnsupportedSuccessor> {
        self.versions.successors.values()
    }

    fn known_for_version(&mut self, peer: &PeerId, now_ms: u64, addressed: bool) -> bool {
        if addressed {
            return true;
        }
        let peers = &self.peers;
        self.channels.values_mut().any(|replica| {
            replica.shared_with(super::sync::peer_signers(peers, peer, now_ms))
                || replica.allows_authenticated_mailbox(
                    self.transport,
                    &peer.0,
                    self.mailbox_peer_keys.get(peer),
                )
        })
    }

    pub(super) fn received_version_frame(
        &mut self,
        datagram: &Datagram,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        let Some((&first, payload)) = datagram.bytes.split_first() else {
            return;
        };
        let from = &datagram.from;
        if let Some(release) = PeerRelease::from_bytes(&datagram.bytes) {
            self.versions.releases.insert(from, release, now_ms);
            return;
        }
        let (version, answer) = if first == 0 {
            let Some(notice) = VersionNotice::from_bytes(&datagram.bytes) else {
                return;
            };
            (notice.0.get(), false)
        } else if !payload.is_empty() {
            (first, first < MIN_WIRE_VERSION)
        } else {
            return;
        };
        if !supports_wire_version(version)
            && self.known_for_version(from, now_ms, known_address())
            && self.versions.note(from, VersionKind::Sync, version, now_ms)
            && answer
            && self.versions.allow_reply(from, now_ms)
        {
            self.send_bytes(from, VersionNotice::CURRENT.to_bytes().to_vec());
        }
    }

    pub(super) fn inspect_wire_versions(
        &mut self,
        wire: &Wire,
        version: u8,
        from: &PeerId,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        match wire {
            Wire::Sync { .. } | Wire::NamedSync { .. } => {
                self.versions.note_current_sync(from, version, now_ms);
            }
            Wire::Envelopes(batch) => {
                self.inspect_envelope_versions(batch, from, now_ms, known_address);
            }
            Wire::History(one) => {
                self.inspect_envelope_versions([one], from, now_ms, known_address);
            }
            Wire::Fork { first, second } => {
                self.inspect_envelope_versions([first, second], from, now_ms, known_address);
            }
            _ => {}
        }
    }

    fn inspect_envelope_versions<'a>(
        &mut self,
        envelopes: impl IntoIterator<Item = &'a Signed<Envelope>>,
        from: &PeerId,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        let mut versions = envelopes.into_iter().filter_map(Envelope::newer_version);
        if let Some(first) = versions.next()
            && self.known_for_version(from, now_ms, known_address())
        {
            for version in std::iter::once(first).chain(versions) {
                self.versions
                    .note(from, VersionKind::Envelope, version, now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use airc_crypto::{Registry, SeededEntropy, Signature, suites::Classic};
    use airc_proto::{MAX_ENVELOPE_VERSION, TransportKind};

    use super::*;

    fn fixture() -> (Node, Datagram) {
        let us = PeerId(vec![1]);
        let peer = PeerId(vec![2]);
        (
            Node::new(
                Registry::default(),
                us.clone(),
                TransportKind::InMemory,
                Box::new(SeededEntropy::new(b"version notice")),
            ),
            Datagram {
                from: peer,
                to: us,
                bytes: vec![MIN_WIRE_VERSION - 1, 0].into(),
            },
        )
    }

    #[test]
    fn a_release_advertisement_expires_without_creating_a_warning() {
        let (mut node, mut datagram) = fixture();
        datagram.bytes = PeerRelease::current_frame().into();
        node.handle(&datagram, 1);
        assert_eq!(node.version_observations().count(), 0);
        assert!(node.take_outbox().is_empty());
        let release = node.peer_release(&datagram.from).unwrap();
        assert_eq!(release.sync, WIRE_VERSION);
        assert_eq!(release.envelope, MAX_ENVELOPE_VERSION);

        node.expire_version_observations(ACTIVE_MS);
        assert!(node.peer_release(&datagram.from).is_some());
        node.expire_version_observations(ACTIVE_MS + 1);
        assert!(node.peer_release(&datagram.from).is_none());
    }

    /// The advertisement carries the release version without the source
    /// commit and still lifts a peer last seen on sync 9 to sync 10.
    #[test]
    fn an_advertisement_without_a_commit_selects_the_sync_version() {
        let (mut node, datagram) = fixture();
        let peer = datagram.from.clone();
        node.versions.note_current_sync(&peer, MIN_WIRE_VERSION, 0);
        assert_eq!(node.sync_version_for(&peer), MIN_WIRE_VERSION);
        let advertisement = Datagram {
            bytes: PeerRelease::current_frame().into(),
            ..datagram
        };
        node.handle(&advertisement, 1);
        assert_eq!(
            node.peer_release(&peer).unwrap().version,
            airc_proto::RELEASE_VERSION
        );
        assert_eq!(node.sync_version_for(&peer), WIRE_VERSION);
    }

    #[test]
    fn observes_known_peers_and_limits_replies_without_answering_notices() {
        let (mut node, mut datagram) = fixture();
        node.handle(&datagram, 0);
        assert_eq!(node.version_observations().count(), 0);
        assert!(node.take_outbox().is_empty());

        node.handle_with_address_check(&datagram, 0, || true);
        assert_eq!(
            node.take_outbox()[0].bytes.as_ref(),
            VersionNotice::CURRENT.to_bytes()
        );
        let revision = node.version_revision();
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS - 1, || true);
        assert!(node.take_outbox().is_empty());
        assert_eq!(node.version_observations().next().unwrap().2.count, 2);
        assert_eq!(node.version_revision(), revision);
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS, || true);
        assert_eq!(node.take_outbox().len(), 1);

        datagram.bytes = VersionNotice(NonZeroU8::new(MIN_WIRE_VERSION - 1).unwrap())
            .to_bytes()
            .to_vec()
            .into();
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS * 2, || true);
        assert!(node.take_outbox().is_empty());
        assert_eq!(node.version_observations().next().unwrap().2.count, 4);

        datagram.bytes = vec![WIRE_VERSION + 1, 0].into();
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS * 2 + 1, || true);
        assert_eq!(
            node.version_observations().next().unwrap().2.version,
            WIRE_VERSION + 1
        );
        assert!(node.take_outbox().is_empty());

        node.tick(REPLY_INTERVAL_MS * 2 + ACTIVE_MS + 1);
        assert_eq!(node.version_observations().count(), 0);
        assert_ne!(node.version_revision(), revision);
    }

    #[test]
    fn compatible_wire_clears_the_sync_warning_but_counts_newer_envelopes() {
        let (mut node, mut datagram) = fixture();
        node.handle_with_address_check(&datagram, 0, || true);
        let newer = Signed::from_parts(
            vec![MAX_ENVELOPE_VERSION + 1],
            Signature::new(Classic::ID, Vec::new()),
        );
        datagram.bytes = Wire::Envelopes(vec![newer.clone(); airc_proto::limits::MAX_BATCH + 1])
            .to_bytes()
            .unwrap()
            .into();
        node.handle_with_address_check(&datagram, 1, || true);
        assert_eq!(
            node.version_observations().next().unwrap().1,
            VersionKind::Sync
        );

        datagram.bytes = Wire::Sync {
            bindings: Vec::new(),
            summaries: Vec::new(),
            reply: true,
        }
        .to_bytes()
        .unwrap()
        .into();
        node.handle_with_address_check(&datagram, 2, || true);
        assert_eq!(node.peer_sync_version(&datagram.from), Some(WIRE_VERSION));
        assert!(node.peer_release(&datagram.from).is_none());
        assert_eq!(node.version_observations().count(), 0);
        for wire in [
            Wire::Envelopes(vec![newer.clone()]),
            Wire::History(newer.clone()),
            Wire::Fork {
                first: newer.clone(),
                second: newer,
            },
        ] {
            datagram.bytes = wire.to_bytes().unwrap().into();
            node.handle_with_address_check(&datagram, 3, || true);
        }
        let warnings: Vec<_> = node.version_observations().collect();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].1, VersionKind::Envelope);
        assert_eq!(warnings[0].2.count, 4);
        assert!(node.take_stored().is_empty());
    }

    #[test]
    fn notice_trust_expires_with_an_unaddressed_members_binding() {
        let (mut node, datagram) = fixture();
        let suite = node.registry.get(Classic::ID).unwrap();
        let mut entropy = SeededEntropy::new(b"notice member");
        let (signing, _) = suite.sig_keygen(&mut entropy).unwrap();
        let (kem, _) = suite.kem_keygen(&mut entropy).unwrap();
        let identity = node.add_identity(signing, kem, &[], 0).unwrap();
        node.create_channel(&identity, "notice", &[], airc_proto::IdemKey([1; 16]), 0)
            .unwrap();
        node.peers
            .entry(datagram.from.clone())
            .or_default()
            .insert(identity, 10);

        node.handle(&datagram, 9);
        assert_eq!(node.version_observations().next().unwrap().2.count, 1);
        node.handle(&datagram, 10);
        assert_eq!(node.version_observations().next().unwrap().2.count, 1);
    }

    #[test]
    fn a_sync_9_peer_is_answered_in_sync_9_without_a_warning() {
        let (mut node, mut datagram) = fixture();
        datagram.bytes = Wire::Sync {
            bindings: Vec::new(),
            summaries: Vec::new(),
            reply: false,
        }
        .to_bytes_as(MIN_WIRE_VERSION)
        .unwrap()
        .into();
        node.handle_with_address_check(&datagram, 0, || true);
        assert_eq!(
            node.peer_sync_version(&datagram.from),
            Some(MIN_WIRE_VERSION)
        );
        assert_eq!(node.version_observations().count(), 0);
        let replies = node.take_outbox();
        assert!(!replies.is_empty());
        assert!(
            replies
                .iter()
                .all(|reply| reply.bytes[0] == MIN_WIRE_VERSION)
        );

        // Before any sync, a release advertisement selects the version.
        let other = PeerId(vec![3]);
        let mut release = b"\0AIRC\x03\x01".to_vec();
        release.extend([MIN_WIRE_VERSION, MAX_ENVELOPE_VERSION]);
        release.extend(b"0.1.0");
        datagram.from = other.clone();
        datagram.bytes = release.into();
        node.handle(&datagram, 1);
        node.sync(&other, 1).unwrap();
        let frames = node.take_outbox();
        assert!(!frames.is_empty());
        assert!(
            frames
                .iter()
                .all(|frame| frame.bytes[0] == MIN_WIRE_VERSION)
        );
        node.sync(&PeerId(vec![4]), 1).unwrap();
        assert!(
            node.take_outbox()
                .iter()
                .all(|frame| frame.bytes[0] == WIRE_VERSION)
        );
    }

    #[test]
    fn the_observation_limit_frees_slots_after_expiry() {
        let (mut node, mut datagram) = fixture();
        for peer in 0..MAX_PEERS {
            datagram.from = PeerId(peer.to_le_bytes().into());
            node.handle_with_address_check(&datagram, 0, || true);
        }
        assert_eq!(node.take_outbox().len(), MAX_PEERS);
        datagram.from = PeerId(MAX_PEERS.to_le_bytes().into());
        node.handle_with_address_check(&datagram, 1, || true);
        assert_eq!(node.version_observations().count(), MAX_PEERS);
        assert!(node.take_outbox().is_empty());
        node.expire_version_observations(ACTIVE_MS);
        node.handle_with_address_check(&datagram, ACTIVE_MS, || true);
        assert_eq!(
            node.version_observations().next().unwrap().0,
            &datagram.from
        );
        assert_eq!(node.version_observations().count(), 1);
        assert_eq!(node.take_outbox()[0].to, datagram.from);
    }
}
