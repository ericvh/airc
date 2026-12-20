//! Local mailbox sponsorship and exchange of signed registrations.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KeyFingerprint, PublicKey};
use airc_net::{PeerAddr, PeerId};
use airc_proto::{
    ChannelId, MailboxAddress, MailboxRegistration, MailboxRegistrationFrame, MailboxStatistics,
    MailboxStatisticsFrame, Signed, limits,
};

use super::{Error, Node, Stored};
use crate::channel::MailboxAccess;

fn mailbox_route(
    value: &MailboxRegistration,
    transport: airc_proto::TransportKind,
    endpoint: &[u8],
) -> Option<(PeerAddr, PublicKey)> {
    if value.transport != transport || value.endpoint == endpoint {
        return None;
    }
    Some(address_route(&value.endpoint, value.address.as_ref()?))
}

fn address_route(endpoint: &[u8], address: &MailboxAddress) -> (PeerAddr, PublicKey) {
    (
        PeerAddr {
            peer: PeerId(endpoint.to_vec()),
            relays: address.relays.clone(),
            direct: address.direct.clone(),
        },
        address.peer_auth_key.clone(),
    )
}

/// A registration and its effective authorization in the channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxStatus {
    /// Signed fields of the mailbox registration.
    pub registration: MailboxRegistration,
    /// Whether the registration authorizes the endpoint.
    pub active: bool,
    /// Last authenticated report, if the local sponsor may still read it.
    pub report: Option<MailboxReport>,
}

/// An authenticated group statistics report and the receiver's clock at receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxReport {
    /// Observations sent by the mailbox.
    pub statistics: MailboxStatistics,
    /// Local receipt time in Unix milliseconds.
    pub reported_ms: u64,
}

impl Node {
    /// Sets the current state of the mailbox's storage ceiling.
    pub fn set_mailbox_stalled(&mut self, stalled: bool) {
        self.mailbox_stalled = stalled;
    }

    /// Whether the local identity has an active registration for this endpoint.
    pub fn sponsors_mailbox(
        &mut self,
        sponsor: &PublicKey,
        channel: &ChannelId,
        peer: &PeerId,
    ) -> bool {
        let Some(replica) = self.channels.get_mut(channel) else {
            return false;
        };
        let registration = replica
            .mailbox_registrations
            .values()
            .find(|record| {
                record.value.sponsor == *sponsor
                    && record.value.endpoint == peer.0
                    && record.value.address.is_some()
            })
            .map(|record| record.value.clone());
        registration.is_some_and(|value| replica.registration_active(&value))
    }

    pub(super) fn receive_mailbox_statistics(
        &mut self,
        from: &PeerId,
        report: MailboxStatisticsFrame,
        now_ms: u64,
    ) {
        let Some(replica) = self.channels.get_mut(&report.channel) else {
            return;
        };
        let registration = replica
            .mailbox_registrations
            .values()
            .find(|record| {
                let value = &record.value;
                record.id == report.registration
                    && value.transport == self.transport
                    && value.endpoint == from.0
                    && self.locals.contains_key(&value.sponsor)
                    && value.address.as_ref().is_some_and(|address| {
                        self.mailbox_peer_keys.get(from) == Some(&address.peer_auth_key)
                    })
            })
            .map(|record| record.value.clone());
        if registration.is_some_and(|value| replica.registration_active(&value)) {
            self.mailbox_reports.insert(
                report.registration,
                MailboxReport {
                    statistics: report.statistics,
                    reported_ms: now_ms,
                },
            );
        }
    }

    /// Sets this mailbox's own peer authentication key.
    pub fn set_mailbox_key(&mut self, key: PublicKey) {
        self.mailbox_key = Some(key);
    }

    /// Replaces the proofs held for outgoing mailbox transfers with a
    /// snapshot of keys from the transport's current outbound connections.
    pub fn set_mailbox_peer_keys(&mut self, keys: BTreeMap<PeerId, PublicKey>) {
        self.mailbox_peer_keys = keys;
    }

