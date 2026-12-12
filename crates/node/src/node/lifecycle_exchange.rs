//! Exchange detached lifecycle evidence on authenticated group routes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use airc_crypto::Digest;
use airc_net::PeerId;
use airc_proto::lifecycle::{LifecycleExchange, LifecycleProof, LifecycleProofRef};
use airc_proto::{ChannelId, limits};

use super::Node;
use super::exchange::{PULL_TIMEOUT_MS, RateWindow, evidence_page};
use super::sync::peer_signers;
use crate::channel::MailboxAccess;

const MAX_TRANSFERS: usize = 2;
const PAGES_PER_WINDOW: u8 = 8;
const RETRY_MS: u64 = 1_000;
const TRANSFER_TIMEOUT_MS: u64 = 2 * PULL_TIMEOUT_MS;
const RECENT_TRANSFERS: usize = 128;
/// Simultaneous endpoint and channel pairs proved by pending invitations.
const MAX_INVITATION_ROUTES: usize = 256;

type InvitationRoutes = BTreeMap<(PeerId, ChannelId), u64>;

fn remember_invitation_route(
    routes: &mut InvitationRoutes,
    peer: &PeerId,
    channel: &ChannelId,
    expires_ms: u64,
    now_ms: u64,
) {
    routes.insert(
        (peer.clone(), channel.clone()),
        expires_ms.min(now_ms.saturating_add(PULL_TIMEOUT_MS)),
    );
}

struct Pull {
    proof: LifecycleProofRef,
    bytes: Vec<u8>,
    total: Option<u32>,
    started_ms: u64,
    progress_ms: u64,
    requested_ms: u64,
}

#[derive(Default)]
pub(super) struct Transfers {
    pulls: BTreeMap<PeerId, Pull>,
    answered: BTreeMap<PeerId, RateWindow>,
    known: BTreeMap<(PeerId, ChannelId), (Digest, u64)>,
    // Evidence ready for the driver's commit-before-apply path.
    received: BTreeMap<ChannelId, Vec<u8>>,
    recent: VecDeque<(LifecycleProofRef, u64)>,
    // Recheck a durable pending archive after new history arrives.
    backfilled: BTreeSet<ChannelId>,
    // An invitee accepts proof offers and pages only from its issuing endpoint.
    invitation_issuers: InvitationRoutes,
    // An issuer supplies pages to a caller that proved a closed invitation.
    invitees: InvitationRoutes,
}

impl Transfers {
    pub(super) fn expire(&mut self, now_ms: u64) {
        self.pulls.retain(|_, pull| {
            now_ms.saturating_sub(pull.progress_ms) < PULL_TIMEOUT_MS
                && now_ms.saturating_sub(pull.started_ms) < TRANSFER_TIMEOUT_MS
        });
        self.recent.retain(|(_, expires)| now_ms < *expires);
        self.answered.retain(|_, window| !window.ended(now_ms));
        self.known.retain(|_, (_, expires)| now_ms < *expires);
        self.invitation_issuers.retain(|_, expiry| *expiry > now_ms);
        self.invitees.retain(|_, expiry| *expiry > now_ms);
    }

    pub(super) fn peer_knows(&self, peer: &PeerId, proof: &LifecycleProofRef, now_ms: u64) -> bool {
        self.known
            .get(&(peer.clone(), proof.channel.clone()))
            .is_some_and(|(digest, expires)| digest == &proof.digest && now_ms < *expires)
    }
}

impl Node {
    /// Takes the next downloaded proof or pending archive whose history changed.
    /// The driver commits any accepted receipt before restoring it to the node.
    pub fn take_lifecycle_candidate(&mut self) -> Option<(ChannelId, Vec<u8>)> {
        if let Some(received) = self.lifecycle_transfers.received.pop_first() {
            return Some(received);
        }
        while let Some(channel) = self.lifecycle_transfers.backfilled.pop_first() {
            if let Some(proof) = self.pending_lifecycle_archive(&channel) {
                let proof = proof.to_vec();
                return Some((channel, proof));
            }
        }
        None
    }

