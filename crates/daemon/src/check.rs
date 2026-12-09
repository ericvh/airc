//! The offline check of a state directory, `airc daemon check`.

use crate::owner_contacts::check_owner_contacts;
use crate::settings::{self, SettingsFile};
use crate::state::{self, Journal, Keys, Paths, Profile, Rehearsal, Saved, SubStore};

/// Why [`check`] refused a state directory.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// A file of the state directory could not be read or is not valid.
    #[error(transparent)]
    State(#[from] state::Error),
    /// A settings file cannot be used: `daemon.yaml` from a newer build, or
    /// `owner-contacts.yaml`.
    #[error(transparent)]
    Settings(state::Error),
}

impl CheckError {
    /// The stable error code of the failure, from the error code table of
    /// `docs/daemon.md`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::State(error) => error.code(),
            Self::Settings(_) => "invalid_settings",
        }
    }
}

/// Reads every file of the state directory as a daemon start would, without
/// writing: keys, `daemon.yaml`, owner contacts, saved state, profile,
/// sub-identities, and the journal. Returns what the next start does to the
/// journal.
pub fn check(paths: &Paths) -> Result<Rehearsal, CheckError> {
    Keys::public(paths)?;
    settings::Daemon::load(paths).map_err(|error| match error {
        state::Error::NewerVersion { .. } => CheckError::Settings(error),
        error => CheckError::State(error),
    })?;
    check_owner_contacts(paths).map_err(CheckError::Settings)?;
    Saved::load(paths)?;
    Profile::load(paths)?;
    SubStore::validate(paths)?;
    Ok(Journal::rehearse(paths)?)
}
