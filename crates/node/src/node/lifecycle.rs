//! Verify approvals against the replica's genesis, ACL, and trusted histories.

mod durable;
mod purge;
mod receipt;

pub(super) use durable::{LifecycleReceipts, SavedLifecycle, SavedLifecycleRef, journal_deletions};
pub use durable::{LifecycleStatus, PreparedLifecycleReceipt};
pub(super) use purge::PurgedGroups;

use std::collections::{BTreeMap, btree_map::Entry};

use airc_crypto::{Digest, PublicKey, Registry};
use airc_proto::lifecycle::{
    ArchiveBoundary, LifecycleAction, LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead,
    LifecycleSeatTransfer, LifecycleStatement,
};
use airc_proto::owner::{OwnerRecordId, VerifiedOwnerHistory};
use airc_proto::{ChannelId, Error as ProtocolError, MsgId, Signable, Signed};

use super::contacts::Contacts;
use super::{Error, Node};
use crate::ArchivePreview;
use crate::acl::Op;
use crate::channel::{Channel, MigrationStage};

type Rotations = BTreeMap<PublicKey, (PublicKey, MsgId)>;
type TransferPosition = (PublicKey, Option<Digest>, PublicKey);

struct SeatTransfer<'a> {
    proof: &'a LifecycleSeatTransfer,
    commitment: Digest,
}

/// A position with two different authenticated statements disputes the seat.
/// Only a position reached from the original seat can affect its authority.
struct Transfers<'a>(BTreeMap<TransferPosition, Option<SeatTransfer<'a>>>);

impl<'a> Transfers<'a> {
    fn new(
        statement: &LifecycleStatement,
        proofs: &'a [LifecycleSeatTransfer],
        registry: &Registry,
    ) -> crate::Result<Self> {
        let mut transfers: BTreeMap<_, Option<SeatTransfer<'a>>> = BTreeMap::new();
        for proof in proofs {
            let transfer = proof.statement();
            if &transfer.channel != statement.channel() {
                return Err(
                    ProtocolError::Invalid("lifecycle seat transfer names another group").into(),
                );
            }
            let commitment = proof.commitment(registry)?;
            let position = (
                transfer.seat.clone(),
                transfer.previous.clone(),
                transfer.former.clone(),
            );
            match transfers.entry(position) {
                Entry::Vacant(entry) => {
                    entry.insert(Some(SeatTransfer { proof, commitment }));
                }
                Entry::Occupied(mut entry) => {
                    if entry
                        .get()
                        .as_ref()
                        .is_some_and(|known| known.commitment != commitment)
                    {
                        entry.insert(None);
                    }
                }
            }
        }
        Ok(Self(transfers))
    }

    fn seat(
        &mut self,
        original: &PublicKey,
        rotations: &Rotations,
    ) -> crate::Result<(PublicKey, LifecycleAuthorityHead)> {
        let mut current = original.clone();
        let mut head = None;
        loop {
            let claim = self
                .0
                .remove(&(original.clone(), head.clone(), current.clone()));
            let transfer = match claim {
                Some(Some(transfer)) => Some(transfer),
                Some(None) => return Err(Error::UnavailableSigner),
                None => None,
            };
            let Some((successor, rotation)) = rotations.get(&current) else {
                if transfer.is_some() {
                    return Err(ProtocolError::Invalid(
                        "lifecycle seat rotation is not accepted here",
                    )
                    .into());
                }
                break;
            };
            let transfer = transfer.ok_or(ProtocolError::Invalid(
                "accepted seat rotation needs detached lifecycle evidence",
            ))?;
            let claim = transfer.proof.statement();
            if &claim.successor != successor || &claim.rotation != rotation {
                return Err(ProtocolError::Invalid(
                    "lifecycle evidence does not match the accepted seat rotation",
                )
                .into());
            }
            current = successor.clone();
            head = Some(transfer.commitment);
        }
        Ok((
            current,
            head.map_or(
                LifecycleAuthorityHead::Genesis,
                LifecycleAuthorityHead::SeatTransfer,
            ),
        ))
    }
}

impl Node {
    /// Prepares the exact boundary of the held group history, with known
    /// gaps and held entries a decision at that boundary would exclude.
    pub fn preview_archive(&mut self, channel: &ChannelId) -> crate::Result<ArchivePreview> {
        self.require_not_deleted(channel)?;
        if channel.is_direct() {
            return Err(
                ProtocolError::Invalid("channel lifecycle decisions require a group").into(),
            );
        }
        self.channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?
            .preview_archive(&self.registry)
    }

    /// Checks that the statement commits to an exact, causally closed branch
    /// this replica holds, including its genesis. Retained structural
    /// envelopes suffice. Authority is checked separately.
    pub fn verify_archive_boundary(
        &self,
        statement: &LifecycleStatement,
        boundary: &ArchiveBoundary,
    ) -> crate::Result<()> {
        self.require_not_deleted(statement.channel())?;
        statement.check_archive_boundary(boundary, &self.registry)?;
        self.channels
            .get(statement.channel())
            .ok_or(Error::UnknownChannel)?
            .verify_archive_history(boundary.history(), MigrationStage::Applying)
    }