    pub(super) fn recheck_archive_after_history(&mut self, channel: &ChannelId) {
        if self.pending_lifecycle_archive(channel).is_some() {
            self.lifecycle_transfers.backfilled.insert(channel.clone());
        }
    }

    /// Authorize every frame with the live binding or the transport's
    /// current mailbox proof. A retired replica supplies only proof access.
    fn lifecycle_route(
        &mut self,
        peer: &PeerId,
        channel: &ChannelId,
        now_ms: u64,
    ) -> MailboxAccess {
        if channel.is_direct() || !self.mailbox_tracks(channel) {
            return MailboxAccess::None;
        }
        let signers = peer_signers(&self.peers, peer, now_ms)
            .filter(|signer| self.contacts.accepts_signing_key(signer));
        if let Some(group) = self.purged_groups.get(channel) {
            if self.mailbox
                && !group
                    .mailbox_access(self.transport, &self.peer.0, self.mailbox_key.as_ref())
                    .is_active()
            {
                return MailboxAccess::None;
            }
            return if group.has_holder(signers) {
                MailboxAccess::Active
            } else {
                group.mailbox_access(self.transport, &peer.0, self.mailbox_peer_keys.get(peer))
            };
        }
        let Some(replica) = self
            .channels
            .get_mut(channel)
            .or_else(|| self.retired_channels.get_mut(channel))
        else {
            return MailboxAccess::None;
        };
        if self.mailbox
            && !replica
                .lifecycle_mailbox_access(self.transport, &self.peer.0, self.mailbox_key.as_ref())
                .is_active()
        {
            return MailboxAccess::None;
        }
        if replica.lifecycle_member(signers) {
            MailboxAccess::Active
        } else {
            replica.lifecycle_mailbox_access(
                self.transport,
                &peer.0,
                self.mailbox_peer_keys.get(peer),
            )
        }
    }

    pub(super) fn expect_invitation_lifecycle(
        &mut self,
        issuer: &PeerId,
        channel: &ChannelId,
        expires_ms: u64,
        now_ms: u64,
    ) {
        remember_invitation_route(
            &mut self.lifecycle_transfers.invitation_issuers,
            issuer,
            channel,
            expires_ms,
            now_ms,
        );
    }

    /// Revokes issuer routes before resending the still-pending invitations.
    pub fn reset_invitation_lifecycle_expectations(&mut self) {
        self.lifecycle_transfers.invitation_issuers.clear();
    }

    /// Offers lifecycle evidence on the authenticated route whose bearer
    /// invitation the issuer verified. This route can only read proof pages.
    pub fn offer_lifecycle_to_invitee(
        &mut self,
        peer: &PeerId,
        channel: &ChannelId,
        expires_ms: u64,
        now_ms: u64,
    ) {
        let Some((reference, _)) = self.offered_lifecycle_proof(channel) else {
            return;
        };
        let offer = LifecycleExchange::Offer(reference.clone());
        if expires_ms <= now_ms {
            return;
        }
        let routes = &mut self.lifecycle_transfers.invitees;
        routes.retain(|_, expiry| *expiry > now_ms);
        if routes.len() >= MAX_INVITATION_ROUTES
            && !routes.contains_key(&(peer.clone(), channel.clone()))
        {
            return;
        }
        remember_invitation_route(routes, peer, channel, expires_ms, now_ms);
        self.emit_lifecycle(peer, MailboxAccess::Active, &offer);
    }

    fn allows_invitation_frame(&self, peer: &PeerId, frame: &LifecycleExchange) -> bool {
        let routes = match frame {
            LifecycleExchange::Offer(_) | LifecycleExchange::Page { .. } => {
                &self.lifecycle_transfers.invitation_issuers
            }
            LifecycleExchange::Read { .. } => &self.lifecycle_transfers.invitees,
            LifecycleExchange::Known(_) => return false,
        };
        routes.contains_key(&(peer.clone(), frame.proof().channel.clone()))
    }

