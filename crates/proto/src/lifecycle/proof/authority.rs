//! Verify each endorsement from the immutable genesis along the paths the
//! proof carries. The relying replica determines which paths are current.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Digest, PublicKey, Registry};

use super::LifecycleEvidence;
use crate::encoding::check_max;
use crate::lifecycle::{
    LifecycleAction, LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead,
    LifecycleSeatTransfer, LifecycleStatement,
};
use crate::owner::{OwnerRecord, VerifiedOwnerHistory};
use crate::{Error, Result, Signable, limits};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Verified {
    pub(super) approvals: Vec<LifecycleApproval>,
    pub(super) owner_history: Option<VerifiedOwnerHistory>,
}

pub(super) fn verify(
    statement: &LifecycleStatement,
    evidence: &mut LifecycleEvidence,
    owner: &PublicKey,
    canonical: bool,
    registry: &Registry,
) -> Result<Verified> {
    if evidence.approvals.len() != 1 + required_observers(statement, evidence).len() {
        return Err(Error::Invalid(
            "lifecycle proof needs every required approval",
        ));
    }
    let Expected {
        mut seats,
        owner_history,
    } = resolve(statement, evidence, owner, canonical, registry)?;
    let mut approvals = Vec::with_capacity(evidence.approvals.len());
    for signed in std::mem::take(&mut evidence.approvals) {
        let approval = statement.check_approval(&signed, registry)?;
        let (signer, head) = seats.remove(approval.approver()).ok_or(Error::Invalid(
            "lifecycle approval names an unrequired or already approved authority",
        ))?;
        if approval.signer() != &signer || approval.head() != &head {
            return Err(Error::Invalid(
                "lifecycle approval does not match its authority path",
            ));
        }
        approvals.push((approval, signed));
    }
    if canonical {
        if !approvals.is_sorted_by(|left, right| left.0.approver() < right.0.approver()) {
            return Err(Error::NonCanonical);
        }
    } else {
        approvals.sort_unstable_by(|left, right| left.0.approver().cmp(right.0.approver()));
    }
    let (approvals, signatures) = approvals.into_iter().unzip();
    evidence.approvals = signatures;
    Ok(Verified {
        approvals,
        owner_history,
    })
}

pub(super) struct Expected {
    pub(super) seats: BTreeMap<LifecycleApprover, (PublicKey, LifecycleAuthorityHead)>,
    pub(super) owner_history: Option<VerifiedOwnerHistory>,
}

fn required_observers<'a>(
    statement: &LifecycleStatement,
    evidence: &'a LifecycleEvidence,
) -> &'a [crate::Observer] {
    if statement.action() == &LifecycleAction::Delete {
        evidence.genesis.observers.as_slice()
    } else {
        &[]
    }
}

pub(super) fn resolve(
    statement: &LifecycleStatement,
    evidence: &mut LifecycleEvidence,
    owner: &PublicKey,
    canonical: bool,
    registry: &Registry,
) -> Result<Expected> {
    check_max(
        "lifecycle seat transfers",
        limits::MAX_LIFECYCLE_SEAT_TRANSFERS,
        evidence.seat_transfers.len(),
    )?;
    check_max(
        "lifecycle owner history records",
        limits::MAX_OWNER_TRANSFER_RECORDS,
        evidence.owner_history.len(),
    )?;
    if !canonical {
        evidence.seat_transfers.sort_unstable_by(transfer_position);
    }
    if !evidence
        .seat_transfers
        .is_sorted_by(|left, right| transfer_position(left, right).is_lt())
    {
        return Err(Error::Invalid(
            "lifecycle seat transfers conflict or are out of order",
        ));
    }

    let mut pending = BTreeMap::new();
    for transfer in &evidence.seat_transfers {
        let position = transfer.statement();
        if &position.channel != statement.channel() {
            return Err(Error::Invalid(
                "lifecycle seat transfer names another group",
            ));
        }
        pending.insert((&position.seat, position.previous.clone()), transfer);
    }
    let mut seats = BTreeMap::new();
    let creator = &evidence.genesis.creator;
    let mut paths = SeatPaths {
        pending,
        used_keys: std::iter::once(creator)
            .chain(
                evidence
                    .genesis
                    .observers
                    .iter()
                    .map(|observer| &observer.identity),
            )
            .collect(),
        used_rotations: BTreeSet::new(),
    };
    let mut creating_owner = (owner.clone(), LifecycleAuthorityHead::Genesis);
    if creator == owner {
        creating_owner = paths.follow(creator, registry)?;
    }
    let owner_history = owner_path(owner, &evidence.owner_history, registry)?;
    if let Some(history) = &owner_history {
        let active = &history.keys().signing;
        let seat_key = &creating_owner.0;
        if seat_key == owner || history.signing_keys().any(|key| key == seat_key) {
            creating_owner = (
                active.clone(),
                LifecycleAuthorityHead::OwnerHistory(
                    history.records().last().expect("enrollment").clone(),
                ),
            );
        } else if active != owner {
            return Err(Error::Invalid("lifecycle creator authority is disputed"));
        }
    }
    seats.insert(LifecycleApprover::CreatingOwner, creating_owner);
    for observer in required_observers(statement, evidence) {
        seats.insert(
            LifecycleApprover::Observer(observer.identity.clone()),
            paths.follow(&observer.identity, registry)?,
        );
    }
    if !paths.pending.is_empty() {
        return Err(Error::Invalid(
            "lifecycle proof has unrelated seat transfers",
        ));
    }

    Ok(Expected {
        seats,
        owner_history,
    })
}

fn transfer_position(left: &LifecycleSeatTransfer, right: &LifecycleSeatTransfer) -> Ordering {
    let left = left.statement();
    let right = right.statement();
    (&left.seat, &left.previous).cmp(&(&right.seat, &right.previous))
}

struct SeatPaths<'a> {
    pending: BTreeMap<(&'a PublicKey, Option<Digest>), &'a LifecycleSeatTransfer>,
    used_keys: BTreeSet<&'a PublicKey>,
    used_rotations: BTreeSet<&'a crate::MsgId>,
}

impl<'a> SeatPaths<'a> {
    fn follow(
        &mut self,
        seat: &'a PublicKey,
        registry: &Registry,
    ) -> Result<(PublicKey, LifecycleAuthorityHead)> {
        let mut current = seat;
        let mut head = None;
        while let Some(transfer) = self.pending.remove(&(seat, head.clone())) {
            let next = transfer.statement();
            if &next.former != current
                || !self.used_keys.insert(&next.successor)
                || !self.used_rotations.insert(&next.rotation)
            {
                return Err(Error::Invalid(
                    "lifecycle seat transfers do not form fresh paths",
                ));
            }
            current = &next.successor;
            head = Some(transfer.commitment(registry)?);
        }
        Ok((
            current.clone(),
            head.map_or(
                LifecycleAuthorityHead::Genesis,
                LifecycleAuthorityHead::SeatTransfer,
            ),
        ))
    }
}

fn owner_path(
    owner: &PublicKey,
    records: &[OwnerRecord],
    registry: &Registry,
) -> Result<Option<VerifiedOwnerHistory>> {
    let Some(enrollment) = records.first() else {
        return Ok(None);
    };
    let pin = enrollment.change()?.enrollment_id(registry)?;
    let history = VerifiedOwnerHistory::verify(&pin, records, registry)?;
    if !history.signing_keys().any(|key| key == owner) {
        return Err(Error::Invalid(
            "lifecycle owner history omits the genesis owner",
        ));
    }
    Ok(Some(history))
}
