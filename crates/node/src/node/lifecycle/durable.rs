//! Durable receipt of group decisions and their channel-scoped authority evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{Digest, PublicKey, Registry};
use airc_proto::lifecycle::{
    ArchiveBoundary, LifecycleAction, LifecycleApproval, LifecycleProof, LifecycleProofRef,
    LifecycleSeatTransfer,
};
use airc_proto::owner::{OwnerRecord, VerifiedOwnerHistory};
use airc_proto::{ChannelId, Error as ProtocolError};
use serde::{Deserialize, Serialize};

use super::{Node, TransferPosition};
use crate::channel::Channel;
use crate::node::contacts::{Contacts, SavedContacts, SavedContactsRef};
use crate::{Result, Stored};

/// A checked receipt, with any evidence the driver needs to commit.
/// Append the record and replay it before reporting the authority result.
pub struct PreparedLifecycleReceipt {
    /// The decision or conflict evidence to append to the journal.
    pub record: Option<Stored>,
    /// Whether authority was verified now or retained from a durable receipt.
    pub authority: Result<()>,
    /// Whether an authorized archive still needs its history checked.
    pub waiting_for_history: bool,
    /// Whether committing this record changes the selected decision.
    pub changes_history: bool,
}

/// Local receipts for a known group, including a purged or pending group.
pub struct LifecycleStatus<'a> {
    /// The selected action and its proof, if a closure is in force.
    pub selected: Option<(&'a LifecycleAction, &'a LifecycleProofRef)>,
    /// A separate archive proof that still needs its history verified.
    pub pending_archive: Option<&'a LifecycleProofRef>,
}

#[derive(Default)]
pub(in crate::node) struct LifecycleReceipts(BTreeMap<ChannelId, Received>);

#[derive(Default)]
pub(super) struct Received {
    decision: Option<Decision>,
    pending_archive: Option<Decision>,
    pub(super) owners: Contacts,
    pub(super) seats: LearnedSeats,
}

struct Decision {
    reference: LifecycleProofRef,
    bytes: Arc<Vec<u8>>,
    permit: airc_net::DatagramPermit,
    action: LifecycleAction,
    boundary: Option<Arc<ArchiveBoundary>>,
    approvals: Vec<LifecycleApproval>,
    digest: Digest,
}

// Prefer complete archive evidence to heads-only receipts from older builds.
fn decision_order<'a>(action: &LifecycleAction, digest: &'a Digest) -> (u8, &'a Digest) {
    let priority = match action {
        LifecycleAction::Delete => 0,
        LifecycleAction::ArchiveWithStructuralRanges { .. } => 1,
        LifecycleAction::Archive { .. } => 2,
    };
    (priority, digest)
}

impl Decision {
    fn order(&self) -> (u8, &Digest) {
        decision_order(&self.action, &self.digest)
    }

    fn replaced_by(
        &self,
        action: &LifecycleAction,
        approvals: &[LifecycleApproval],
        digest: &Digest,
    ) -> bool {
        let proposed = decision_order(action, digest);
        let held = self.order();
        proposed < held || (proposed == held && self.approvals != approvals)
    }
}

impl Received {
    fn is_deleted(&self) -> bool {
        self.decision
            .as_ref()
            .is_some_and(|decision| decision.action == LifecycleAction::Delete)
    }

    fn wants_pending(
        &self,
        action: &LifecycleAction,
        digest: &Digest,
        approvals: &[LifecycleApproval],
    ) -> bool {
        self.decision
            .as_ref()
            .is_none_or(|current| decision_order(action, digest) < current.order())
            && self
                .pending_archive
                .as_ref()
                .is_none_or(|pending| pending.replaced_by(action, approvals, digest))
    }

    fn install(&mut self, decision: Option<Decision>, pending_archive: Option<Decision>) {
        if let Some(decision) = decision
            && self.decision.as_ref().is_none_or(|old| {
                old.replaced_by(&decision.action, &decision.approvals, &decision.digest)
            })
        {
            if self
                .pending_archive
                .as_ref()
                .is_some_and(|pending| decision.order() <= pending.order())
            {
                self.pending_archive = None;
            }
            if let Some(previous) = self.decision.replace(decision) {
                previous.permit.revoke();
            }
        }
        if let Some(pending) = pending_archive
            && self.wants_pending(&pending.action, &pending.digest, &pending.approvals)
        {
            self.pending_archive = Some(pending);
        }
    }
}