    /// Registers a mailbox, or withdraws the registration for `endpoint`
    /// when `address` is absent. Repeating the same registration is idempotent.
    pub fn register_mailbox(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        endpoint: &PeerId,
        address: Option<MailboxAddress>,
    ) -> crate::Result<()> {
        self.require_lifecycle_writable(channel)?;
        self.check_signing_hold(me, channel)?;
        if !self.contacts.accepts_signing_key(me) {
            return Err(Error::UnavailableSigner);
        }
        let invalid = |message| airc_proto::Error::Invalid(message);
        let transport = self.transport;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let member = replica
            .members()
            .remove(me)
            .filter(|member| member.issuer.is_none())
            .ok_or_else(|| invalid("a mailbox sponsor must be a group member"))?;
        let authority = member
            .writer_since
            .ok_or_else(|| invalid("mailbox sponsorship requires writer authority"))?;
        let held = replica
            .mailbox_registrations
            .values()
            .map(|item| &item.value)
            .filter(|item| {
                &item.sponsor == me
                    && item.admission == member.admitted_by
                    && item.authority == authority
            })
            .collect::<Vec<_>>();
        let existing = held
            .iter()
            .copied()
            .find(|item| item.endpoint == endpoint.0);
        if existing.is_some_and(|item| item.address == address)
            || (existing.is_none() && address.is_none())
        {
            return Ok(());
        }
        let slot = if let Some(existing) = existing {
            existing.slot
        } else {
            (0..limits::MAX_MAILBOX_REGISTRATIONS)
                .find(|slot| {
                    held.iter()
                        .all(|item| item.slot != *slot || item.address.is_none())
                })
                .ok_or_else(|| invalid("mailbox registration limit reached"))?
        };
        let revision = held
            .iter()
            .find(|item| item.slot == slot)
            .map_or(0, |item| item.revision)
            .checked_add(1)
            .ok_or_else(|| invalid("mailbox registration revision exhausted"))?;
        let value = MailboxRegistration {
            channel: channel.clone(),
            sponsor: me.clone(),
            admission: member.admitted_by,
            authority,
            slot,
            revision,
            transport,
            endpoint: endpoint.0.clone(),
            address,
        };
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let signed = Signed::seal(&value, &local.secret, &self.registry)?;
        self.receive_mailbox_registration(signed);
        Ok(())
    }

    /// Lists held mailbox registrations and their resolved authorization.
    pub fn mailbox_registrations(&mut self) -> Vec<MailboxStatus> {
        let mut result = Vec::new();
        for replica in self.channels.values_mut() {
            let values = replica
                .mailbox_registrations
                .values()
                .map(|item| (item.value.clone(), item.id.clone()))
                .collect::<Vec<_>>();
            result.extend(values.into_iter().map(|(registration, id)| {
                let active = replica.registration_active(&registration);
                let report = active
                    .then(|| self.mailbox_reports.get(&id).cloned())
                    .flatten();
                MailboxStatus {
                    active,
                    registration,
                    report,
                }
            }));
        }
        result
    }

    /// Authenticated mailbox dial routes for live channels and for proof
    /// delivery while a deleted replica retains its routing evidence.
    pub fn sponsored_mailbox_routes(&mut self) -> Vec<(PeerAddr, PublicKey)> {
        let joined: BTreeSet<_> = self
            .channels
            .iter_mut()
            .filter_map(|(id, replica)| {
                replica
                    .shared_with(self.locals.keys())
                    .then_some(id.clone())
            })
            .collect();
        let transport = self.transport;
        let endpoint = self.peer.0.clone();
        let mut routes: Vec<_> = self
            .mailbox_registrations()
            .into_iter()
            .filter(|status| status.active && joined.contains(&status.registration.channel))
            .filter_map(|status| mailbox_route(&status.registration, transport, &endpoint))
            .collect();
        let active: BTreeSet<_> = routes
            .iter()
            .map(|(address, _)| address.peer.clone())
            .collect();
        for replica in self.retired_channels.values_mut() {
            if !replica.lifecycle_member(self.locals.keys()) {
                continue;
            }
            routes.extend(
                replica
                    .lifecycle_mailbox_registrations()
                    .filter_map(|value| mailbox_route(value, transport, &endpoint))
                    .filter(|(address, _)| !active.contains(&address.peer)),
            );
        }
        for group in self
            .purged_groups
            .values()
            .filter(|group| group.has_holder(self.locals.keys()))
        {
            routes.extend(
                group
                    .sponsored()
                    .filter(|(kind, peer, _)| *kind == transport && *peer != endpoint)
                    .map(|(_, peer, address)| address_route(peer, address))
                    .filter(|(address, _)| !active.contains(&address.peer)),
            );
        }
        routes
    }

