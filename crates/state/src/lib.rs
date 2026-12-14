//! The state directory of an identity: where its files are, how they are
//! replaced, locked, and upgraded, and the settings files a user edits.
//!
//! The daemon, its clients, the key file, and the journal share this crate.
//! It holds no SQLite, credential store, or transport code.

use std::fs;
use std::io::{self, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

pub mod files;
mod paths;
pub mod settings;
mod staging;
pub mod upgrade;

pub use paths::{DIRECTORY, Paths, SOCKET, UNIX_BASES, UnixBase};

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
    /// The journal database could not be opened, read, or written. The
    /// source is an `airc_store::Error`, which converts into this variant.
    #[error(transparent)]
    Store(Box<dyn std::error::Error + Send + Sync>),
    /// The keys are encrypted and no passphrase was given.
    #[error("the keys in {0} are protected by a passphrase")]
    Locked(PathBuf),
    /// The passphrase does not open the keys.
    #[error("wrong passphrase")]
    Passphrase,
    /// The system credential store could not access the identity's secrets.
    #[error("credential store could not access the identity keys")]
    CredentialStore(#[source] Box<dyn std::error::Error + Send + Sync>),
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

impl Error {
    /// The stable error code a client reports for this failure, from the
    /// error code table of `docs/daemon.md`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Delegation(_) => "delegation",
            Self::Locked(_) => "keys_locked",
            Self::Passphrase => "wrong_passphrase",
            Self::CredentialStore(_) => "keyring",
            Self::Initialized(_) => "already_initialized",
            Self::Uninitialized(_) => "not_initialized",
            Self::Settings { .. } => "invalid_settings",
            _ => "state_directory",
        }
    }
}

/// Wraps an I/O failure at `path` in [`Error::Io`].
pub fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// Checks the version `found` that the JSON state file at `path` states
/// against the versions this build reads: [`Error::NewerVersion`] above
/// them, [`Error::Malformed`] below them.
pub fn check_version(path: &Path, found: u32, reads: RangeInclusive<u32>) -> Result<(), Error> {
    if reads.contains(&found) {
        Ok(())
    } else if found > *reads.end() {
        Err(Error::NewerVersion {
            path: path.to_owned(),
            found,
            supported: *reads.end(),
        })
    } else {
        Err(Error::Malformed(path.to_owned()))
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
    files::sync_parent(path).map_err(io_at(path))
}

pub(crate) fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, Error> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    if let Some(prefix) = staging::prefix(path) {
        builder.prefix(prefix).rand_bytes(staging::RANDOM);
    }
    let mut file = builder.tempfile_in(dir).map_err(io_at(dir))?;
    file.write_all(bytes).map_err(io_at(file.path()))?;
    file.as_file().sync_all().map_err(io_at(file.path()))?;
    Ok(file)
}