    /// Diagnoses a set of approvals against the held genesis, contacts, and
    /// accepted ACL rotations. The portable receipt path applies
    /// channel-scoped authority evidence and prepares durable records.
    pub fn verify_lifecycle_approvals(
        &mut self,
        statement: &LifecycleStatement,
        approvals: &[Signed<LifecycleApproval>],
        proofs: &[LifecycleSeatTransfer],
    ) -> crate::Result<()> {
        if statement.channel().is_direct() {
            return Err(
                ProtocolError::Invalid("channel lifecycle decisions require a group").into(),
            );
        }
        let group = self
            .channels
            .get_mut(statement.channel())
            .ok_or(Error::UnknownChannel)?;
        let genesis = group.lifecycle_genesis().ok_or(Error::NotSynced)?;
        let Op::Create {
            owner, observers, ..
        } = &genesis.op
        else {
            unreachable!("genesis lookup returns a creation");
        };
        let owner = owner.clone();
        let creator = genesis.author.clone();
        let observers: Vec<_> = if matches!(statement.action(), LifecycleAction::Delete) {
            observers
                .iter()
                .map(|(identity, _)| identity.clone())
                .collect()
        } else {
            Vec::new()
        };
        if approvals.len() != 1 + observers.len() {
            return Err(ProtocolError::Invalid(
                "lifecycle decision needs the owner and every required observer approval",
            )
            .into());
        }
        let rotations = group.permanent_rotations();
        let mut transfers = Transfers::new(statement, proofs, &self.registry)?;
        let mut creator_tip = &owner;
        if creator == owner {
            while let Some((successor, _)) = rotations.get(creator_tip) {
                creator_tip = successor;
            }
            check_terminal_seat(group, creator_tip, &self.registry)?;
        }
        let mut creator_authority = Some(Self::lifecycle_creator_authority(
            &self.contacts,
            &creator,
            &owner,
            creator_tip,
            &rotations,
            &mut transfers,
        )?);
        let mut seats = BTreeMap::new();
        for observer in observers {
            let (key, head) = transfers.seat(&observer, &rotations)?;
            check_terminal_seat(group, &key, &self.registry)?;
            seats.insert(observer, (key, head));
        }

        for signed in approvals {
            let approval = statement.check_approval(signed, &self.registry)?;
            let (signer, head) = match approval.approver() {
                LifecycleApprover::CreatingOwner => creator_authority.take().ok_or(
                    ProtocolError::Invalid("duplicate creating owner lifecycle approval"),
                )?,
                LifecycleApprover::Observer(seat) => {
                    seats.remove(seat).ok_or(ProtocolError::Invalid(
                        "lifecycle observer approval does not name a required unapproved seat",
                    ))?
                }
            };
            check_approval_authority(&approval, &signer, &head, &self.contacts)?;
        }
        // The count and unique approvals above establish the exact quorum.
        if !transfers.0.is_empty() {
            return Err(
                ProtocolError::Invalid("lifecycle proof has unrelated seat transfers").into(),
            );
        }
        Ok(())
    }

    fn lifecycle_creator_authority(
        contacts: &Contacts,
        creator: &PublicKey,
        owner: &PublicKey,
        creator_tip: &PublicKey,
        rotations: &Rotations,
        transfers: &mut Transfers<'_>,
    ) -> crate::Result<(PublicKey, LifecycleAuthorityHead)> {
        let history =
            contacts.history_for_anchor(owner, "lifecycle anchor has conflicting owner pins")?;
        if let Some((active, tip)) = owner_history_authority(owner, creator_tip, history)? {
            if creator == owner && transfers.0.keys().any(|(seat, _, _)| seat == creator) {
                transfers.seat(creator, rotations)?;
            }
            return Ok((
                active.clone(),
                LifecycleAuthorityHead::OwnerHistory(tip.clone()),
            ));
        }
        if creator == owner {
            transfers.seat(creator, rotations)
        } else {
            // Delegated creators can move their seats within one owner.
            Ok((owner.clone(), LifecycleAuthorityHead::Genesis))
        }
    }
}

fn check_terminal_seat(
    group: &Channel,
    seat: &PublicKey,
    registry: &Registry,
) -> crate::Result<()> {
    if group.has_disputed_seat_rotation(seat, registry) {
        return Err(Error::UnavailableSigner);
    }
    Ok(())
}

fn owner_history_authority<'a>(
    owner: &PublicKey,
    creator_tip: &PublicKey,
    history: Option<&'a VerifiedOwnerHistory>,
) -> crate::Result<Option<(&'a PublicKey, &'a OwnerRecordId)>> {
    let Some(history) = history else {
        return Ok(None);
    };
    let active = &history.keys().signing;
    if history.signing_keys().any(|key| key == creator_tip) {
        let tip = history
            .records()
            .last()
            .expect("verified history has enrollment");
        return Ok(Some((active, tip)));
    }
    // A live original key can transfer this channel's seat while
    // remaining the owner's global key. A different global successor
    // and a scoped successor establish competing claims.
    if active != owner {
        return Err(Error::UnavailableSigner);
    }
    Ok(None)
}

fn check_approval_authority(
    approval: &LifecycleApproval,
    signer: &PublicKey,
    head: &LifecycleAuthorityHead,
    contacts: &Contacts,
) -> crate::Result<()> {
    if approval.signer() != signer
        || approval.head() != head
        || !contacts.accepts_signing_key(signer)
    {
        return Err(Error::UnavailableSigner);
    }
    Ok(())
}
