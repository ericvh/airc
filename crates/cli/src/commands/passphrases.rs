//! Passphrase selection for local keys and foreground or unattended daemons.

use std::io::IsTerminal;
use std::path::PathBuf;

use airc_daemon::state::Keys;
use airc_state::Paths;
use secrecy::{ExposeSecret, SecretString};

use crate::output::{Failure, failure};

/// Where a passphrase may come from.
pub(super) struct Passphrases {
    pub(super) file: Option<PathBuf>,
    pub(super) no_input: bool,
}

impl Passphrases {
    fn read(file: &std::path::Path) -> Result<SecretString, Failure> {
        let text = std::fs::read_to_string(file)
            .map_err(|e| failure("invalid_argument", format!("{}: {e}", file.display())))?;
        let passphrase = text.trim_end_matches(['\n', '\r']);
        if passphrase.is_empty() {
            return Err(failure(
                "invalid_argument",
                format!("{} holds no passphrase", file.display()),
            ));
        }
        Ok(passphrase.into())
    }

    fn can_prompt(&self) -> bool {
        !self.no_input && std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
    }

    fn prompt(text: &str) -> Result<SecretString, Failure> {
        rpassword::prompt_password(text)
            .map(SecretString::from)
            .map_err(|e| failure("invalid_argument", format!("passphrase: {e}")))
    }

    /// The passphrase file named by the option or the environment.
    fn passphrase_file(&self) -> Option<PathBuf> {
        self.file
            .clone()
            .or_else(|| std::env::var_os("AIRC_PASSPHRASE_FILE").map(PathBuf::from))
    }

    /// The passphrase file a daemon without a terminal is to read: none
    /// when the keys are unprotected or their passphrase is in the
    /// credential store.
    pub(super) fn unattended(&self, paths: &Paths) -> Result<Option<PathBuf>, Failure> {
        if !Keys::public(paths)?.protected {
            return Ok(None);
        }
        match self.passphrase_file() {
            Some(file) => {
                Self::read(&file)?;
                std::path::absolute(&file)
                    .map(Some)
                    .map_err(|e| failure("invalid_argument", format!("{}: {e}", file.display())))
            }
            None if Keys::stored_passphrase(paths)?.is_some() => Ok(None),
            None => Err(failure(
                "keys_locked",
                "the keys are protected by a passphrase and a service cannot prompt; \
                 pass --passphrase-file FILE or run 'airc identity protect --keyring'",
            )),
        }
    }

    /// The passphrase of the keys in `paths`, if they are protected.
    pub(super) fn unlock(&self, paths: &Paths) -> Result<Option<SecretString>, Failure> {
        if !Keys::public(paths)?.protected {
            return Ok(None);
        }
        match self.passphrase_file() {
            Some(file) => Self::read(&file).map(Some),
            None => match Keys::stored_passphrase(paths)? {
                Some(stored) => Ok(Some(stored)),
                None => self.ask(),
            },
        }
    }

    /// The passphrase from a prompt, where one is possible.
    fn ask(&self) -> Result<Option<SecretString>, Failure> {
        match () {
            () if self.can_prompt() => Self::prompt("Passphrase: ").map(Some),
            () => Err(failure(
                "keys_locked",
                "the keys are protected by a passphrase; pass --passphrase-file FILE",
            )),
        }
    }

    /// A new passphrase: from `file`, or typed twice.
    pub(super) fn choose(&self, file: Option<&PathBuf>) -> Result<SecretString, Failure> {
        if let Some(file) = file {
            return Self::read(file);
        }
        if !self.can_prompt() {
            return Err(failure(
                "invalid_argument",
                "no passphrase given; pass a passphrase file",
            ));
        }
        let first = Self::prompt("New passphrase: ")?;
        let second = Self::prompt("Repeat passphrase: ")?;
        if first.expose_secret().is_empty() || first.expose_secret() != second.expose_secret() {
            return Err(failure(
                "invalid_argument",
                "the passphrases are empty or differ",
            ));
        }
        Ok(first)
    }
}