#[derive(Default)]
pub(super) struct LearnedSeats(BTreeMap<TransferPosition, Witnesses>);

struct Move {
    digest: Digest,
    transfer: LifecycleSeatTransfer,
    bytes: Vec<u8>,
}

struct Witnesses {
    first: Move,
    second: Option<Move>,
}

pub(super) enum Learned<'a> {
    Unknown,
    Known(&'a LifecycleSeatTransfer),
    Disputed,
}

impl LearnedSeats {
    fn position(transfer: &LifecycleSeatTransfer) -> TransferPosition {
        let claim = transfer.statement();
        (
            claim.seat.clone(),
            claim.previous.clone(),
            claim.former.clone(),
        )
    }

    pub(super) fn at(
        &self,
        seat: &PublicKey,
        previous: &Option<Digest>,
        former: &PublicKey,
    ) -> Learned<'_> {
        match self
            .0
            .get(&(seat.clone(), previous.clone(), former.clone()))
        {
            None => Learned::Unknown,
            Some(Witnesses {
                second: Some(_), ..
            }) => Learned::Disputed,
            Some(witnesses) => Learned::Known(&witnesses.first.transfer),
        }
    }

    pub(super) fn compatible(&self, transfer: &LifecycleSeatTransfer) -> bool {
        let position = Self::position(transfer);
        let proposal = transfer.statement();
        self.0.iter().all(|(known, witnesses)| {
            known == &position
                || std::iter::once(&witnesses.first)
                    .chain(&witnesses.second)
                    .all(|movement| {
                        let held = movement.transfer.statement();
                        proposal.successor != held.successor && proposal.rotation != held.rotation
                    })
        })
    }

    fn wants(&self, transfer: &LifecycleSeatTransfer, digest: &Digest, admitted: bool) -> bool {
        if !self.compatible(transfer) {
            return false;
        }
        match self.0.get(&Self::position(transfer)) {
            None => admitted,
            Some(witnesses) => witnesses.second.is_none() && &witnesses.first.digest != digest,
        }
    }

    fn insert(&mut self, movement: Move) {
        let position = Self::position(&movement.transfer);
        match self.0.entry(position) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Witnesses {
                    first: movement,
                    second: None,
                });
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let witnesses = entry.get_mut();
                if witnesses.second.is_none() && witnesses.first.digest != movement.digest {
                    witnesses.second = Some(movement);
                }
            }
        }
    }

    fn snapshot(&self) -> Vec<&[u8]> {
        self.0
            .values()
            .flat_map(|witnesses| {
                std::iter::once(&witnesses.first)
                    .chain(&witnesses.second)
                    .map(|movement| movement.bytes.as_slice())
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
pub(in crate::node) struct SavedGroup<Proof, Owners, Transfers> {
    decision: Proof,
    pending_archive: Proof,
    owners: Owners,
    transfers: Transfers,
}

pub(in crate::node) type SavedLifecycle =
    BTreeMap<ChannelId, SavedGroup<Option<Vec<u8>>, SavedContacts, Vec<Vec<u8>>>>;
pub(in crate::node) type SavedLifecycleRef<'a> =
    BTreeMap<&'a ChannelId, SavedGroup<Option<&'a [u8]>, SavedContactsRef<'a>, Vec<&'a [u8]>>>;

impl LifecycleReceipts {
    pub(super) fn group(&self, channel: &ChannelId) -> Option<&Received> {
        self.0.get(channel)
    }

    pub(super) fn has_receipt(&self, channel: &ChannelId) -> bool {
        self.group(channel)
            .is_some_and(|group| group.decision.is_some() || group.pending_archive.is_some())
    }

    pub(in crate::node) fn has_tombstone(&self, channel: &ChannelId) -> bool {
        self.group(channel).is_some_and(Received::is_deleted)
    }

    pub(in crate::node) fn closed_channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.0
            .iter()
            .filter_map(|(channel, receipt)| receipt.decision.as_ref().map(|_| channel))
    }

    pub(in crate::node) fn deleted_channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.0
            .iter()
            .filter_map(|(channel, receipt)| receipt.is_deleted().then_some(channel))
    }

    pub(in crate::node) fn pending_boundary(
        &self,
        channel: &ChannelId,
    ) -> Option<Arc<ArchiveBoundary>> {
        self.group(channel)?
            .pending_archive
            .as_ref()?
            .boundary
            .clone()
    }

    pub(in crate::node) fn archive_boundaries(
        &self,
        pending: bool,
    ) -> impl Iterator<Item = (&ChannelId, &Arc<ArchiveBoundary>)> {
        self.0.iter().filter_map(move |(id, group)| {
            let decision = if pending {
                &group.pending_archive
            } else {
                &group.decision
            };
            Some((id, decision.as_ref()?.boundary.as_ref()?))
        })
    }

    pub(in crate::node) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(in crate::node) fn snapshot(&self) -> SavedLifecycleRef<'_> {
        self.0
            .iter()
            .map(|(id, group)| {
                (
                    id,
                    SavedGroup {
                        decision: group
                            .decision
                            .as_ref()
                            .map(|decision| decision.bytes.as_slice()),
                        pending_archive: group
                            .pending_archive
                            .as_ref()
                            .map(|archive| archive.bytes.as_slice()),
                        owners: group.owners.snapshot(),
                        transfers: group.seats.snapshot(),
                    },
                )
            })
            .collect()
    }

    pub(in crate::node) fn restore(saved: SavedLifecycle, registry: &Registry) -> Result<Self> {
        let mut groups = BTreeMap::new();
        for (id, saved) in saved {
            let decision = decode_decision(&id, saved.decision, registry)?;
            let pending_archive = decode_pending(&id, saved.pending_archive, registry)?;
            let mut owners = Contacts::restore(saved.owners, registry)?;
            owners.refresh_unavailable();
            let mut seats = LearnedSeats::default();
            for movement in decode_transfers(&id, saved.transfers, registry)? {
                seats.insert(movement);
            }
            groups.insert(
                id,
                Received {
                    decision,
                    pending_archive,
                    owners,
                    seats,
                },
            );
        }
        Ok(Self(groups))
    }
}

