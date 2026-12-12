//! Compare a portable lifecycle proof with authority evidence known at receipt.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Digest, PublicKey, Registry, SecretKey};
use airc_proto::lifecycle::{
    LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead, LifecycleDraft,
    LifecycleEvidence, LifecycleProof, LifecycleSeatTransfer, SeatTransferStatement,
};
use airc_proto::owner::VerifiedOwnerHistory;
use airc_proto::{ChannelId, Error as ProtocolError, Signable, Signed};

use super::durable::{Learned, LearnedSeats};
use super::purge::PurgedGroup;
use super::{Error, Node, Rotations, check_terminal_seat, owner_history_authority};
use crate::channel::Channel;
use crate::node::contacts::Contacts;

impl Node {
    /// Verifies a portable proof for a tracked group against the latest
    /// authority evidence held here. This can run before genesis or history
    /// backfill. An archive's ancestry and a decision's durable application
    /// have their own verification and journal requirements.
    pub fn verify_lifecycle_proof_authority(
        &mut self,
        expected: &ChannelId,
        bytes: &[u8],
    ) -> crate::Result<LifecycleProof> {
        self.require_lifecycle_group(expected)?;
        let proof = LifecycleProof::from_bytes(bytes, expected, &self.registry)?;
        self.check_lifecycle_receipt(expected, &proof)?;
        Ok(proof)
    }

    pub(super) fn require_lifecycle_group(&self, expected: &ChannelId) -> crate::Result<()> {
        if !self.mailbox_tracks(expected)
            || !(self.channels.contains_key(expected)
                || self.retired_channels.contains_key(expected)
                || self.purged_groups.contains_key(expected)
                || self.lifecycle.has_receipt(expected))
        {
            return Err(Error::UnknownChannel);
        }
        Ok(())
    }

    /// Seat paths that stand on their own when another approval fails.
    pub(super) fn learnable_lifecycle_seats(
        &mut self,
        expected: &ChannelId,
        proof: &LifecycleProof,
    ) -> BTreeSet<PublicKey> {
        let (group, held) = seat_history(
            self.channels
                .get_mut(expected)
                .or_else(|| self.retired_channels.get_mut(expected)),
            self.purged_groups.get(expected),
        );
        let received = self.lifecycle.group(expected);
        let learned = received.map(|group| &group.seats);
        let scoped = received.map(|group| &group.owners);
        let owner = proof.creating_owner();
        let history = self
            .contacts
            .lifecycle_owner_history(scoped, owner, proof.creating_owner_history())
            .or_else(|_| self.contacts.lifecycle_owner_history(scoped, owner, None))
            .ok()
            .flatten();
        let signers = SignerEvidence::new(
            &self.contacts,
            scoped,
            &proof.evidence().genesis.creator,
            owner,
            history,
        );
        let seats = SeatEvidence::new(
            group,
            &held,
            &proof.evidence().seat_transfers,
            &self.registry,
            learned,
            signers,
        );
        let originals: BTreeSet<_> = proof
            .evidence()
            .seat_transfers
            .iter()
            .map(|transfer| &transfer.statement().seat)
            .collect();
        originals
            .into_iter()
            .filter(|seat| seats.tip(seat, true).is_ok())
            .cloned()
            .collect()
    }

    pub(super) fn check_lifecycle_receipt(
        &mut self,
        expected: &ChannelId,
        proof: &LifecycleProof,
    ) -> crate::Result<()> {
        self.check_lifecycle_authorities(
            expected,
            proof.evidence(),
            proof.creating_owner(),
            proof.creating_owner_history(),
            proof.approvals(),
        )
    }

    /// Endorses the exact draft as one required authority, after checking
    /// held owner and seat evidence and this group's signing hold. An
    /// offline signer can approve a detached boundary supplied by a replica.
    pub fn approve_lifecycle_draft(
        &mut self,
        draft: &LifecycleDraft,
        observer: Option<&PublicKey>,
        secret: &SecretKey,
    ) -> crate::Result<Signed<LifecycleApproval>> {
        let statement = draft.statement();
        let channel = statement.channel();
        let signer = self.registry.get(secret.suite)?.sig_public(secret)?;
        let mut claims = draft
            .authorities()
            .iter()
            .filter(|approval| approval.signer() == &signer);
        let claim = if let Some(observer) = observer {
            claims.find(|approval| matches!(approval.approver(), LifecycleApprover::Observer(original) if original == observer))
        } else {
            // The creating owner's approval sorts before observer seats.
            claims.next()
        }.ok_or(Error::UnavailableSigner)?;
        self.check_signing_hold(&signer, channel)?;
        self.check_lifecycle_authorities(
            channel,
            draft.evidence(),
            draft.creating_owner(),
            draft.creating_owner_history(),
            draft.authorities(),
        )?;
        if let Some(boundary) = &draft.evidence().boundary {
            self.require_not_deleted(channel)?;
            if self.channels.contains_key(channel) {
                self.verify_archive_boundary(statement, boundary)?;
            }
        }
        Ok(Signed::seal(claim, secret, &self.registry)?)
    }

