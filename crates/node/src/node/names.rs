//! Advertised names: the name this node advertises for its primary identity
//! in the name advertisement frame, and the names connected endpoints
//! advertised to it.

use std::collections::BTreeMap;

use airc_crypto::PublicKey;
use airc_net::{Datagram, PeerId};
use airc_proto::{Delegation, NameAdvertisement, SignedName, decode_strict};

use super::{Error, Node};

/// How long a received name stays after its frame was last received.
const ACTIVE_MS: u64 = 60_000;
/// Shortest interval between two frames to one endpoint.
const SEND_INTERVAL_MS: u64 = 5_000;
/// Shortest interval between two signature checks of frames from one
/// endpoint, whatever the outcome of the first. A frame identical to the
/// one last accepted is not checked again.
const VERIFY_INTERVAL_MS: u64 = SEND_INTERVAL_MS / 2;
/// Most endpoints whose names, whose last frame sent, or whose last
/// signature check within [`VERIFY_INTERVAL_MS`] are kept.
const MAX_PEERS: usize = 256;

/// A signature check of a frame from one endpoint.
#[derive(Clone, Copy)]
struct Attempt {
    at_ms: u64,
    /// Whether the endpoint had priority for a place in the cache.
    priority: bool,
}

/// A name an endpoint advertised.
struct Received {
    name: SignedName,
    /// The frame as accepted.
    frame: Vec<u8>,
    /// When the frame was accepted, after its signature was checked.
    accepted_ms: u64,
    /// When the frame was last received.
    seen_ms: u64,
    /// Whether the endpoint was added by address or held a binding when
    /// the frame was accepted.
    priority: bool,
}

/// The name this node advertises and the names it received.
#[derive(Default)]
pub(super) struct Names {
    /// The name advertised and the frame that carries it.
    own: Option<(SignedName, Vec<u8>)>,
    /// Names received, by sending endpoint.
    received: BTreeMap<PeerId, Received>,
    /// When a frame was last sent to each endpoint.
    sent: BTreeMap<PeerId, u64>,
    /// The last signature check of a frame from each endpoint within
    /// [`VERIFY_INTERVAL_MS`], failed checks included. Kept apart from
    /// `received`, which holds accepted names only.
    attempts: BTreeMap<PeerId, Attempt>,
    revision: u64,
    /// Signature checks made, for tests.
    #[cfg(test)]
    checks: usize,
}

impl Names {
    fn expire(&mut self, now_ms: u64) {
        let before = self.received.len();
        self.received
            .retain(|_, held| now_ms.saturating_sub(held.seen_ms) < ACTIVE_MS);
        if self.received.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
        self.sent
            .retain(|_, sent| now_ms.saturating_sub(*sent) < SEND_INTERVAL_MS);
        self.expire_attempts(now_ms);
    }

    fn expire_attempts(&mut self, now_ms: u64) {
        self.attempts
            .retain(|_, attempt| now_ms.saturating_sub(attempt.at_ms) < VERIFY_INTERVAL_MS);
    }

    /// Whether a frame from `from` needs its signature checked: false when
    /// it repeats the frame last accepted, which only refreshes the entry,
    /// or arrives within [`VERIFY_INTERVAL_MS`] of the last check of a
    /// frame from `from` or of the acceptance of its name.
    fn needs_check(&mut self, from: &PeerId, frame: &[u8], now_ms: u64) -> bool {
        let recent = |at_ms: u64| now_ms.saturating_sub(at_ms) < VERIFY_INTERVAL_MS;
        if let Some(held) = self.received.get_mut(from) {
            if held.frame == frame {
                held.seen_ms = now_ms;
                return false;
            }
            if recent(held.accepted_ms) {
                return false;
            }
        }
        !self
            .attempts
            .get(from)
            .is_some_and(|attempt| recent(attempt.at_ms))
    }

