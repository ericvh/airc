//! Owner key history statements: drafting, endorsing, and submitting them
//! from a state directory, and the view a client shows of a pinned owner.
//!
//! Drafting and endorsing read files only, so they work with or without a
//! running daemon. Submitting offline holds the state directory lock.

use airc_crypto::{PublicKey, Registry};
use airc_node::{Node, OwnerResolution};
use airc_proto::owner::{
    OwnerChange, OwnerEndorsement, OwnerId, OwnerKeys, OwnerRecord, OwnerStatement, RecoveryPolicy,
    VerifiedOwnerHistory,
};

use crate::api;
use crate::owner_contacts::offline_authority;
use crate::state::{Journal, Keys, Paths, io_at};
use crate::text;

fn refused(error: impl std::fmt::Display) -> api::Error {
    api::Error::new("invalid_argument", error.to_string())
}

fn state_error(error: crate::state::Error) -> api::Error {
    api::Error::new(error.code(), error.to_string())
}

/// The node of a state directory's pinned owner histories, read from the
/// journal and `owner-contacts.yaml`.
fn pinned(paths: &Paths) -> Result<Node, api::Error> {
    offline_authority(paths, Registry::default(), |node| {
        Journal::restore_owner_evidence(paths, node)
    })
    .map_err(state_error)
}

/// The active path of `owner`, or of the owner whose active history holds
/// `me` when `owner` is absent.
fn active_path(
    node: &Node,
    owner: Option<&OwnerId>,
    me: &PublicKey,
) -> Result<Vec<OwnerRecord>, api::Error> {
    let owner = match owner {
        Some(owner) => owner.clone(),
        None => node
            .pinned_owners()
            .find(|owner| match node.owner_contact(owner) {
                OwnerResolution::Active(history) => history.keys().signing == *me,
                _ => false,
            })
            .cloned()
            .ok_or_else(|| {
                api::Error::new(
                    "not_found",
                    "this state directory pins no owner whose active key is this identity; \
                     name the owner with --owner",
                )
            })?,
    };
    let OwnerResolution::Active(history) = node.owner_contact(&owner) else {
        return Err(api::Error::new(
            "not_found",
            "this state directory pins no active history of the owner",
        ));
    };
    let tip = history.records().last().expect("enrollment");
    let (_, records) = node
        .owner_paths(&owner)
        .into_iter()
        .find(|(path, _)| path.records().last() == Some(tip))
        .expect("the active history is a retained path");
    records
        .iter()
        .map(|bytes| OwnerRecord::from_bytes(bytes).map_err(refused))
        .collect()
}

fn recovery_policy(signers: Vec<PublicKey>, threshold: u8) -> Result<RecoveryPolicy, api::Error> {
    RecoveryPolicy::new(threshold, signers, &Registry::default()).map_err(refused)
}

/// Drafts the enrollment of this state directory's identity as an owner's
/// operational key, with the recovery policy of `signers` and `threshold`.
pub fn draft_enrollment(
    paths: &Paths,
    signers: Vec<PublicKey>,
    threshold: u8,
) -> Result<OwnerStatement, api::Error> {
    let keys = Keys::public(paths).map_err(state_error)?;
    let keys = OwnerKeys {
        signing: keys.identity,
        encapsulation: keys.kem,
    };
    let recovery = recovery_policy(signers, threshold)?;
    OwnerStatement::enroll(keys, recovery, &Registry::default()).map_err(refused)
}

/// What a draft of a transition replaces the active keys with.
pub enum Transition {
    /// A planned owner key rotation.
    Rotate,
    /// An owner key recovery.
    Recover,
    /// A recovery policy change to these signers and threshold.
    SetRecovery(Vec<PublicKey>, u8),
}

/// Drafts a transition of the pinned owner's active keys to `replacement`.
pub fn draft_transition(
    paths: &Paths,
    owner: Option<&OwnerId>,
    replacement: OwnerKeys,
    transition: Transition,
) -> Result<OwnerStatement, api::Error> {
    let me = Keys::public(paths).map_err(state_error)?.identity;
    let node = pinned(paths)?;
    let path = active_path(&node, owner, &me)?;
    let registry = Registry::default();
    match transition {
        Transition::Rotate => OwnerStatement::rotate(path, replacement, &registry),
        Transition::Recover => OwnerStatement::recover(path, replacement, &registry),
        Transition::SetRecovery(signers, threshold) => {
            let recovery = recovery_policy(signers, threshold)?;
            OwnerStatement::set_recovery(path, replacement, recovery, &registry)
        }
    }
    .map_err(refused)
}

/// Endorses `statement` with this state directory's identity, which the
/// statement must ask to sign. Changes nothing in the state directory.
pub fn endorse(
    paths: &Paths,
    passphrase: Option<&secrecy::SecretString>,
    statement: &OwnerStatement,
) -> Result<OwnerEndorsement, api::Error> {
    let keys = Keys::load(paths, passphrase).map_err(state_error)?;
    statement
        .endorse(&keys.identity, &Registry::default())
        .map_err(|error| match error {
            airc_proto::Error::SignerMismatch => api::Error::new(
                "invalid_argument",
                "the statement does not ask this identity to sign",
            ),
            error => refused(error),
        })
}