    fn check_lifecycle_authorities(
        &mut self,
        expected: &ChannelId,
        evidence: &LifecycleEvidence,
        owner: &PublicKey,
        supplied_history: Option<&VerifiedOwnerHistory>,
        approvals: &[LifecycleApproval],
    ) -> crate::Result<()> {
        let (group, rotations) = seat_history(
            self.channels
                .get_mut(expected)
                .or_else(|| self.retired_channels.get_mut(expected)),
            self.purged_groups.get(expected),
        );
        let received = self.lifecycle.group(expected);
        let scoped = received.map(|group| &group.owners);
        let history = self
            .contacts
            .lifecycle_owner_history(scoped, owner, supplied_history)?;
        let (creating_owner, observers) = approvals.split_first().expect("expected owner approval");
        let creator = &evidence.genesis.creator;
        let signers = SignerEvidence::new(&self.contacts, scoped, creator, owner, history);
        let seats = SeatEvidence::new(
            group,
            &rotations,
            &evidence.seat_transfers,
            &self.registry,
            received.map(|group| &group.seats),
            signers,
        );
        let creator_tip = if creator == owner {
            let by_owner_history = matches!(
                creating_owner.head(),
                LifecycleAuthorityHead::OwnerHistory(_)
            );
            seats.tip(creator, by_owner_history)?
        } else {
            owner
        };
        check_creating_owner(creating_owner, owner, creator_tip, history)?;
        for approval in observers {
            let LifecycleApprover::Observer(original) = approval.approver() else {
                unreachable!("proof approvals name distinct seats");
            };
            if seats.tip(original, false)? != approval.signer() {
                return Err(Error::UnavailableSigner);
            }
        }
        if approvals
            .iter()
            .any(|approval| !signers.accepts(approval.signer()))
        {
            return Err(Error::UnavailableSigner);
        }
        Ok(())
    }
}

fn check_creating_owner(
    approval: &LifecycleApproval,
    owner: &PublicKey,
    creator_tip: &PublicKey,
    history: Option<&VerifiedOwnerHistory>,
) -> crate::Result<()> {
    if let Some((active, tip)) = owner_history_authority(owner, creator_tip, history)? {
        if approval.signer() == active
            && matches!(approval.head(), LifecycleAuthorityHead::OwnerHistory(head) if head == tip)
        {
            return Ok(());
        }
        return Err(Error::UnavailableSigner);
    }
    if approval.signer() != creator_tip {
        return Err(Error::UnavailableSigner);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct SignerEvidence<'a> {
    contacts: &'a Contacts,
    scoped: Option<&'a Contacts>,
    history: Option<&'a VerifiedOwnerHistory>,
    self_owned_creator: Option<&'a PublicKey>,
}

impl<'a> SignerEvidence<'a> {
    fn new(
        contacts: &'a Contacts,
        scoped: Option<&'a Contacts>,
        creator: &'a PublicKey,
        owner: &PublicKey,
        history: Option<&'a VerifiedOwnerHistory>,
    ) -> Self {
        Self {
            contacts,
            scoped,
            history,
            self_owned_creator: (creator == owner).then_some(creator),
        }
    }

    fn accepts(self, signer: &PublicKey) -> bool {
        self.contacts.accepts_lifecycle_signer(signer, self.history)
            && self
                .scoped
                .is_none_or(|contacts| contacts.accepts_lifecycle_signer(signer, self.history))
    }

    fn trusts_move(self, transfer: &SeatTransferStatement) -> bool {
        self.accepts(&transfer.former)
            || (self.self_owned_creator == Some(&transfer.seat)
                && self.history.is_some_and(|history| {
                    history.signing_keys().any(|key| key == &transfer.former)
                        && history.signing_keys().any(|key| key == &transfer.successor)
                }))
    }
}

enum SeatHistory<'a> {
    Replica(&'a Channel),
    Purged(&'a PurgedGroup),
    Untracked,
}

fn seat_history<'a>(
    replica: Option<&'a mut Channel>,
    purged: Option<&'a PurgedGroup>,
) -> (SeatHistory<'a>, Rotations) {
    if let Some(replica) = replica {
        let rotations = replica.permanent_rotations();
        (SeatHistory::Replica(replica), rotations)
    } else if let Some(purged) = purged {
        (SeatHistory::Purged(purged), purged.rotations.clone())
    } else {
        (SeatHistory::Untracked, Rotations::default())
    }
}

struct SeatEvidence<'a> {
    group: SeatHistory<'a>,
    registry: &'a Registry,
    held: &'a Rotations,
    held_successors: BTreeSet<&'a PublicKey>,
    supplied: BTreeMap<&'a PublicKey, &'a LifecycleSeatTransfer>,
    learned: Option<&'a LearnedSeats>,
    signers: SignerEvidence<'a>,
}