    pub(super) fn offer_lifecycle(&mut self, peer: &PeerId, channel: &ChannelId, now_ms: u64) {
        let Some((reference, _)) = self.offered_lifecycle_proof(channel) else {
            return;
        };
        let offer = LifecycleExchange::Offer(reference.clone());
        let access = self.lifecycle_route(peer, channel, now_ms);
        if access.is_active() {
            self.emit_lifecycle(peer, access, &offer);
        }
    }

    pub(super) fn archived_peer_ready(
        &self,
        peer: &PeerId,
        channel: &ChannelId,
        now_ms: u64,
    ) -> bool {
        !self
            .channels
            .get(channel)
            .is_some_and(crate::channel::Channel::is_archived)
            || self
                .offered_lifecycle_proof(channel)
                .is_some_and(|(proof, _)| self.lifecycle_transfers.peer_knows(peer, proof, now_ms))
    }

    pub(super) fn on_lifecycle_exchange(
        &mut self,
        peer: &PeerId,
        frame: LifecycleExchange,
        now_ms: u64,
    ) {
        self.lifecycle_transfers.expire(now_ms);
        let access = self.lifecycle_route(peer, &frame.proof().channel, now_ms);
        let access = if !access.is_active() && self.allows_invitation_frame(peer, &frame) {
            MailboxAccess::Active
        } else {
            access
        };
        if !access.is_active() {
            return;
        }
        let answer = match frame {
            LifecycleExchange::Offer(proof) if self.knows_lifecycle_proof(&proof) => {
                Some(LifecycleExchange::Known(proof))
            }
            LifecycleExchange::Offer(proof) => self.pull_lifecycle(peer, proof, now_ms),
            LifecycleExchange::Known(proof) => {
                if self
                    .offered_lifecycle_proof(&proof.channel)
                    .is_some_and(|(selected, _)| selected == &proof)
                {
                    self.lifecycle_transfers.known.insert(
                        (peer.clone(), proof.channel),
                        (proof.digest, now_ms.saturating_add(PULL_TIMEOUT_MS)),
                    );
                }
                None
            }
            LifecycleExchange::Read { proof, offset } => {
                self.read_lifecycle(peer, proof, offset, now_ms)
            }
            LifecycleExchange::Page {
                proof,
                offset,
                total,
                bytes,
            } => self.receive_lifecycle_page(peer, proof, offset, total, bytes, now_ms),
        };
        if let Some(answer) = answer {
            self.emit_lifecycle(peer, access, &answer);
        }
    }

    fn pull_lifecycle(
        &mut self,
        peer: &PeerId,
        proof: LifecycleProofRef,
        now_ms: u64,
    ) -> Option<LifecycleExchange> {
        if self
            .lifecycle_transfers
            .received
            .contains_key(&proof.channel)
        {
            return None;
        }
        let transfers = &mut self.lifecycle_transfers;
        if transfers
            .recent
            .iter()
            .any(|(received, _)| received == &proof)
        {
            return None;
        }
        if let Some(pull) = transfers.pulls.get_mut(peer) {
            if pull.proof != proof {
                // A peer that selected a newer decision can no longer serve
                // the old proof. Wait for stalled progress before replacing it.
                if pull.proof.channel != proof.channel
                    || now_ms.saturating_sub(pull.progress_ms) < 2 * RETRY_MS
                {
                    return None;
                }
                transfers.pulls.remove(peer);
            } else {
                if now_ms.saturating_sub(pull.requested_ms) < RETRY_MS {
                    return None;
                }
                pull.requested_ms = now_ms;
                let offset = u32::try_from(pull.bytes.len()).expect("the proof length is bounded");
                return Some(LifecycleExchange::Read { proof, offset });
            }
        }
        if transfers.pulls.len() + transfers.received.len() >= MAX_TRANSFERS
            || transfers.pulls.values().any(|pull| pull.proof == proof)
        {
            return None;
        }
        transfers.pulls.insert(
            peer.clone(),
            Pull {
                proof: proof.clone(),
                bytes: Vec::new(),
                total: None,
                started_ms: now_ms,
                progress_ms: now_ms,
                requested_ms: now_ms,
            },
        );
        Some(LifecycleExchange::Read { proof, offset: 0 })
    }

