//! The state directory.
//!
//! | File | Content |
//! |---|---|
//! | `keys.json` | Public keys, and the identity, KEM, and endpoint secret keys, optionally encrypted under a passphrase. Mode 0600 |
//! | `delegation` | The identity's delegation chain, if it has an owner |
//! | `journal.db` | Replica checkpoints and records in the order stored |
//! | `state.json` | Peers, tracked channels, read cursors |
//! | `subs.json` | Sub-identities held, their secret keys encrypted. Mode 0600 |
//! | `profile.json` | The local card and status and their publication revisions |
//! | `daemon.sock` | The local API, while the daemon runs |

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

mod journal;
mod keys;
mod migration;
mod paths;
mod profile;
mod saved;
mod subs;
pub mod upgrade;

pub use journal::{Journal, JournalContents, Rehearsal};
pub use keys::{Keys, PublicKeys};
pub use migration::MigrationAuthority;
pub use paths::Paths;
pub use profile::{Profile, Published};
pub(crate) use saved::PreparedSaved;
pub use saved::{
    IssuedInvite, Later, Reads, ReadsMut, ReadsRef, Saved, SavedMessage, ThreadWatches,
};
pub use subs::{SubRecord, SubStore};

/// Creates a state directory. Unix directories are created with mode 0700.
pub fn create_state_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// State directory failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The failure.
        source: io::Error,
    },
    /// `keys.json` exists already.
    #[error("{0} already holds keys")]
    Initialized(PathBuf),
    /// `keys.json` is missing.
    #[error("{0} holds no keys; run 'airc init'")]
    Uninitialized(PathBuf),
    /// A file does not have the expected content.
    #[error("{0} is malformed")]
    Malformed(PathBuf),
    /// A local file was written by a newer build.
    #[error(
        "{path}: version {found} is not supported by this build (reads through version {supported}); update AiRC"
    )]
    NewerVersion {
        /// The file.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The latest version this build supports.
        supported: u32,
    },
    /// The journal database could not be opened, read, or written.
    #[error(transparent)]
    Store(#[from] airc_store::Error),
    /// The keys are encrypted and no passphrase was given.
    #[error("the keys in {0} are protected by a passphrase")]
    Locked(PathBuf),
    /// The passphrase does not open the keys.
    #[error("wrong passphrase")]
    Passphrase,
    /// The system credential store could not access the identity's secrets.
    #[error("credential store could not access the identity keys")]
    CredentialStore(#[from] keyring::Error),
    /// The delegation chain is invalid for this identity.
    #[error("delegation: {0}")]
    Delegation(String),
    /// Key generation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
    /// The state directory at the earlier default location cannot move
    /// while its daemon runs.
    #[error(
        "the state directory {from} must move to {to}; stop its daemon with 'airc --state-dir {from} daemon stop'"
    )]
    RelocationBlocked {
        /// The earlier default location.
        from: PathBuf,
        /// The default location.
        to: PathBuf,
    },
    /// A settings file does not hold the settings of this version.
    #[error("{path}: {reason}")]
    Settings {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
}

pub(crate) fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// Replaces the file at `path` with `bytes`: written to a temporary file
/// beside it that only the user can read, flushed to the device, renamed
/// over it, and the rename flushed with the directory on Unix. A reader
/// sees the old content or the new.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    stage(path, bytes)?
        .persist(path)
        .map_err(|e| io_at(path)(e.error))?;
    airc_store::files::sync_parent(path).map_err(io_at(path))
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, Error> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
    file.write_all(bytes).map_err(io_at(file.path()))?;
    file.as_file().sync_all().map_err(io_at(file.path()))?;
    Ok(file)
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
