//! Recent release advertisements and version mismatches from peer endpoints.

use std::collections::BTreeMap;

use airc_net::{Datagram, PeerId};
use airc_proto::{Envelope, PeerRelease, Signed, VersionNotice, WIRE_VERSION, Wire};

use super::Node;

const ACTIVE_MS: u64 = 60_000;
const REPLY_INTERVAL_MS: u64 = 5_000;
const MAX_PEERS: usize = 256;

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

#[derive(Default)]
struct PeerObservations {
    sync: Option<VersionObservation>,
    envelope: Option<VersionObservation>,
    last_reply_ms: Option<u64>,
}

#[derive(Default)]
pub(super) struct Observations {
    peers: BTreeMap<PeerId, PeerObservations>,
    releases: BTreeMap<PeerId, (PeerRelease, u64)>,
    current_sync: BTreeMap<PeerId, u64>,
    revision: u64,
}

impl Observations {
    fn note(&mut self, peer: &PeerId, kind: VersionKind, version: u8, now_ms: u64) -> bool {
        if !self.peers.contains_key(peer) && self.peers.len() == MAX_PEERS {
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

    fn note_current_sync(&mut self, peer: &PeerId, now_ms: u64) {
        if self.current_sync.len() < MAX_PEERS || self.current_sync.contains_key(peer) {
            self.current_sync.insert(peer.clone(), now_ms);
        }
        if let Some(entry) = self.peers.get_mut(peer)
            && entry.sync.take().is_some()
        {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        self.releases
            .retain(|_, (_, seen)| now_ms.saturating_sub(*seen) < ACTIVE_MS);
        self.current_sync
            .retain(|_, seen| now_ms.saturating_sub(*seen) < ACTIVE_MS);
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
        self.outbox.push(Datagram {
            from: self.peer.clone(),
            to: peer.clone(),
            bytes: PeerRelease::current_frame(),
        });
    }

    /// A release recently reported by an authenticated transport endpoint.
    pub fn peer_release(&self, peer: &PeerId) -> Option<&PeerRelease> {
        self.versions.releases.get(peer).map(|(release, _)| release)
    }

    /// The sync version recently observed in traffic from this endpoint.
    pub fn peer_sync_version(&self, peer: &PeerId) -> Option<u8> {
        self.versions
            .peers
            .get(peer)
            .and_then(|observed| observed.sync)
            .map(|notice| notice.version)
            .or_else(|| {
                self.versions
                    .current_sync
                    .contains_key(peer)
                    .then_some(WIRE_VERSION)
            })
    }

    /// Changes when a version warning appears, changes version, or clears.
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

    fn known_for_version(&mut self, peer: &PeerId, now_ms: u64, addressed: bool) -> bool {
        if addressed {
            return true;
        }
        let identities = self.peers.get(peer);
        self.channels.values_mut().any(|replica| {
            identities.is_some_and(|identities| {
                replica.shared_with(super::sync::live_signers(identities, now_ms))
            }) || replica.allows_mailbox(self.transport, &peer.0)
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
            if self.versions.releases.len() < MAX_PEERS || self.versions.releases.contains_key(from)
            {
                self.versions
                    .releases
                    .insert(from.clone(), (release, now_ms));
            }
            return;
        }
        let (version, answer) = if first == 0 {
            let Some(notice) = VersionNotice::from_bytes(&datagram.bytes) else {
                return;
            };
            (notice.0.get(), false)
        } else if !payload.is_empty() {
            (first, first < WIRE_VERSION)
        } else {
            return;
        };
        if version != WIRE_VERSION
            && self.known_for_version(from, now_ms, known_address())
            && self.versions.note(from, VersionKind::Sync, version, now_ms)
            && answer
            && self.versions.allow_reply(from, now_ms)
        {
            self.outbox.push(Datagram {
                from: self.peer.clone(),
                to: from.clone(),
                bytes: VersionNotice::CURRENT.to_bytes().into(),
            });
        }
    }

    pub(super) fn inspect_wire_versions(
        &mut self,
        wire: &Wire,
        from: &PeerId,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        match wire {
            Wire::Sync { .. } => self.versions.note_current_sync(from, now_ms),
            Wire::Envelopes(batch) if batch.len() <= airc_proto::limits::MAX_BATCH => {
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
                bytes: vec![WIRE_VERSION - 1, 0],
            },
        )
    }

    #[test]
    fn a_release_advertisement_expires_without_creating_a_warning() {
        let (mut node, mut datagram) = fixture();
        datagram.bytes = PeerRelease::current_frame();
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

    #[test]
    fn observes_known_peers_and_limits_replies_without_answering_notices() {
        let (mut node, mut datagram) = fixture();
        node.handle(&datagram, 0);
        assert_eq!(node.version_observations().count(), 0);
        assert!(node.take_outbox().is_empty());

        node.handle_with_address_check(&datagram, 0, || true);
        assert_eq!(
            node.take_outbox()[0].bytes,
            VersionNotice::CURRENT.to_bytes()
        );
        let revision = node.version_revision();
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS - 1, || true);
        assert!(node.take_outbox().is_empty());
        assert_eq!(node.version_observations().next().unwrap().2.count, 2);
        assert_eq!(node.version_revision(), revision);
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS, || true);
        assert_eq!(node.take_outbox().len(), 1);

        datagram.bytes = VersionNotice(NonZeroU8::new(WIRE_VERSION - 1).unwrap())
            .to_bytes()
            .into();
        node.handle_with_address_check(&datagram, REPLY_INTERVAL_MS * 2, || true);
        assert!(node.take_outbox().is_empty());
        assert_eq!(node.version_observations().next().unwrap().2.count, 4);

        datagram.bytes = vec![WIRE_VERSION + 1, 0];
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
            .unwrap();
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
        .unwrap();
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
            datagram.bytes = wire.to_bytes().unwrap();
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