    pub(super) fn receive_mailbox_registration_frame(
        &mut self,
        from: &PeerId,
        signed: Signed<MailboxRegistration>,
        now: u64,
    ) {
        let Ok(peeked) = signed.peek(&self.registry) else {
            return;
        };
        if self
            .channels
            .get(&peeked.value().channel)
            .is_some_and(|replica| replica.holds_mailbox_registration(peeked.value(), peeked.id()))
        {
            return;
        }
        // A configured seed can tell a keyless mailbox about a new group.
        // The group ACL must still arrive before the registration takes effect.
        if self.mailbox
            && self.mailbox_scope.is_none()
            && self.mailbox_seeds.contains(from)
            && self.channels.len() < limits::MAX_SCOPE_CHANNELS
            && !self.channels.contains_key(&peeked.value().channel)
            && let Ok(opened) = signed.open(&self.registry)
        {
            let value = opened.value;
            if value.endpoint == self.peer.0
                && value.transport == self.transport
                && value.address.as_ref().is_some_and(|address| {
                    self.mailbox_key.as_ref() == Some(&address.peer_auth_key)
                })
                && super::sync::peer_signers(&self.peers, from, now)
                    .any(|identity| *identity == value.sponsor)
            {
                self.join(&value.channel);
            }
        }
        self.receive_mailbox_registration(signed);
    }

    pub(super) fn receive_mailbox_registration(&mut self, signed: Signed<MailboxRegistration>) {
        if self
            .apply_mailbox_registration(signed.clone(), false)
            .unwrap_or(false)
        {
            self.stored.push(Stored::MailboxRegistration(signed));
        }
    }

    pub(super) fn restore_mailbox_registration(
        &mut self,
        signed: Signed<MailboxRegistration>,
    ) -> crate::Result<bool> {
        self.apply_mailbox_registration(signed, true)
    }

    fn apply_mailbox_registration(
        &mut self,
        signed: Signed<MailboxRegistration>,
        replay: bool,
    ) -> crate::Result<bool> {
        let opened = signed.open(&self.registry)?;
        if opened.value.transport != self.transport
            || (!replay
                && (self
                    .require_lifecycle_writable(&opened.value.channel)
                    .is_err()
                    || !self.contacts.accepts_signing_key(&opened.value.sponsor)))
        {
            return Ok(false);
        }
        let channel = &opened.value.channel;
        let replica = self.channels.get_mut(channel).or_else(|| {
            if replay {
                self.retired_channels.get_mut(channel)
            } else {
                None
            }
        });
        Ok(replica
            .is_some_and(|replica| replica.store_mailbox_registration(signed, opened, replay)))
    }

    pub(super) fn saved_mailbox_registrations(&self) -> Vec<&Signed<MailboxRegistration>> {
        self.channels
            .values()
            .chain(self.retired_channels.values())
            .flat_map(|replica| {
                replica
                    .mailbox_registrations
                    .values()
                    .map(|item| &item.signed)
            })
            .collect()
    }

