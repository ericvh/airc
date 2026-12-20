//! The state directory.
//!
//! | File | Content |
//! |---|---|
//! | `keys.json` | Public keys, and the identity, KEM, endpoint, and peer authentication secret keys, optionally encrypted under a passphrase. Mode 0600 |
//! | `delegation` | The identity's delegation chain, if it has an owner |
//! | `journal.db` | Replica checkpoints and records in the order stored |
//! | `state.json` | Peers, peer authentication pins, tracked channels, read cursors |
//! | `subs.json` | Sub-identities held, their secret keys encrypted. Mode 0600 |
//! | `profile.json` | The local card and status and their publication revisions |
//! | `signing.json` | Where the journal last ran and the own positions recorded outside it (ADR 0037) |
//! | `daemon.sock` | The local API, while the daemon runs |

mod lifecycle;
mod migration;
mod profile;
mod saved;
pub(crate) mod signing;
mod subs;

pub use airc_keys::{Keys, PublicKeys};
pub use airc_runtime::{Journal, JournalContents, Rehearsal};
pub(crate) use airc_state::io_at;
pub use airc_state::{Error, Paths, create_state_dir, replace, upgrade};
pub use lifecycle::approve_lifecycle;
pub use migration::MigrationAuthority;
pub use profile::{Profile, Published};
pub(crate) use saved::PreparedSaved;
pub use saved::{
    ClosedInvite, IssuedInvite, Later, Reads, ReadsMut, ReadsRef, Saved, SavedMessage,
    ThreadWatches,
};
pub use subs::{NewSub, SubRecord, SubStore};

/// Finishes the upgrades of the files read at startup, once the node is
/// restored: writes the saved state in this build's format, upgrades the
/// key file, and drops from the sub-identity file the records of identities
/// that `held` refuses.
pub(crate) fn finish_upgrades(
    paths: &Paths,
    saved: PreparedSaved,
    store: &mut SubStore,
    held: impl Fn(&airc_crypto::PublicKey) -> bool,
) -> Result<Saved, Error> {
    let saved = saved.finish()?;
    Keys::upgrade(paths)?;
    store.remove(paths, |token| {
        !crate::text::parse_identity(token).is_some_and(|identity| held(&identity))
    })?;
    Ok(saved)
}

#[cfg(test)]
fn scratch(name: &str) -> (tempfile::TempDir, Paths) {
    let temp = tempfile::Builder::new()
        .prefix(&format!("airc-state-{name}-"))
        .tempdir()
        .unwrap();
    let paths = Paths::at(temp.path().join("state"));
    (temp, paths)
}

/// Checks the exact version diagnostic for a file written by a later build.
#[cfg(test)]
pub(crate) fn assert_newer(error: Error, file: std::path::PathBuf, version: u32, limit: u32) {
    let Error::NewerVersion {
        path,
        found,
        supported,
    } = error
    else {
        panic!("{error}")
    };
    assert_eq!((path, found, supported), (file, version, limit));
}