/// Assembles and verifies the record of `statement`, pins the path in an
/// offline node of a stopped daemon's state directory, and journals it.
pub fn submit(
    paths: &Paths,
    statement: &OwnerStatement,
    endorsements: Vec<OwnerEndorsement>,
) -> Result<api::OwnerHistory, api::Error> {
    let me = Keys::public(paths).map_err(state_error)?.identity;
    let registry = Registry::default();
    let (owner, records, _) = statement
        .assemble(endorsements, &registry)
        .map_err(refused)?;
    let lock = paths.dir.join("daemon.lock");
    let _lock = crate::local::claim_stopped_daemon(paths)
        .map_err(io_at(&lock))
        .map_err(state_error)?;
    let (mut journal, contents) = Journal::open(paths).map_err(state_error)?;
    let mut node = offline_authority(paths, registry, |node| {
        if let Some(checkpoint) = &contents.checkpoint {
            node.restore_owner_checkpoint(&checkpoint.state)
                .map_err(|error| crate::state::Error::Delegation(error.to_string()))?;
        }
        for record in contents.records {
            if matches!(record, airc_node::Stored::OwnerHistory { .. }) {
                node.restore(record)
                    .map_err(|error| crate::state::Error::Delegation(error.to_string()))?;
            }
        }
        Ok::<_, crate::state::Error>(())
    })
    .map_err(state_error)?;
    journal.append(&node.take_stored()).map_err(state_error)?;
    node.pin_owner(owner.clone(), &records).map_err(refused)?;
    journal.append(&node.take_stored()).map_err(state_error)?;
    view(&node, &owner, &me).ok_or_else(|| api::Error::internal("submitted owner not pinned"))
}

/// What a client shows of a pinned owner: its resolution, active keys and
/// recovery policy, the records of its active path, and its retired keys.
pub(crate) fn view(node: &Node, owner: &OwnerId, me: &PublicKey) -> Option<api::OwnerHistory> {
    let paths = node.owner_paths(owner);
    if paths.is_empty() {
        return None;
    }
    let resolution = node.owner_contact(owner);
    let (state, conflict, active) = match &resolution {
        OwnerResolution::Active(history) => (api::OwnerState::Active, None, Some(*history)),
        OwnerResolution::Disputed(conflict) => (
            api::OwnerState::Disputed,
            Some(match conflict {
                airc_node::OwnerConflict::Rotation => api::OwnerConflict::Rotation,
                airc_node::OwnerConflict::Recovery => api::OwnerConflict::Recovery,
            }),
            None,
        ),
        OwnerResolution::Unknown => return None,
    };
    let shown: &VerifiedOwnerHistory = active.unwrap_or_else(|| {
        paths
            .iter()
            .map(|(history, _)| *history)
            .max_by_key(|history| (history.authority().len(), history.records().len()))
            .expect("a retained path")
    });
    let encoded = paths
        .iter()
        .find(|(history, _)| history.records() == shown.records())
        .map_or(&[][..], |(_, records)| *records);
    let records = encoded
        .iter()
        .zip(shown.records())
        .enumerate()
        .filter_map(|(sequence, (bytes, id))| {
            let record = OwnerRecord::from_bytes(bytes).ok()?;
            let (change, identity) = match record.change().ok()? {
                OwnerChange::Enroll { keys, .. } => (api::OwnerChangeKind::Enroll, keys.signing),
                OwnerChange::Rotate { replacement, .. } => {
                    (api::OwnerChangeKind::Rotate, replacement.signing)
                }
                OwnerChange::Recover { replacement, .. } => {
                    (api::OwnerChangeKind::Recover, replacement.signing)
                }
                OwnerChange::SetRecovery { replacement, .. } => {
                    (api::OwnerChangeKind::SetRecovery, replacement.signing)
                }
            };
            Some(api::OwnerRecord {
                id: text::hex(&id.0.bytes),
                change,
                sequence: sequence as u64,
                identity: text::identity(&identity),
                signers: record.signers().map(text::identity).collect(),
            })
        })
        .collect();
    let mut retired: Vec<&PublicKey> = paths
        .iter()
        .flat_map(|(history, _)| history.signing_keys())
        .filter(|key| active.is_none_or(|history| history.keys().signing != **key))
        .collect();
    retired.sort_unstable();
    retired.dedup();
    let mine = paths
        .iter()
        .any(|(history, _)| history.signing_keys().any(|key| key == me));
    Some(api::OwnerHistory {
        owner: text::owner(owner),
        state,
        conflict,
        identity: active.map(|history| text::identity(&history.keys().signing)),
        recovery: active.map(|history| api::RecoveryPolicy {
            threshold: history.recovery().threshold(),
            signers: history
                .recovery()
                .signers()
                .iter()
                .map(text::identity)
                .collect(),
        }),
        records,
        retired: retired.into_iter().map(text::identity).collect(),
        paths: paths.len(),
        mine,
    })
}