    /// Records a signature check of a frame from `from` at `now_ms`. False,
    /// and nothing recorded, when the record is full of checks within
    /// [`VERIFY_INTERVAL_MS`] and none can give way: a priority endpoint
    /// takes the place of the oldest check of an endpoint without
    /// priority, any other endpoint none.
    fn attempt(&mut self, from: &PeerId, priority: bool, now_ms: u64) -> bool {
        if !self.attempts.contains_key(from) && self.attempts.len() >= MAX_PEERS {
            self.expire_attempts(now_ms);
        }
        if !self.attempts.contains_key(from) && self.attempts.len() >= MAX_PEERS {
            let evicted = priority
                .then(|| {
                    self.attempts
                        .iter()
                        .filter(|(_, attempt)| !attempt.priority)
                        .min_by_key(|(_, attempt)| attempt.at_ms)
                        .map(|(peer, _)| peer.clone())
                })
                .flatten();
            let Some(evicted) = evicted else {
                return false;
            };
            self.attempts.remove(&evicted);
        }
        self.attempts.insert(
            from.clone(),
            Attempt {
                at_ms: now_ms,
                priority,
            },
        );
        true
    }

    /// Whether `name`, not yet verified, has a lower revision than a name
    /// held for the same identity, so that it would be ignored.
    fn superseded(&self, name: &SignedName) -> bool {
        self.received
            .values()
            .any(|held| held.name.identity == name.identity && held.name.revision > name.revision)
    }

    /// Whether a name from `from` can take a place in the cache: it holds
    /// one for `from`, has room, or, for a priority endpoint, holds one of
    /// an endpoint without priority.
    fn has_room(&self, from: &PeerId, priority: bool) -> bool {
        self.received.contains_key(from)
            || self.received.len() < MAX_PEERS
            || (priority && self.received.values().any(|held| !held.priority))
    }

