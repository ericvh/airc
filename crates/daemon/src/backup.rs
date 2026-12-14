//! A consistent copy of a state directory, `airc daemon backup`.
//!
//! Snapshot admission and copying share the state lock. SQLite's VACUUM
//! INTO includes committed transactions still in the write-ahead log.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use airc_proto::ChannelId;

use crate::state::{self, Journal, Keys, Paths, Saved, SubStore, io_at};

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
    /// The state directory belongs to a running daemon.
    #[error("back up the running state directory through its daemon")]
    Running,
    /// A committed closure still requires reclamation before a snapshot.
    #[error("channel history or invitation reclamation is still pending")]
    PurgePending,
}

impl BackupError {
    /// The stable error code of the failure, from the error code table of
    /// `docs/daemon.md`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::State(error) => error.code(),
            Self::Destination(_) => "invalid_argument",
            Self::Running => "daemon_already_running",
            Self::PurgePending => "history_purge_pending",
        }
    }

    /// The same failure as reported by the daemon's local API.
    pub fn api(self) -> crate::api::Error {
        if matches!(self, Self::PurgePending) {
            crate::api::Error::retryable(self.code(), self.to_string())
        } else {
            crate::api::Error::new(self.code(), self.to_string())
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
/// journal of a stopped daemon. `to` must be absent or empty. It
/// is created with mode 0700 and each file with mode 0600 on Unix. Upgrade
/// copies (`*.vN`), the socket, the lock, and the service files are left
/// out. A failure can leave a partial backup in `to`.
pub fn backup(paths: &Paths, to: &Path) -> Result<Backup, BackupError> {
    Keys::public(paths)?;
    let _lock = match crate::local::claim_stopped_daemon(paths) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            return Err(BackupError::Running);
        }
        Err(error) => return Err(io_at(&paths.dir)(error).into()),
    };
    let closures = Journal::inspect_closures(paths)?;
    check_purge(
        paths,
        closures.history_purge_pending
            || crate::server::stopped_invitation_reclamation_pending(
                paths,
                &closures.closed,
                &closures.deleted,
            )?,
        &closures.deleted,
        &closures.closed,
    )?;
    copy_snapshot(paths, to, &closures.deleted)
}

/// Refuses admission while a committed deletion still has managed state.
pub(crate) fn check_purge(
    paths: &Paths,
    journal_pending: bool,
    deleted: &BTreeSet<ChannelId>,
    closed: &BTreeSet<ChannelId>,
) -> Result<(), BackupError> {
    if journal_pending {
        return Err(BackupError::PurgePending);
    }
    if closed.is_empty() {
        return Ok(());
    }
    let saved = Saved::load(paths)?;
    if saved.has_raw_invitation_in(closed) {
        return Err(BackupError::PurgePending);
    }
    if deleted.is_empty() {
        return Ok(());
    }
    let mut reclaimed = saved.clone();
    reclaimed.forget_channels(deleted);
    if paths.has_daemon_stages()?
        || reclaimed != saved
        || SubStore::has_channels(paths, deleted)?
        || state::signing::has_channels(paths, deleted)?
        || crate::history_files::has_deleted(&paths.history_archives(), deleted)?
    {
        return Err(BackupError::PurgePending);
    }
    Ok(())
}

/// Records deleted channel IDs in the desktop settings and purges their local records.
pub(crate) fn reclaim_desktop(
    paths: &Paths,
    deleted: &BTreeSet<ChannelId>,
) -> Result<(), state::Error> {
    let tokens = deleted.iter().map(crate::text::channel).collect();
    airc_state::settings::desktop::reclaim(paths, &tokens, |token| in_channels(deleted, token))
}

fn in_channels(deleted: &BTreeSet<ChannelId>, token: &str) -> bool {
    crate::text::parse_channel(token).is_some_and(|channel| deleted.contains(&channel))
}

/// Copies a snapshot after admission, while the caller holds the state lock.
pub(crate) fn copy_snapshot(
    paths: &Paths,
    to: &Path,
    deleted: &BTreeSet<ChannelId>,
) -> Result<Backup, BackupError> {
    use airc_state::settings::desktop;
    let desktop = match desktop::snapshot(paths, !deleted.is_empty(), |token| {
        in_channels(deleted, token)
    })? {
        desktop::Snapshot::Ready(bytes) => bytes,
        desktop::Snapshot::Pending => return Err(BackupError::PurgePending),
    };
    prepare(to)?;
    let mut files = Vec::new();
    for name in STATE_FILES {
        copy_file(&paths.dir.join(name), &to.join(name), name, &mut files)?;
    }
    copy_file(
        &paths.settings(),
        &to.join("daemon.yaml"),
        "daemon.yaml",
        &mut files,
    )?;
    if let Some(bytes) = desktop {
        state::replace(&to.join("gui.yaml"), &bytes)?;
        files.push("gui.yaml".to_owned());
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
    let archives = crate::history_files::list(from)?;
    if archives.is_empty() {
        return Ok(());
    }
    state::create_state_dir(to).map_err(io_at(to))?;
    for path in archives {
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        copy_file(&path, &to.join(file), &format!("history/{file}"), files)?;
    }
    Ok(())
}