fn decode_decision(
    channel: &ChannelId,
    bytes: Option<Vec<u8>>,
    registry: &Registry,
) -> Result<Option<Decision>> {
    bytes
        .map(|bytes| {
            let proof = LifecycleProof::from_bytes(&bytes, channel, registry)?;
            let digest = proof.statement().commitment(registry)?;
            Ok(Decision {
                reference: LifecycleProofRef::new(channel.clone(), &bytes, registry)?,
                bytes: Arc::new(bytes),
                permit: airc_net::DatagramPermit::default(),
                action: proof.statement().action().clone(),
                boundary: proof.evidence().boundary.clone().map(Arc::new),
                approvals: proof.approvals().to_vec(),
                digest,
            })
        })
        .transpose()
}

pub(in crate::node) fn journal_deletions(
    records: &[Stored],
    registry: &Registry,
) -> Result<BTreeSet<ChannelId>> {
    let mut deleted = BTreeSet::new();
    for record in records {
        if let Stored::LifecycleReceipt {
            channel,
            proof: Some(bytes),
            ..
        } = record
            && !deleted.contains(channel)
            && *LifecycleProof::from_bytes(bytes, channel, registry)?
                .statement()
                .action()
                == LifecycleAction::Delete
        {
            deleted.insert(channel.clone());
        }
    }
    Ok(deleted)
}

fn decode_pending(
    channel: &ChannelId,
    bytes: Option<Vec<u8>>,
    registry: &Registry,
) -> Result<Option<Decision>> {
    let pending = decode_decision(channel, bytes, registry)?;
    if pending
        .as_ref()
        .is_some_and(|proof| proof.action == LifecycleAction::Delete)
    {
        return Err(ProtocolError::Invalid("only an archive can wait for history").into());
    }
    Ok(pending)
}

