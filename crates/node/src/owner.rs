//! Resolve independently verified paths from a pinned owner enrollment.

use airc_proto::owner::{OwnerId, VerifiedOwnerHistory};

/// Why the verified paths cannot establish active keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerConflict {
    /// Operational signers approved competing successors in the active epoch.
    Rotation,
    /// Independent signers approved competing successors at one position.
    Recovery,
}

/// Current keys available to the owner, considering all supplied evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerResolution<'a> {
    /// No verified path supplies this enrollment.
    Unknown,
    /// Every surviving path is compatible with these latest verified keys.
    Active(&'a VerifiedOwnerHistory),
    /// The evidence conflicts. Old and new keys are unavailable for new uses.
    Disputed(OwnerConflict),
}

/// Resolves verified paths for `pin`, independent of delivery order. Include
/// the previously accepted history and all unresolved evidence to prevent
/// rollback. Histories of other owners are ignored.
pub fn resolve_owner<'a>(
    pin: &OwnerId,
    histories: &'a [VerifiedOwnerHistory],
) -> OwnerResolution<'a> {
    resolve_histories(histories.iter().filter(|history| history.owner() == pin))
}

pub(crate) fn resolve_histories<'a>(
    histories: impl Iterator<Item = &'a VerifiedOwnerHistory> + Clone,
) -> OwnerResolution<'a> {
    let Some(latest) = histories
        .clone()
        .max_by_key(|history| (history.authority().len(), history.records().len()))
    else {
        return OwnerResolution::Unknown;
    };
    let mut rotation_conflict = false;
    for history in histories {
        if !latest.authority().starts_with(history.authority()) {
            return OwnerResolution::Disputed(OwnerConflict::Recovery);
        }
        if latest.authority() == history.authority()
            && !latest.records().starts_with(history.records())
        {
            rotation_conflict = true;
        }
    }
    if rotation_conflict {
        OwnerResolution::Disputed(OwnerConflict::Rotation)
    } else {
        OwnerResolution::Active(latest)
    }
}
