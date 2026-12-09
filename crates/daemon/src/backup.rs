//! A consistent copy of a state directory, `airc daemon backup`.
//!
//! The copy can be made while the daemon runs. The journal is copied with
//! SQLite's `VACUUM INTO`, inside one read transaction: the copy holds every
//! transaction committed when it started, including those still in the
//! write-ahead log. The other files are replaced atomically by their
//! writers, so each is read whole. They are copied before the journal, so
//! the journal copy is no older than the copied saved state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::state::{self, Keys, Paths, io_at};

/// Files of the state directory that a backup copies when present, other
/// than the journal and the history archives.
const STATE_FILES: [&str; 7] = [
    "keys.json",
    "delegation",
    "state.json",
    "subs.json",
    "profile.json",
    "owner-contacts.yaml",
    // The journal copy is a new file: a start from the backup finds it
    // moved and places the signing hold (ADR 0037).
    "signing.json",
];

/// Settings files, copied from the settings directory into the backup, so
/// that the backup used as a state directory finds them.
const SETTINGS_FILES: [&str; 2] = ["daemon.yaml", "gui.yaml"];

/// The extensions of the history files the daemon keeps: archives and
/// manifests, and the parts of multi-part archives.
const ARCHIVE_EXTENSIONS: [&str; 2] = ["archive", "part"];

/// What [`backup`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    /// The backup directory.
    pub dir: PathBuf,
    /// Files written, relative to [`Backup::dir`], in the order written.
    pub files: Vec<String>,
    /// The format version of the copied journal; `None` without a journal.
    pub journal_version: Option<u32>,
}

/// Why [`backup`] wrote no complete backup.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// A file of the state directory could not be read, or the backup
    /// could not be written.
    #[error(transparent)]
    State(#[from] state::Error),
    /// The destination exists and is not an empty directory.
    #[error("{0} exists and is not an empty directory")]
    Destination(PathBuf),
}

impl BackupError {
    /// The stable error code of the failure, from the error code table of
    /// `docs/daemon.md`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::State(error) => error.code(),
            Self::Destination(_) => "invalid_argument",
        }
    }
}

impl From<airc_store::Error> for BackupError {
    fn from(error: airc_store::Error) -> Self {
        Self::State(error.into())
    }
}

/// Copies the state directory of `paths` to the new directory `to`: the
/// key file, delegation, saved state, sub-identities, profile, owner
/// contacts, settings, history archives, and a consistent copy of the
/// journal. The daemon may be running. `to` must not exist or be empty; it
/// is created with mode 0700 and each file with mode 0600 on Unix. Upgrade
/// copies (`*.vN`), the socket, the lock, and the service files are left
/// out. A failure can leave a partial backup in `to`.
pub fn backup(paths: &Paths, to: &Path) -> Result<Backup, BackupError> {
    Keys::public(paths)?;
    prepare(to)?;
    let mut files = Vec::new();
    for name in STATE_FILES {
        copy_file(&paths.dir.join(name), &to.join(name), name, &mut files)?;
    }
    let settings = [paths.settings(), paths.gui_settings()];
    for (from, name) in settings.iter().zip(SETTINGS_FILES) {
        copy_file(from, &to.join(name), name, &mut files)?;
    }
    copy_archives(&paths.history_archives(), &to.join("history"), &mut files)?;
    let journal = paths.journal();
    let journal_version = match airc_store::inspect(&journal)? {
        Some(_) => {
            let copy = to.join("journal.db");
            airc_store::copy(&journal, &copy)?;
            files.push("journal.db".to_owned());
            airc_store::inspect(&copy)?
        }
        None => None,
    };
    Ok(Backup {
        dir: to.to_owned(),
        files,
        journal_version,
    })
}

/// Creates `to`, or takes an empty directory there, readable by the user
/// only.
fn prepare(to: &Path) -> Result<(), BackupError> {
    match fs::read_dir(to) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(BackupError::Destination(to.to_owned()));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            state::create_state_dir(to).map_err(io_at(to))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotADirectory || to.is_file() => {
            return Err(BackupError::Destination(to.to_owned()));
        }
        Err(error) => return Err(io_at(to)(error).into()),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(0o700)).map_err(io_at(to))?;
    }
    Ok(())
}

/// Copies the file at `from` to `to` when it exists, through
/// [`state::replace`], and records `name`.
fn copy_file(
    from: &Path,
    to: &Path,
    name: &str,
    files: &mut Vec<String>,
) -> Result<(), BackupError> {
    let bytes = match fs::read(from) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_at(from)(error).into()),
    };
    state::replace(to, &bytes)?;
    files.push(name.to_owned());
    Ok(())
}

/// Copies the history archives, manifests, and parts in `from`, in name
/// order, to `to`.
fn copy_archives(from: &Path, to: &Path, files: &mut Vec<String>) -> Result<(), BackupError> {
    let entries = match fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_at(from)(error).into()),
    };
    let mut archives = Vec::new();
    for entry in entries {
        let path = entry.map_err(io_at(from))?.path();
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| ARCHIVE_EXTENSIONS.contains(&extension))
            && path.is_file()
        {
            archives.push(path);
        }
    }
    if archives.is_empty() {
        return Ok(());
    }
    archives.sort();
    state::create_state_dir(to).map_err(io_at(to))?;
    for path in archives {
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        copy_file(&path, &to.join(file), &format!("history/{file}"), files)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn initialized() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("state"));
        Keys::create(&paths, None).unwrap();
        (dir, paths)
    }

    #[test]
    fn a_backup_copies_the_state_files_and_archives_privately() {
        let (dir, paths) = initialized();
        fs::write(paths.saved(), b"{\"version\":5}").unwrap();
        fs::write(paths.settings(), b"version: 2\n").unwrap();
        fs::create_dir_all(paths.history_archives()).unwrap();
        fs::write(paths.history_archives().join("ab.archive"), b"sealed").unwrap();
        fs::write(paths.history_archives().join("cd.part"), b"part").unwrap();
        fs::write(paths.history_archives().join("ignored.tmp"), b"x").unwrap();
        fs::write(paths.dir.join("state.json.v4"), b"old").unwrap();
        let to = dir.path().join("backup");

        let made = backup(&paths, &to).unwrap();
        assert_eq!(
            made.files,
            [
                "keys.json",
                "state.json",
                "daemon.yaml",
                "history/ab.archive",
                "history/cd.part"
            ]
        );
        assert_eq!(made.journal_version, None);
        for file in &made.files {
            assert_eq!(
                fs::read(to.join(file)).unwrap(),
                fs::read(paths.dir.join(file)).unwrap()
            );
        }
        assert!(!to.join("state.json.v4").exists());
        assert!(!to.join("history/ignored.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&to), 0o700);
            assert_eq!(mode(&to.join("history")), 0o700);
            for file in &made.files {
                assert_eq!(mode(&to.join(file)), 0o600, "{file}");
            }
        }

        // A directory that holds anything is refused, and so is a file.
        assert!(matches!(
            backup(&paths, &to),
            Err(BackupError::Destination(path)) if path == to
        ));
        let file = dir.path().join("file");
        fs::write(&file, b"").unwrap();
        assert_eq!(
            backup(&paths, &file).unwrap_err().code(),
            "invalid_argument"
        );
        // An empty directory is taken.
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        assert_eq!(backup(&paths, &empty).unwrap().files.len(), 5);
    }

    #[test]
    fn a_directory_without_keys_has_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("state"));
        let to = dir.path().join("backup");
        assert_eq!(backup(&paths, &to).unwrap_err().code(), "not_initialized");
        assert!(!to.exists());
    }
}