impl<'a> SeatEvidence<'a> {
    fn new(
        group: SeatHistory<'a>,
        held: &'a Rotations,
        transfers: &'a [LifecycleSeatTransfer],
        registry: &'a Registry,
        learned: Option<&'a LearnedSeats>,
        signers: SignerEvidence<'a>,
    ) -> Self {
        Self {
            group,
            registry,
            learned,
            signers,
            held,
            held_successors: held.values().map(|(successor, _)| successor).collect(),
            supplied: transfers
                .iter()
                .map(|transfer| {
                    let statement = transfer.statement();
                    (&statement.former, transfer)
                })
                .collect(),
        }
    }

    /// Follows matching held and supplied moves. The creator can also use
    /// a held move with continuity established by the verified owner path.
    fn tip(&self, original: &'a PublicKey, by_owner_history: bool) -> crate::Result<&'a PublicKey> {
        let mut current = original;
        let mut previous: Option<Digest> = None;
        let mut matching_path = true;
        loop {
            let supplied = self.supplied.get(current).copied();
            if supplied.is_some_and(|transfer| &transfer.statement().seat != original) {
                return Err(rotation_mismatch());
            }
            let known = if matching_path {
                match self
                    .learned
                    .map(|seats| seats.at(original, &previous, current))
                {
                    Some(Learned::Known(known)) => Some(known),
                    Some(Learned::Disputed) => return Err(Error::UnavailableSigner),
                    _ => None,
                }
            } else {
                None
            };
            if let (Some(known), Some(supplied)) = (known, supplied)
                && known.statement() != supplied.statement()
            {
                return Err(Error::UnavailableSigner);
            }
            if let Some(supplied) = supplied
                && known.is_none()
                && self
                    .learned
                    .is_some_and(|learned| !learned.compatible(supplied))
            {
                return Err(rotation_mismatch());
            }
            let transfer = supplied.or(known);
            if let Some(transfer) = transfer {
                previous = Some(transfer.commitment(self.registry)?);
            }
            let supplied = transfer.map(LifecycleSeatTransfer::statement);
            match (self.held.get(current), supplied) {
                (Some((successor, id)), Some(transfer)) => {
                    if successor != &transfer.successor || id != &transfer.rotation {
                        return Err(rotation_mismatch());
                    }
                    current = successor;
                }
                (Some((successor, _)), None) if by_owner_history => {
                    matching_path = false;
                    current = successor;
                }
                (Some(_), None) => return Err(Error::UnavailableSigner),
                (None, Some(transfer)) => {
                    if self.held_successors.contains(&transfer.successor)
                        || matches!(&self.group, SeatHistory::Replica(replica) if replica.entry(&transfer.rotation).is_some())
                    {
                        return Err(rotation_mismatch());
                    }
                    if known.is_none() && !self.signers.trusts_move(transfer) {
                        return Err(Error::UnavailableSigner);
                    }
                    match &self.group {
                        SeatHistory::Replica(replica) => {
                            if replica.fork(current).is_some() {
                                return Err(Error::NotSynced);
                            }
                        }
                        SeatHistory::Purged(purged) => {
                            if purged.forks.contains(current) || known.is_none() {
                                // A purged replica can use recorded continuity.
                                // A new log claim cannot replace removed evidence.
                                return Err(Error::NotSynced);
                            }
                        }
                        SeatHistory::Untracked => {}
                    }
                    current = &transfer.successor;
                }
                (None, None) => {
                    match &self.group {
                        SeatHistory::Replica(replica) => {
                            check_terminal_seat(replica, current, self.registry)?
                        }
                        SeatHistory::Purged(purged) if purged.disputed_seats.contains(current) => {
                            return Err(Error::UnavailableSigner);
                        }
                        SeatHistory::Purged(_) | SeatHistory::Untracked => {}
                    }
                    return Ok(current);
                }
            }
        }
    }
}

fn rotation_mismatch() -> Error {
    ProtocolError::Invalid("lifecycle evidence does not match the accepted seat rotation").into()
}