fn decode_transfers(
    channel: &ChannelId,
    transfers: Vec<Vec<u8>>,
    registry: &Registry,
) -> Result<Vec<Move>> {
    transfers
        .into_iter()
        .map(|bytes| {
            let transfer = LifecycleSeatTransfer::from_bytes(&bytes, registry)?;
            if &transfer.statement().channel != channel {
                return Err(
                    ProtocolError::Invalid("lifecycle seat transfer names another group").into(),
                );
            }
            let digest = transfer.commitment(registry)?;
            Ok(Move {
                digest,
                transfer,
                bytes,
            })
        })
        .collect()
}

fn decode_owner(records: &[Vec<u8>], registry: &Registry) -> Result<Option<VerifiedOwnerHistory>> {
    let records = records
        .iter()
        .map(|bytes| OwnerRecord::from_bytes(bytes))
        .collect::<airc_proto::Result<Vec<_>>>()?;
    let Some(first) = records.first() else {
        return Ok(None);
    };
    let pin = first.change()?.enrollment_id(registry)?;
    Ok(Some(VerifiedOwnerHistory::verify(
        &pin, &records, registry,
    )?))
}

impl Node {
    /// Checks the selected and provisional lifecycle receipts of a group.
    pub fn lifecycle_status(&self, channel: &ChannelId) -> Result<LifecycleStatus<'_>> {
        if channel.is_direct() {
            return Err(
                ProtocolError::Invalid("channel lifecycle decisions require a group").into(),
            );
        }
        self.require_lifecycle_group(channel)?;
        let held = self.lifecycle.group(channel);
        Ok(LifecycleStatus {
            selected: held
                .and_then(|group| group.decision.as_ref())
                .map(|decision| (&decision.action, &decision.reference)),
            pending_archive: held
                .and_then(|group| group.pending_archive.as_ref())
                .map(|decision| &decision.reference),
        })
    }

    /// Reads the detached genesis for an owner preparing lifecycle evidence.
    /// A selected or pending proof can supply it without a live replica.
    pub fn lifecycle_genesis(&self, channel: &ChannelId) -> Result<airc_proto::Genesis> {
        self.lifecycle_status(channel)?;
        if let Some(genesis) = self
            .channels
            .get(channel)
            .and_then(Channel::lifecycle_genesis_evidence)
        {
            return Ok(genesis.clone());
        }
        let proof = self
            .lifecycle_proof(channel)
            .or_else(|| self.pending_lifecycle_archive(channel))
            .ok_or(crate::Error::NotSynced)?;
        Ok(LifecycleProof::from_bytes(proof, channel, &self.registry)?
            .evidence()
            .genesis
            .clone())
    }

    fn lifecycle_action(&self, channel: &ChannelId) -> Option<&LifecycleAction> {
        Some(&self.lifecycle.group(channel)?.decision.as_ref()?.action)
    }

    /// The selected proof in a format suitable for authenticated replies.
    /// Its bytes are shared with the receipt. Superseding it revokes the
    /// transfer permit, including for a stream already in progress.
    pub fn lifecycle_reply(
        &self,
        channel: &ChannelId,
    ) -> Option<(LifecycleProofRef, Arc<Vec<u8>>, airc_net::DatagramPermit)> {
        let selected = self.exchangeable_lifecycle(channel)?;
        Some((
            selected.reference.clone(),
            Arc::clone(&selected.bytes),
            selected.permit.clone(),
        ))
    }

    /// Revokes replies in flight before the driver commits a replacement.
    /// If the write fails, the still-selected proof can be sent again.
    pub fn invalidate_lifecycle_reply(&mut self, channel: &ChannelId) {
        if let Some(selected) = self
            .lifecycle
            .0
            .get_mut(channel)
            .and_then(|group| group.decision.as_mut())
        {
            selected.permit.revoke();
            selected.permit = airc_net::DatagramPermit::default();
        }
    }

    pub(in crate::node) fn offered_lifecycle_proof(
        &self,
        channel: &ChannelId,
    ) -> Option<(&LifecycleProofRef, &[u8])> {
        let selected = self.exchangeable_lifecycle(channel)?;
        Some((&selected.reference, &selected.bytes))
    }

    fn exchangeable_lifecycle(&self, channel: &ChannelId) -> Option<&Decision> {
        let selected = self.lifecycle.group(channel)?.decision.as_ref()?;
        selected.action.permits_peer_exchange().then_some(selected)
    }

    pub(in crate::node) fn knows_lifecycle_proof(&self, reference: &LifecycleProofRef) -> bool {
        self.lifecycle
            .group(&reference.channel)
            .is_some_and(|group| {
                group
                    .decision
                    .iter()
                    .chain(&group.pending_archive)
                    .any(|decision| {
                        decision.action.permits_peer_exchange() && &decision.reference == reference
                    })
            })
    }

    /// Groups with a durable deletion receipt, including purged groups.
    pub fn deleted_channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.lifecycle.deleted_channels()
    }

    /// Groups with a selected archive or deletion.
    pub fn closed_channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.lifecycle.closed_channels()
    }

    /// Revision of the local archive view, for discarding staged transfers
    /// after the chosen boundary or known authority changes.
    pub fn archive_revision(&self, channel: &ChannelId) -> Option<u64> {
        self.channels.get(channel)?.archive_revision()
    }

    /// Checks whether a selected lifecycle receipt forbids new channel writes.
    pub fn require_lifecycle_writable(&self, channel: &ChannelId) -> Result<()> {
        match self.lifecycle_action(channel) {
            Some(
                LifecycleAction::Archive { .. }
                | LifecycleAction::ArchiveWithStructuralRanges { .. },
            ) => Err(crate::Error::ArchivedChannel),
            Some(LifecycleAction::Delete) => Err(crate::Error::DeletedChannel),
            None => Ok(()),
        }
    }

    /// Checks whether a selected deletion permanently retires the channel.
    pub fn require_not_deleted(&self, channel: &ChannelId) -> Result<()> {
        if self.lifecycle_action(channel) == Some(&LifecycleAction::Delete) {
            return Err(crate::Error::DeletedChannel);
        }
        Ok(())
    }

    pub(in crate::node) fn lifecycle_open_channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.channels
            .keys()
            .filter(|channel| self.lifecycle_action(channel).is_none())
    }

    /// Prepares a receipt for a tracked group. A valid but disputed proof
    /// may supply conflict evidence. The driver appends the record and
    /// calls [Node::restore] to install it after commit.
    pub fn prepare_lifecycle_receipt(
        &mut self,
        expected: &ChannelId,
        bytes: &[u8],
    ) -> Result<PreparedLifecycleReceipt> {
        self.require_lifecycle_group(expected)?;
        self.prepare_group_lifecycle_receipt(expected, bytes)
    }

    /// Prepares a receipt from the authenticated issuer of a local pending
    /// invitation without starting a replica. The proof needs owner authority.
    pub fn prepare_invitation_lifecycle_receipt(
        &mut self,
        expected: &ChannelId,
        bytes: &[u8],
    ) -> Result<PreparedLifecycleReceipt> {
        if expected.is_direct() || self.mailbox {
            return Err(crate::Error::UnknownChannel);
        }
        if !LifecycleProof::permits_peer_exchange(bytes, &self.registry)? {
            return Err(ProtocolError::Invalid(
                "an invitation requires a portable lifecycle proof",
            )
            .into());
        }
        self.prepare_group_lifecycle_receipt(expected, bytes)
    }

    fn prepare_group_lifecycle_receipt(
        &mut self,
        expected: &ChannelId,
        bytes: &[u8],
    ) -> Result<PreparedLifecycleReceipt> {
        if self
            .lifecycle_proof(expected)
            .is_some_and(|known| known == bytes)
        {
            return Ok(PreparedLifecycleReceipt {
                record: None,
                authority: Ok(()),
                waiting_for_history: false,
                changes_history: false,
            });
        }
        let proof = LifecycleProof::from_bytes(bytes, expected, &self.registry)?;
        let previously_pending = self
            .pending_lifecycle_archive(expected)
            .is_some_and(|pending| pending == bytes);
        let mut authority = self.check_lifecycle_receipt(expected, &proof);
        let admitted = authority.is_ok();
        let learnable = if admitted {
            Default::default()
        } else {
            self.learnable_lifecycle_seats(expected, &proof)
        };
        let archive_check = if admitted {
            proof
                .evidence()
                .boundary
                .as_ref()
                .map_or(Ok(()), |boundary| {
                    match self.verify_archive_boundary(proof.statement(), boundary) {
                        Err(crate::Error::UnknownChannel) => Err(crate::Error::NotSynced),
                        result => result,
                    }
                })
        } else {
            Ok(())
        };
        let missing_history = archive_check == Err(crate::Error::NotSynced);
        let contradicted = archive_check.is_err() && !missing_history;
        if !missing_history {
            authority = authority.and(archive_check);
        }
        let group = self.lifecycle.group(expected);
        let digest = proof.statement().commitment(&self.registry)?;
        let choose = authority.is_ok()
            && !missing_history
            && group
                .and_then(|group| group.decision.as_ref())
                .is_none_or(|decision| {
                    decision.replaced_by(proof.statement().action(), proof.approvals(), &digest)
                });
        let changes_history = choose
            && group
                .and_then(|group| group.decision.as_ref())
                .is_none_or(|old| old.digest != digest);
        let pending = admitted
            && missing_history
            && group.is_none_or(|group| {
                group.wants_pending(proof.statement().action(), &digest, proof.approvals())
            });
        let scoped = group.map(|group| &group.owners);
        let owner_history = match proof.creating_owner_history() {
            Some(history)
                if scoped.is_none_or(|contacts| !contacts.knows_lifecycle_path(history))
                    && (self
                        .contacts
                        .lifecycle_owner_history(scoped, proof.creating_owner(), Some(history))
                        .is_ok()
                        || self.contacts.new_lifecycle_conflict(
                            scoped,
                            proof.creating_owner(),
                            history,
                        )) =>
            {
                proof
                    .evidence()
                    .owner_history
                    .iter()
                    .map(OwnerRecord::to_bytes)
                    .collect::<airc_proto::Result<_>>()?
            }
            _ => Vec::new(),
        };
        let mut transfers = Vec::new();
        for transfer in &proof.evidence().seat_transfers {
            let digest = transfer.commitment(&self.registry)?;
            let learn = admitted || learnable.contains(&transfer.statement().seat);
            if group.map_or(learn, |group| group.seats.wants(transfer, &digest, learn)) {
                transfers.push(transfer.to_bytes()?);
            }
        }
        let contradicted_pending = contradicted
            && group
                .and_then(|group| group.pending_archive.as_ref())
                .is_some_and(|pending| pending.digest == digest);
        let discard_pending_archive =
            (contradicted_pending || (previously_pending && authority.is_err())).then_some(digest);
        let record = (choose
            || pending
            || discard_pending_archive.is_some()
            || !owner_history.is_empty()
            || !transfers.is_empty())
        .then(|| Stored::LifecycleReceipt {
            channel: expected.clone(),
            proof: choose.then(|| bytes.to_vec()),
            pending_archive: pending.then(|| bytes.to_vec()),
            discard_pending_archive,
            owner_history,
            transfers,
        });
        Ok(PreparedLifecycleReceipt {
            record,
            authority,
            waiting_for_history: missing_history,
            changes_history,
        })
    }

    /// Canonical proof selected by the durable receipts for this group.
    /// Deletion takes precedence. Among archives the lowest statement
    /// commitment wins. Renewed authority can replace a proof of the
    /// same statement.
    pub fn lifecycle_proof(&self, channel: &ChannelId) -> Option<&[u8]> {
        self.lifecycle
            .group(channel)?
            .decision
            .as_ref()
            .map(|decision| decision.bytes.as_slice())
    }

    /// The lowest authority-verified archive awaiting history. A staged
    /// proof must still pass current authority checks at selection.
    pub fn pending_lifecycle_archive(&self, channel: &ChannelId) -> Option<&[u8]> {
        self.lifecycle
            .group(channel)?
            .pending_archive
            .as_ref()
            .map(|archive| archive.bytes.as_slice())
    }

    pub(in crate::node) fn restore_lifecycle_receipt(
        &mut self,
        channel: ChannelId,
        proof: Option<Vec<u8>>,
        pending_archive: Option<Vec<u8>>,
        discard_pending_archive: Option<Digest>,
        owner_history: Vec<Vec<u8>>,
        transfers: Vec<Vec<u8>>,
    ) -> Result<()> {
        if channel.is_direct() {
            return Err(
                ProtocolError::Invalid("channel lifecycle decisions require a group").into(),
            );
        }
        let decision = decode_decision(&channel, proof, &self.registry)?;
        let pending = decode_pending(&channel, pending_archive, &self.registry)?;
        let owner = decode_owner(&owner_history, &self.registry)?;
        let movements = decode_transfers(&channel, transfers, &self.registry)?;
        let was_live = self.require_not_deleted(&channel).is_ok();
        let group = self.lifecycle.0.entry(channel.clone()).or_default();
        if discard_pending_archive.as_ref().is_some_and(|discard| {
            group
                .pending_archive
                .as_ref()
                .is_some_and(|archive| &archive.digest == discard)
        }) {
            group.pending_archive = None;
        }
        group.install(decision, pending);
        if let Some(owner) = owner {
            group.owners.remember_lifecycle_path(owner, owner_history);
        }
        for movement in movements {
            group.seats.insert(movement);
        }
        let history = group
            .decision
            .as_ref()
            .and_then(|decision| decision.boundary.clone());
        let waiting = group
            .pending_archive
            .as_ref()
            .and_then(|decision| decision.boundary.clone());
        if was_live && self.require_not_deleted(&channel).is_err() {
            self.retire_channel(&channel);
            // An unopened group has no rows to erase. Its empty retirement
            // still checkpoints the tombstone and marks recovery as complete.
            self.retired_channels
                .entry(channel.clone())
                .or_insert_with(|| Channel::group(channel));
        } else if let Some(replica) = self.channels.get_mut(&channel) {
            let pending = waiting.is_some();
            replica.set_pending_archive(waiting);
            if let Some(history) = history
                && replica.apply_archive(history)
            {
                replica.restore_keys(&self.kem_secrets, &self.registry);
                replica.refresh_dirty(&self.kem_secrets, &self.registry);
                self.invalidate_archive_streams(&channel);
            }
            if pending {
                self.recheck_archive_after_history(&channel);
            }
        }
        Ok(())
    }

    pub(in crate::node) fn invalidate_archive_streams(&mut self, channel: &ChannelId) {
        self.invalidate_outbound();
        self.history.retain(|(id, _), _| id != channel);
        self.discard_archive_imports(channel);
        self.readable_streams
            .retain(|stream| &stream.channel != channel);
        self.addressing_pending.insert(channel.clone());
        self.invalidated_streams.insert(channel.clone());
    }

    /// Removes access to a tombstoned group while the journal and managed
    /// files await purge. Authority checks can still consult signed evidence.
    pub(in crate::node) fn retire_channel(&mut self, channel: &ChannelId) {
        self.invalidate_outbound();
        if let Some(mut replica) = self.channels.remove(channel) {
            replica.discard_opened_history();
            self.retired_channels.insert(channel.clone(), replica);
        }
        self.cursors.retain(|(_, id, _), _| id != channel);
        self.renewing.retain(|(_, id, _)| id != channel);
        self.subscriptions.remove(channel);
        self.retention_retries.retain(|(id, _), _| id != channel);
        self.history.retain(|(id, _), _| id != channel);
        self.discard_archive_imports(channel);
        self.discard_channel_notices(channel);
        self.cutover_pulls.discard_source(channel);
        self.key_recovery.discard_channel(channel);
        self.hold_claims.retain(|(_, id), _| id != channel);
        self.buckets.retain(|(id, _), _| id != channel);
        self.readable_streams
            .retain(|stream| &stream.channel != channel);
        self.addressing_pending.remove(channel);
        self.invalidated_streams.insert(channel.clone());
        self.joins.retain(|(_, join)| &join.channel != channel);
        for interest in self.peer_interest.values_mut() {
            interest.remove(channel);
        }
    }
}