    fn read_lifecycle(
        &mut self,
        peer: &PeerId,
        proof: LifecycleProofRef,
        offset: u32,
        now_ms: u64,
    ) -> Option<LifecycleExchange> {
        let window = self
            .lifecycle_transfers
            .answered
            .entry(peer.clone())
            .or_default();
        if !window.allow(now_ms, PAGES_PER_WINDOW) {
            return None;
        }
        let (selected, bytes) = self.offered_lifecycle_proof(&proof.channel)?;
        if selected != &proof {
            return None;
        }
        let (total, bytes) = evidence_page(bytes, offset, limits::LIFECYCLE_PAGE_BYTES)?;
        Some(LifecycleExchange::Page {
            proof,
            offset,
            total,
            bytes,
        })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one checked page and its receive context"
    )]
    fn receive_lifecycle_page(
        &mut self,
        peer: &PeerId,
        proof: LifecycleProofRef,
        offset: u32,
        total: u32,
        bytes: Vec<u8>,
        now_ms: u64,
    ) -> Option<LifecycleExchange> {
        let transfers = &mut self.lifecycle_transfers;
        let pull = transfers.pulls.get_mut(peer)?;
        if pull.proof != proof
            || offset as usize != pull.bytes.len()
            || pull.total.is_some_and(|known| known != total)
        {
            return None;
        }
        pull.total = Some(total);
        pull.bytes.extend(bytes);
        pull.progress_ms = now_ms;
        if pull.bytes.len() < total as usize {
            pull.requested_ms = now_ms;
            let offset = u32::try_from(pull.bytes.len()).expect("the proof length is bounded");
            return Some(LifecycleExchange::Read { proof, offset });
        }
        let pull = transfers.pulls.remove(peer)?;
        let reference =
            LifecycleProofRef::new(proof.channel.clone(), &pull.bytes, &self.registry).ok()?;
        if reference == proof {
            if LifecycleProof::permits_peer_exchange(&pull.bytes, &self.registry) == Ok(true) {
                transfers
                    .received
                    .entry(proof.channel.clone())
                    .or_insert(pull.bytes);
            }
            if transfers.recent.len() == RECENT_TRANSFERS {
                transfers.recent.pop_front();
            }
            transfers
                .recent
                .push_back((proof, now_ms.saturating_add(PULL_TIMEOUT_MS)));
        }
        None
    }

    fn emit_lifecycle(&mut self, peer: &PeerId, access: MailboxAccess, frame: &LifecycleExchange) {
        if let Ok(bytes) = frame.to_bytes() {
            self.send_bytes_with_proof(peer, bytes, access.required_proof());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{OsEntropy, Registry, Suite, suites::Classic};
    use airc_proto::TransportKind;

    #[test]
    fn a_replacement_from_the_same_issuer_restarts_a_stalled_pull() {
        let registry = Registry::default();
        let channel = ChannelId::Group(Classic.hash(&[b"group"]));
        let archive = LifecycleProofRef::new(channel.clone(), b"archive", &registry).unwrap();
        let deletion = LifecycleProofRef::new(channel, b"deletion", &registry).unwrap();
        let issuer = PeerId(vec![1]);
        let mut invitee = Node::new(
            registry,
            PeerId(vec![2]),
            TransportKind::InMemory,
            Box::new(OsEntropy),
        );
        assert!(
            invitee
                .pull_lifecycle(&issuer, archive.clone(), 0)
                .is_some()
        );
        let pull = invitee.lifecycle_transfers.pulls.get_mut(&issuer).unwrap();
        pull.bytes.extend(b"first page");
        pull.progress_ms = 1;
        assert!(
            invitee
                .pull_lifecycle(&issuer, deletion.clone(), 2 * RETRY_MS)
                .is_none()
        );
        assert_eq!(
            invitee.pull_lifecycle(&issuer, deletion.clone(), 1 + 2 * RETRY_MS),
            Some(LifecycleExchange::Read {
                proof: deletion,
                offset: 0
            }),
        );
        assert!(invitee.lifecycle_transfers.pulls[&issuer].bytes.is_empty());
    }
}
