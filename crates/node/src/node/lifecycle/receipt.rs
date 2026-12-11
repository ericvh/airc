//! Compare a portable lifecycle proof with authority evidence known at receipt.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::lifecycle::{
    LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead, LifecycleProof,
    SeatTransferStatement,
};
use airc_proto::owner::VerifiedOwnerHistory;
use airc_proto::{ChannelId, Error as ProtocolError, Signable};

use super::{Error, Node, Rotations, check_terminal_seat, owner_history_authority};
use crate::channel::Channel;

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
        if !self.mailbox_tracks(expected) {
            return Err(Error::UnknownChannel);
        }
        let group = self
            .channels
            .get_mut(expected)
            .ok_or(Error::UnknownChannel)?;
        let proof = LifecycleProof::from_bytes(bytes, expected, &self.registry)?;
        let owner = proof.creating_owner();
        let history = self
            .contacts
            .lifecycle_owner_history(owner, proof.creating_owner_history())?;
        let (creating_owner, observers) = proof
            .approvals()
            .split_first()
            .expect("proof has owner approval");
        let rotations = group.permanent_rotations();
        let seats = SeatEvidence::new(group, &rotations, &proof, &self.registry);

        let creator = &proof.evidence().genesis.creator;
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
        if proof.approvals().iter().any(|approval| {
            !self
                .contacts
                .accepts_lifecycle_signer(approval.signer(), history)
        }) {
            return Err(Error::UnavailableSigner);
        }
        Ok(proof)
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

struct SeatEvidence<'a> {
    group: &'a Channel,
    registry: &'a Registry,
    held: &'a Rotations,
    held_successors: BTreeSet<&'a PublicKey>,
    supplied: BTreeMap<&'a PublicKey, &'a SeatTransferStatement>,
}

impl<'a> SeatEvidence<'a> {
    fn new(
        group: &'a Channel,
        held: &'a Rotations,
        proof: &'a LifecycleProof,
        registry: &'a Registry,
    ) -> Self {
        Self {
            group,
            registry,
            held,
            held_successors: held.values().map(|(successor, _)| successor).collect(),
            supplied: proof
                .evidence()
                .seat_transfers
                .iter()
                .map(|transfer| {
                    let statement = transfer.statement();
                    (&statement.former, statement)
                })
                .collect(),
        }
    }

    /// Follows matching held and supplied moves. The creator can also use
    /// a held move with continuity established by the verified owner path.
    fn tip(&self, original: &'a PublicKey, by_owner_history: bool) -> crate::Result<&'a PublicKey> {
        let mut current = original;
        loop {
            let supplied = self.supplied.get(current);
            if supplied.is_some_and(|transfer| &transfer.seat != original) {
                return Err(rotation_mismatch());
            }
            match (self.held.get(current), supplied) {
                (Some((successor, id)), Some(transfer)) => {
                    if successor != &transfer.successor || id != &transfer.rotation {
                        return Err(rotation_mismatch());
                    }
                    current = successor;
                }
                (Some((successor, _)), None) if by_owner_history => current = successor,
                (Some(_), None) => return Err(Error::UnavailableSigner),
                (None, Some(transfer)) => {
                    if self.group.entry(&transfer.rotation).is_some()
                        || self.held_successors.contains(&transfer.successor)
                    {
                        return Err(rotation_mismatch());
                    }
                    if self.group.fork(current).is_some() {
                        return Err(Error::NotSynced);
                    }
                    current = &transfer.successor;
                }
                (None, None) => {
                    check_terminal_seat(self.group, current, self.registry)?;
                    return Ok(current);
                }
            }
        }
    }
}

fn rotation_mismatch() -> Error {
    ProtocolError::Invalid("lifecycle evidence does not match the accepted seat rotation").into()
}
