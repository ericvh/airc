//! Evidence needed after the deleted replica's envelopes are purged.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{ChannelId, MailboxAddress, TransportKind};
use serde::{Deserialize, Serialize};

use super::{Node, Rotations};
use crate::channel::{Channel, MailboxAccess, mailbox::proof_mailbox_access};

#[derive(Serialize, Deserialize)]
pub(in crate::node) struct PurgedGroup {
    members: BTreeSet<PublicKey>,
    mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    sponsored: Vec<(TransportKind, Vec<u8>, MailboxAddress)>,
    pub(super) rotations: Rotations,
    pub(super) forks: BTreeSet<PublicKey>,
    pub(super) disputed_seats: BTreeSet<PublicKey>,
}

impl PurgedGroup {
    fn from_retired(replica: &mut Channel, registry: &Registry) -> Self {
        let routing = replica.lifecycle_routing();
        let members = routing.admitted_identities().cloned().collect();
        let mailboxes = routing.known_mailboxes.clone();
        let sponsored = replica
            .lifecycle_mailbox_registrations()
            .filter_map(|registration| {
                let address = registration.address.as_ref()?;
                Some((
                    registration.transport,
                    registration.endpoint.clone(),
                    address.clone(),
                ))
            })
            .collect();
        let rotations = replica.permanent_rotations();
        let forks: BTreeSet<_> = replica.forks().map(|(author, _)| author.clone()).collect();
        let disputed_seats = forks
            .iter()
            .filter(|seat| replica.has_disputed_seat_rotation(seat, registry))
            .cloned()
            .collect();
        Self {
            members,
            mailboxes,
            sponsored,
            rotations,
            forks,
            disputed_seats,
        }
    }

    pub(in crate::node) fn has_holder<'a>(
        &self,
        identities: impl IntoIterator<Item = &'a PublicKey>,
    ) -> bool {
        identities
            .into_iter()
            .any(|identity| self.members.contains(identity))
    }

    pub(in crate::node) fn sponsored(
        &self,
    ) -> impl Iterator<Item = (TransportKind, &[u8], &MailboxAddress)> {
        self.sponsored
            .iter()
            .map(|(transport, endpoint, address)| (*transport, endpoint.as_slice(), address))
    }

    pub(in crate::node) fn mailbox_access(
        &self,
        transport: TransportKind,
        endpoint: &[u8],
        key: Option<&PublicKey>,
    ) -> MailboxAccess {
        let legacy = self
            .mailboxes
            .get(&transport)
            .is_some_and(|peers| peers.contains(endpoint));
        let addresses = self.sponsored().filter_map(|(kind, peer, address)| {
            (kind == transport && peer == endpoint).then_some(address)
        });
        proof_mailbox_access(legacy, transport, key, addresses)
    }
}

pub(in crate::node) type PurgedGroups = BTreeMap<ChannelId, PurgedGroup>;

impl Node {
    /// Whether a committed deletion still has replica history awaiting removal.
    pub fn has_retired_history(&self) -> bool {
        !self.retired_channels.is_empty()
    }

    /// Drops deleted history and schedules its rows for removal in the next
    /// checkpoint. Requires the tombstones to have committed before retirement.
    pub fn purge_retired_history(&mut self) {
        for (channel, mut replica) in std::mem::take(&mut self.retired_channels) {
            self.removed_rows.extend(replica.entry_ids().cloned());
            self.purged_groups
                .entry(channel)
                .or_insert_with(|| PurgedGroup::from_retired(&mut replica, &self.registry));
        }
    }
}