    /// Records a verified name from `from`. A lower revision than one held
    /// for the same identity is ignored. When the cache is full, a priority
    /// endpoint takes the place of the least recently seen endpoint without
    /// priority; any other is ignored.
    fn note(
        &mut self,
        from: &PeerId,
        name: &SignedName,
        frame: &[u8],
        priority: bool,
        now_ms: u64,
    ) {
        if self.superseded(name) {
            return;
        }
        if !self.received.contains_key(from) && self.received.len() >= MAX_PEERS {
            let evicted = priority
                .then(|| {
                    self.received
                        .iter()
                        .filter(|(_, held)| !held.priority)
                        .min_by_key(|(_, held)| held.seen_ms)
                        .map(|(peer, _)| peer.clone())
                })
                .flatten();
            let Some(evicted) = evicted else {
                return;
            };
            self.received.remove(&evicted);
        }
        let previous = self.received.insert(
            from.clone(),
            Received {
                name: name.clone(),
                frame: frame.to_vec(),
                accepted_ms: now_ms,
                seen_ms: now_ms,
                priority,
            },
        );
        if previous
            .is_none_or(|held| held.name.identity != name.identity || held.name.name != name.name)
        {
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

impl Node {
    /// Sets the name this node advertises in the name advertisement frame:
    /// `name` of local identity `me` at card revision `revision`, or none.
    /// A sub-identity and a mailbox advertise no name. True when the
    /// advertised name changed.
    pub fn set_advertised_name(
        &mut self,
        name: Option<(&PublicKey, &str, u64)>,
    ) -> crate::Result<bool> {
        let Some((me, name, revision)) = name else {
            return Ok(self.names.own.take().is_some());
        };
        if self.names.own.as_ref().is_some_and(|(held, _)| {
            held.identity == *me && held.name == name && held.revision == revision
        }) {
            return Ok(false);
        }
        let signed = self.sign_name_for(me, name, revision, true)?;
        let frame = NameAdvertisement {
            endpoint: self.peer.0.clone(),
            name: signed.clone(),
        }
        .to_bytes()?;
        self.names.own = Some((signed, frame));
        Ok(true)
    }

    /// The name this node advertises, if any.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn advertised_name(&self) -> Option<&SignedName> {
        self.names.own.as_ref().map(|(signed, _)| signed)
    }

    /// Signs `name` of local identity `me` at card revision `revision` for a
    /// contact token or an invitation: without an endpoint key. A
    /// sub-identity has no name outside its channel and is refused, as is a
    /// mailbox.
    pub fn sign_name(
        &self,
        me: &PublicKey,
        name: &str,
        revision: u64,
    ) -> crate::Result<SignedName> {
        self.sign_name_for(me, name, revision, false)
    }

    fn sign_name_for(
        &self,
        me: &PublicKey,
        name: &str,
        revision: u64,
        framed: bool,
    ) -> crate::Result<SignedName> {
        if self.mailbox {
            return Err(airc_proto::Error::Invalid("a mailbox advertises no name").into());
        }
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let sub = local
            .chain
            .last()
            .and_then(|link| decode_strict::<Delegation>(link.payload()).ok())
            .is_some_and(|link| link.sub);
        if sub {
            return Err(airc_proto::Error::Invalid("a sub-identity advertises no name").into());
        }
        Ok(SignedName::sign(
            &local.secret,
            me,
            name,
            revision,
            framed.then_some(self.peer.0.as_slice()),
            &self.registry,
        )?)
    }

    /// Queues the name advertisement frame for a connected endpoint, unless
    /// no name is advertised or a frame went to it less than five seconds
    /// ago. True when queued.
    pub fn announce_name(&mut self, peer: &PeerId, now_ms: u64) -> bool {
        let Some((_, frame)) = &self.names.own else {
            return false;
        };
        let names = &self.names;
        if names
            .sent
            .get(peer)
            .is_some_and(|sent| now_ms.saturating_sub(*sent) < SEND_INTERVAL_MS)
            || (!names.sent.contains_key(peer) && names.sent.len() == MAX_PEERS)
        {
            return false;
        }
        let frame = frame.clone();
        self.names.sent.insert(peer.clone(), now_ms);
        self.send_bytes(peer, frame);
        true
    }

    /// The name an endpoint advertised in the last 60 seconds, verified
    /// against the endpoint key its connection authenticated. Freshness is
    /// per identity: when another endpoint holds a later revision for the
    /// same identity, that revision is returned, so a rename seen at one
    /// endpoint relabels the others.
    pub fn peer_name(&self, peer: &PeerId) -> Option<&SignedName> {
        let held = &self.names.received.get(peer)?.name;
        Some(
            self.names
                .received
                .values()
                .map(|other| &other.name)
                .filter(|other| other.identity == held.identity)
                .max_by_key(|other| other.revision)
                .unwrap_or(held),
        )
    }

    /// The identities `peer` holds unexpired transport bindings for at
    /// `now_ms`, learned through sync.
    pub fn peer_identities(&self, peer: &PeerId, now_ms: u64) -> impl Iterator<Item = &PublicKey> {
        super::sync::peer_signers(&self.peers, peer, now_ms)
    }

    /// Changes when an advertised name appears, changes, or expires.
    pub fn name_revision(&self) -> u64 {
        self.names.revision
    }

    pub(super) fn expire_names(&mut self, now_ms: u64) {
        self.names.expire(now_ms);
    }

    /// Reads a name advertisement frame. One that does not open for the
    /// sending endpoint is dropped. A repeat of the frame last accepted
    /// refreshes it without a signature check; another frame within
    /// [`VERIFY_INTERVAL_MS`] of the last check of a frame from the same
    /// endpoint, failed or not, is dropped. An endpoint added by address
    /// (`known_address`) or holding a binding has priority for a place in
    /// the cache. A frame that would be ignored, because it carries a lower
    /// revision than a name held for its identity or finds no place in the
    /// cache, is dropped before its signature is checked. Nothing is sent
    /// in reply.
    pub(super) fn received_name_frame(
        &mut self,
        datagram: &Datagram,
        now_ms: u64,
        known_address: impl FnOnce() -> bool,
    ) {
        let from = &datagram.from;
        if !self.names.needs_check(from, &datagram.bytes, now_ms) {
            return;
        }
        let Ok(frame) = NameAdvertisement::from_bytes(&datagram.bytes) else {
            return;
        };
        if self.names.superseded(&frame.name) {
            return;
        }
        let priority = self.peer_identities(from, now_ms).next().is_some() || known_address();
        if !self.names.has_room(from, priority) || !self.names.attempt(from, priority, now_ms) {
            return;
        }
        #[cfg(test)]
        {
            self.names.checks += 1;
        }
        let Ok(name) = frame.open(&from.0, &self.registry) else {
            return;
        };
        self.names
            .note(from, name, &datagram.bytes, priority, now_ms);
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::suites::Classic;
    use airc_crypto::{KemSecretKey, Registry, SecretKey, SeededEntropy, Suite};
    use airc_proto::TransportKind;

    use super::*;

    fn node(peer: u8, seed: &[u8]) -> (Node, PublicKey) {
        let mut node = Node::new(
            Registry::default(),
            PeerId(vec![peer; 32]),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(seed)),
        );
        let (signing, kem) = keys(seed);
        let me = node.add_identity(signing, kem, &[], 0).unwrap();
        (node, me)
    }

    fn keys(seed: &[u8]) -> (SecretKey, KemSecretKey) {
        let mut entropy = SeededEntropy::new(seed);
        let (signing, _) = Classic.sig_keygen(&mut entropy).unwrap();
        let (kem, _) = Classic.kem_keygen(&mut entropy).unwrap();
        (signing, kem)
    }

    fn deliver(from: &mut Node, to: &mut Node, now_ms: u64) {
        for datagram in from.take_outbox() {
            to.handle(&datagram, now_ms);
        }
    }

    /// A frame of `name` from endpoint `endpoint`, signed by a fresh
    /// identity of seed `seed`.
    fn frame(endpoint: &PeerId, seed: &[u8], name: &str) -> Datagram {
        frame_at(endpoint, seed, name, 1)
    }

    /// A frame of `name` at card revision `revision`, otherwise as
    /// [`frame`].
    fn frame_at(endpoint: &PeerId, seed: &[u8], name: &str, revision: u64) -> Datagram {
        let (secret, identity) = Classic.sig_keygen(&mut SeededEntropy::new(seed)).unwrap();
        let signed = SignedName::sign(
            &secret,
            &identity,
            name,
            revision,
            Some(&endpoint.0),
            &Registry::default(),
        )
        .unwrap();
        Datagram {
            from: endpoint.clone(),
            to: PeerId(vec![2; 32]),
            bytes: NameAdvertisement {
                endpoint: endpoint.0.clone(),
                name: signed,
            }
            .to_bytes()
            .unwrap()
            .into(),
        }
    }

    #[test]
    fn an_advertised_name_reaches_the_endpoint_and_expires() {
        let (mut ada, me) = node(1, b"ada");
        let (mut bob, _) = node(2, b"bob");
        let bob_peer = PeerId(vec![2; 32]);
        let ada_peer = PeerId(vec![1; 32]);
        assert!(!ada.announce_name(&bob_peer, 0));
        assert!(ada.set_advertised_name(Some((&me, "Ada", 1))).unwrap());
        assert!(!ada.set_advertised_name(Some((&me, "Ada", 1))).unwrap());
        assert!(ada.announce_name(&bob_peer, 0));
        // At most once every five seconds per endpoint.
        assert!(!ada.announce_name(&bob_peer, SEND_INTERVAL_MS - 1));
        let revision = bob.name_revision();
        deliver(&mut ada, &mut bob, 0);
        let name = bob.peer_name(&ada_peer).unwrap();
        assert_eq!((&name.identity, name.name.as_str()), (&me, "Ada"));
        assert_ne!(bob.name_revision(), revision);
        // Nothing is sent in reply.
        assert!(bob.take_outbox().is_empty());

        ada.tick(SEND_INTERVAL_MS);
        assert!(ada.announce_name(&bob_peer, SEND_INTERVAL_MS));
        deliver(&mut ada, &mut bob, SEND_INTERVAL_MS);
        bob.tick(SEND_INTERVAL_MS + ACTIVE_MS - 1);
        assert!(bob.peer_name(&ada_peer).is_some());
        bob.tick(SEND_INTERVAL_MS + ACTIVE_MS);
        assert!(bob.peer_name(&ada_peer).is_none());

        assert!(ada.set_advertised_name(None).unwrap());
        assert!(ada.advertised_name().is_none());
    }

    #[test]
    fn a_frame_from_another_endpoint_or_a_lower_revision_is_ignored() {
        let (mut ada, me) = node(1, b"ada");
        let (mut bob, _) = node(2, b"bob");
        let ada_peer = PeerId(vec![1; 32]);
        let bob_peer = PeerId(vec![2; 32]);
        ada.set_advertised_name(Some((&me, "Ada", 2))).unwrap();
        ada.announce_name(&bob_peer, 0);
        let frame = ada.take_outbox().remove(0);

        // Relayed by a third endpoint: the signed endpoint key is Ada's.
        let relayed = Datagram {
            from: PeerId(vec![3; 32]),
            ..frame.clone()
        };
        bob.handle(&relayed, 0);
        assert!(bob.peer_name(&relayed.from).is_none());

        bob.handle(&frame, 0);
        assert_eq!(bob.peer_name(&ada_peer).unwrap().revision, 2);

        // An earlier revision of the same identity, from the same endpoint,
        // is dropped without a signature check, each time it arrives.
        ada.set_advertised_name(Some((&me, "Old", 1))).unwrap();
        let checks = bob.names.checks;
        for round in 1..4 {
            ada.tick(round * SEND_INTERVAL_MS);
            ada.announce_name(&bob_peer, round * SEND_INTERVAL_MS);
            deliver(&mut ada, &mut bob, round * SEND_INTERVAL_MS);
        }
        assert_eq!(bob.names.checks, checks);
        assert_eq!(bob.peer_name(&ada_peer).unwrap().name, "Ada");

        // A later revision replaces it.
        ada.set_advertised_name(Some((&me, "Ada L.", 3))).unwrap();
        ada.tick(4 * SEND_INTERVAL_MS);
        ada.announce_name(&bob_peer, 4 * SEND_INTERVAL_MS);
        deliver(&mut ada, &mut bob, 4 * SEND_INTERVAL_MS);
        assert_eq!(bob.peer_name(&ada_peer).unwrap().name, "Ada L.");
    }

    #[test]
    fn a_rename_at_one_endpoint_relabels_another_endpoint_of_the_identity() {
        let (mut bob, _) = node(2, b"bob");
        let first = PeerId(vec![1; 32]);
        let second = PeerId(vec![3; 32]);
        bob.handle(&frame_at(&first, b"ada", "Ada", 2), 1_000);
        bob.handle(&frame_at(&second, b"ada", "Ada L.", 3), 1_000);
        assert_eq!(bob.peer_name(&second).unwrap().name, "Ada L.");
        // The first endpoint still holds revision 2 but shows the later name.
        assert_eq!(bob.peer_name(&first).unwrap().revision, 3);
        assert_eq!(bob.peer_name(&first).unwrap().name, "Ada L.");
    }

    #[test]
    fn a_repeated_frame_refreshes_and_a_frame_too_soon_is_dropped() {
        let (mut bob, _) = node(2, b"bob");
        let ada = PeerId(vec![1; 32]);
        let first = frame(&ada, b"ada", "Ada");
        bob.handle(&first, 0);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada");

        // The same bytes again within half the send interval: kept.
        bob.handle(&first, 1);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada");

        // A different frame within half the send interval of the accepted
        // one is dropped, even when valid; from then on it is checked and
        // accepted.
        let renamed = frame(&ada, b"ada", "Ada L.");
        bob.handle(&renamed, VERIFY_INTERVAL_MS - 1);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada");
        bob.handle(&renamed, VERIFY_INTERVAL_MS);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada L.");

        // An invalid frame after the interval is checked and dropped.
        let forged = forged(&ada, b"ada", "Eve", 1);
        bob.handle(&forged, 2 * VERIFY_INTERVAL_MS);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada L.");

        // Repeats of the accepted frame keep it beyond 60 seconds from its
        // acceptance.
        bob.handle(&renamed, VERIFY_INTERVAL_MS + ACTIVE_MS - 1);
        bob.tick(VERIFY_INTERVAL_MS + ACTIVE_MS + 1);
        assert_eq!(bob.peer_name(&ada).unwrap().name, "Ada L.");
    }

    /// A frame of `frame_at` whose last byte, in the signature, is
    /// flipped: it decodes and fails verification.
    fn forged(endpoint: &PeerId, seed: &[u8], name: &str, revision: u64) -> Datagram {
        let mut forged = frame_at(endpoint, seed, name, revision);
        let mut bytes = Vec::from(forged.bytes);
        *bytes.last_mut().unwrap() ^= 1;
        forged.bytes = bytes.into();
        forged
    }

    #[test]
    fn invalid_frames_are_checked_once_per_interval_per_endpoint() {
        let (mut bob, _) = node(2, b"bob");
        let named = PeerId(vec![1; 32]);
        let unnamed = PeerId(vec![3; 32]);
        bob.handle(&frame(&named, b"ada", "Ada"), 0);
        assert_eq!(bob.names.checks, 1);

        // Distinct invalid frames every 100 ms for 10 seconds, each
        // claiming a higher revision than any held, from an endpoint with
        // an accepted name and from one without.
        let mut checks = BTreeMap::new();
        for step in 1..100u64 {
            let now = step * 100;
            for (endpoint, seed) in [(&named, b"ada"), (&unnamed, b"eve")] {
                let before = bob.names.checks;
                let name = format!("Forged {step}");
                bob.handle(&forged(endpoint, seed, &name, 1_000 + step), now);
                if bob.names.checks != before {
                    checks
                        .entry(endpoint.clone())
                        .or_insert_with(Vec::new)
                        .push(now);
                }
            }
        }
        // The accepted name at 0 counts as the check of its interval.
        assert_eq!(checks[&named], [2_500, 5_000, 7_500]);
        assert_eq!(checks[&unnamed], [100, 2_600, 5_100, 7_600]);
        assert_eq!(bob.peer_name(&named).unwrap().name, "Ada");
        assert!(bob.peer_name(&unnamed).is_none());

        // A valid frame within the interval of a failed check is dropped
        // unchecked; after it, it is checked and accepted.
        let valid = frame_at(&unnamed, b"eve", "Eve", 5_000);
        bob.handle(&valid, 7_600 + VERIFY_INTERVAL_MS - 1);
        assert!(bob.peer_name(&unnamed).is_none());
        bob.handle(&valid, 7_600 + VERIFY_INTERVAL_MS);
        assert_eq!(bob.peer_name(&unnamed).unwrap().name, "Eve");
    }

    #[test]
    fn a_full_record_of_checks_gives_way_to_priority_endpoints_only() {
        let (mut bob, _) = node(2, b"bob");
        let endpoint = |index: usize| {
            let mut key = vec![2; 32];
            key[..8].copy_from_slice(&(index as u64).to_le_bytes());
            PeerId(key)
        };
        for index in 0..MAX_PEERS {
            bob.handle(&forged(&endpoint(index), b"eve", "Eve", 1), index as u64);
        }
        assert_eq!(bob.names.checks, MAX_PEERS);
        assert!(bob.names.received.is_empty());

        // The cache has room, but every endpoint was checked within the
        // interval: a new stranger is dropped unchecked.
        let late = endpoint(MAX_PEERS);
        bob.handle(&frame(&late, b"late", "Late"), 1_000);
        assert_eq!(bob.names.checks, MAX_PEERS);
        assert!(bob.peer_name(&late).is_none());

        // An endpoint added by address takes the place of the oldest check.
        let added = endpoint(MAX_PEERS + 1);
        bob.handle_with_address_check(&frame(&added, b"added", "Added"), 1_000, || true);
        assert_eq!(bob.peer_name(&added).unwrap().name, "Added");
        assert_eq!(bob.names.attempts.len(), MAX_PEERS);
        assert!(!bob.names.attempts.contains_key(&endpoint(0)));

        // Once the first checks are older than the interval, the stranger
        // is checked.
        bob.handle(&frame(&late, b"late", "Late"), VERIFY_INTERVAL_MS + 1);
        assert_eq!(bob.peer_name(&late).unwrap().name, "Late");
    }

    #[test]
    fn a_full_cache_makes_room_for_endpoints_added_by_address_only() {
        let (mut bob, _) = node(2, b"bob");
        let endpoint = |index: usize| {
            let mut key = vec![0; 32];
            key[..8].copy_from_slice(&(index as u64 + 10).to_le_bytes());
            PeerId(key)
        };
        for index in 0..MAX_PEERS {
            let seed = format!("stranger {index}");
            bob.handle(
                &frame(&endpoint(index), seed.as_bytes(), "Stranger"),
                index as u64,
            );
        }
        assert!(bob.peer_name(&endpoint(MAX_PEERS - 1)).is_some());

        // Another stranger finds no place, and its signature is not
        // checked.
        let late = endpoint(MAX_PEERS);
        let checks = bob.names.checks;
        bob.handle(&frame(&late, b"late", "Late"), 1_000);
        assert!(bob.peer_name(&late).is_none());
        assert_eq!(bob.names.checks, checks);

        // An endpoint added by address takes the place of the stranger seen
        // least recently.
        let added = endpoint(MAX_PEERS + 1);
        bob.handle_with_address_check(&frame(&added, b"added", "Added"), 1_000, || true);
        assert_eq!(bob.peer_name(&added).unwrap().name, "Added");
        assert!(bob.peer_name(&endpoint(0)).is_none());
        assert!(bob.peer_name(&endpoint(1)).is_some());

        // So does an endpoint holding an unexpired binding.
        let bound = endpoint(MAX_PEERS + 2);
        let (_, identity) = Classic
            .sig_keygen(&mut SeededEntropy::new(b"bound"))
            .unwrap();
        bob.peers
            .entry(bound.clone())
            .or_default()
            .insert(identity, 2_000);
        bob.handle(&frame(&bound, b"bound", "Bound"), 1_000);
        assert_eq!(bob.peer_name(&bound).unwrap().name, "Bound");
        assert!(bob.peer_name(&endpoint(1)).is_none());
        assert_eq!(bob.names.received.len(), MAX_PEERS);
    }

    #[test]
    fn a_full_cache_of_priority_endpoints_evicts_none() {
        let (mut bob, _) = node(2, b"bob");
        let endpoint = |index: usize| {
            let mut key = vec![1; 32];
            key[..8].copy_from_slice(&(index as u64).to_le_bytes());
            PeerId(key)
        };
        for index in 0..=MAX_PEERS {
            let seed = format!("known {index}");
            bob.handle_with_address_check(
                &frame(&endpoint(index), seed.as_bytes(), "Known"),
                0,
                || true,
            );
        }
        assert!(bob.peer_name(&endpoint(0)).is_some());
        assert!(bob.peer_name(&endpoint(MAX_PEERS)).is_none());
    }

    #[test]
    fn a_token_name_carries_no_endpoint_key_and_a_mailbox_signs_none() {
        let (ada, me) = node(1, b"ada");
        let registry = Registry::default();
        let name = ada.sign_name(&me, "Ada", 1).unwrap();
        name.verify(None, &registry).unwrap();
        assert!(name.verify(Some(&[1; 32]), &registry).is_err());
        let (_, other) = node(2, b"bob");
        assert_eq!(ada.sign_name(&other, "Bob", 1), Err(Error::UnknownIdentity));

        // A mailbox refuses before it looks for an identity.
        let mut mailbox = Node::new_mailbox(
            Registry::default(),
            PeerId(vec![4; 32]),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"mailbox")),
        );
        let refused: Error = airc_proto::Error::Invalid("a mailbox advertises no name").into();
        assert_eq!(mailbox.sign_name(&me, "Ada", 1), Err(refused.clone()));
        assert_eq!(
            mailbox.set_advertised_name(Some((&me, "Ada", 1))),
            Err(refused)
        );
        assert!(mailbox.advertised_name().is_none());
        assert!(!mailbox.announce_name(&PeerId(vec![1; 32]), 0));
    }

    #[test]
    fn a_frame_of_an_unknown_family_is_ignored() {
        let (mut bob, _) = node(2, b"bob");
        let from = PeerId(vec![1; 32]);
        for bytes in [
            b"\0AIRC\x06\x01anything".to_vec(),
            b"\0AIRC\x05\x02later version".to_vec(),
            b"\0AIRC\x7f".to_vec(),
        ] {
            bob.handle_with_address_check(
                &Datagram {
                    from: from.clone(),
                    to: PeerId(vec![2; 32]),
                    bytes: bytes.into(),
                },
                0,
                || true,
            );
        }
        assert!(bob.take_outbox().is_empty());
        assert!(bob.peer_name(&from).is_none());
        assert_eq!(bob.version_observations().count(), 0);
        assert!(bob.peer_release(&from).is_none());
    }
}