    pub(super) fn send_mailbox_registrations(
        &mut self,
        to: &PeerId,
        members: &BTreeSet<PublicKey>,
    ) {
        let mut records = Vec::new();
        let key = self.mailbox_peer_keys.get(to);
        for replica in self.channels.values_mut() {
            let access = if replica.shared_with(members) {
                MailboxAccess::Active
            } else {
                replica.authenticated_mailbox_access(self.transport, &to.0, key)
            };
            if access.is_active() {
                records.extend(
                    replica
                        .mailbox_registrations
                        .values()
                        .filter(|record| replica.archive_allows_registration(&record.value))
                        .map(|record| (record, access.required_proof())),
                );
            } else {
                // A configured mailbox needs its own registration before it
                // can receive channel content. Its endpoint proves its key.
                records.extend(
                    replica
                        .mailbox_registrations
                        .values()
                        .filter(|record| {
                            record.value.endpoint == to.0
                                && replica.archive_allows_registration(&record.value)
                        })
                        .filter_map(|record| match &record.value.address {
                            None => Some((record, None)),
                            Some(_) if self.transport == airc_proto::TransportKind::InMemory => {
                                Some((record, None))
                            }
                            Some(address) if key == Some(&address.peer_auth_key) => {
                                Some((record, key.map(KeyFingerprint::peer_auth)))
                            }
                            Some(_) => None,
                        }),
                );
            }
        }
        if records.is_empty() {
            return;
        }
        let offset = self.mailbox_sync_offsets.entry(to.clone()).or_default();
        let count = records.len().min(8);
        let frames: Vec<_> = (0..count)
            .filter_map(|index| {
                let (record, proof) = records[(*offset + index) % records.len()];
                MailboxRegistrationFrame(record.signed.clone())
                    .to_bytes()
                    .ok()
                    .map(|bytes| (bytes, proof))
            })
            .collect();
        *offset = (*offset + count) % records.len();
        for (frame, proof) in frames {
            self.send_bytes_with_proof(to, frame, proof);
        }
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{
        OsEntropy, Registry, SeededEntropy, Suite, SuiteId,
        suites::{Classic, Hybrid},
    };
    use airc_net::Datagram;
    use airc_proto::{IdemKey, Summary, TransportKind, Wire};

    use super::*;

    #[test]
    fn incoming_proofs_leave_the_local_key_and_outbound_snapshot_unchanged() {
        let own = PeerId(vec![1]);
        let from = PeerId(vec![2]);
        let other = PeerId(vec![3]);
        let key = |byte| PublicKey::new(SuiteId(3), vec![byte]);
        let mut node = Node::new_mailbox(
            Registry::default(),
            own.clone(),
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        node.set_mailbox_key(key(1));
        let snapshot = BTreeMap::from([(from.clone(), key(2)), (other.clone(), key(3))]);
        node.set_mailbox_peer_keys(snapshot.clone());

        let datagram = Datagram {
            from,
            to: own,
            bytes: Default::default(),
        };
        node.handle_with_peer_key(&datagram, Some(key(4)), 0, || false);
        assert_eq!(node.mailbox_peer_keys, snapshot);
        node.handle(&datagram, 0);
        assert_eq!(node.mailbox_peer_keys, snapshot);

        let snapshot = BTreeMap::from([(other, key(3))]);
        node.set_mailbox_peer_keys(snapshot.clone());
        node.handle_with_peer_key(&datagram, Some(key(4)), 0, || false);
        assert_eq!(node.mailbox_peer_keys, snapshot);
        assert_eq!(node.mailbox_key, Some(key(1)));
    }

    #[test]
    fn mailbox_sync_attaches_proof_only_where_membership_does_not_authorize_delivery() {
        let mut entropy = SeededEntropy::new(b"mailbox outbound proof");
        let (signing, _) = Classic.sig_keygen(&mut entropy).unwrap();
        let (kem, _) = Classic.kem_keygen(&mut entropy).unwrap();
        let (_, mailbox_key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        let fingerprint = KeyFingerprint::peer_auth(&mailbox_key);
        let own = PeerId(vec![1; 32]);
        let peer = PeerId(vec![2; 32]);
        let mut node = Node::new(
            Registry::default(),
            own.clone(),
            TransportKind::Iroh,
            Box::new(entropy),
        );
        let member = node.add_identity(signing, kem, &[], 0).unwrap();
        let channel = node
            .create_channel(&member, "group", &[], IdemKey([1; 16]), 1)
            .unwrap();
        node.register_mailbox(
            &member,
            &channel,
            &peer,
            Some(MailboxAddress {
                peer_auth_key: mailbox_key.clone(),
                relays: Vec::new(),
                direct: Vec::new(),
            }),
        )
        .unwrap();
        // A driver takes what each event queued, pushes among it.
        node.take_outbound();

        let request = Datagram {
            from: peer.clone(),
            to: own,
            bytes: Wire::Sync {
                bindings: Vec::new(),
                summaries: vec![Summary::empty(channel)],
                reply: false,
            }
            .to_bytes()
            .unwrap()
            .into(),
        };
        let proofs = |node: &mut Node| {
            node.handle_with_peer_key(&request, Some(mailbox_key.clone()), 5, || false);
            node.take_outbound()
                .into_iter()
                .filter_map(|outbound| {
                    matches!(
                        Wire::from_bytes(&outbound.datagram.bytes),
                        Ok(Wire::Envelopes(_))
                    )
                    .then_some(outbound.required_proof)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(proofs(&mut node), [Some(fingerprint)]);
        // The entries just sent would be passed over in a repeated answer.
        node.in_transit.clear();
        node.peers.entry(peer).or_default().insert(member, 10);
        assert_eq!(proofs(&mut node), [None]);
    }
}
