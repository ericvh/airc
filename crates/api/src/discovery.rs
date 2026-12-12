//! Per-user discovery of running local API endpoints.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tempfile::{NamedTempFile, TempPath};

use crate::api::{Request, Status};
use crate::{client, text};
use airc_state::{Paths, create_state_dir};

/// The registry's directory inside the platform's default state directory.
pub const DIRECTORY: &str = "running-v1";
/// The prefix of the file name of each record in the registry.
pub const PREFIX: &str = "daemon-";
// Older clients also read these records. Only this generation promises
// to hold a shared lock for the entire published lifetime of the file.
const LOCKED_PREFIX: &str = "daemon-locked-";
const RANDOM: usize = 16;
/// The most bytes a record holds; a longer record is ignored.
pub const RECORD_BYTES: u64 = 16 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_millis(450);

/// An initialized state directory whose daemon answered a local status request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalDaemon {
    /// Absolute path to the daemon's state directory.
    pub directory: PathBuf,
    /// Primary identity confirmed by the daemon.
    pub identity: String,
    /// Process ID confirmed by the daemon.
    pub pid: u32,
}

fn directory() -> io::Result<PathBuf> {
    use etcetera::BaseStrategy;

    let platform = etcetera::base_strategy::choose_native_strategy().map_err(io::Error::other)?;
    let state = platform.state_dir().unwrap_or_else(|| platform.data_dir());
    Ok(state.join(airc_state::DIRECTORY).join(DIRECTORY))
}

fn private(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !airc_state::files::owner_only(&metadata) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

/// Records a running daemon of `paths` with its identity in the registry
/// of local daemons. The record is removed when the returned file drops.
pub fn register(paths: &Paths, identity: &str) -> io::Result<NamedTempFile> {
    register_in(&directory()?, paths, identity)
}

/// Register in a private directory shared by an isolated set of daemons.
pub fn register_in(registry: &Path, paths: &Paths, identity: &str) -> io::Result<NamedTempFile> {
    add(
        registry,
        &LocalDaemon {
            directory: std::path::absolute(&paths.dir)?,
            identity: identity.to_owned(),
            pid: std::process::id(),
        },
    )
}

fn add(registry: &Path, daemon: &LocalDaemon) -> io::Result<NamedTempFile> {
    create_state_dir(registry)?;
    private(registry)?;
    let mut record = tempfile::Builder::new()
        .prefix("")
        .rand_bytes(RANDOM)
        .tempfile_in(registry)?;
    serde_json::to_writer(&mut record, daemon)?;
    record.flush()?;
    // Publish only after locking, so a simultaneous scan cannot mistake a
    // daemon which is still starting for one that crashed.
    record.as_file().lock_shared()?;
    let mut name = std::ffi::OsString::from(LOCKED_PREFIX);
    name.push(record.path().file_name().unwrap());
    let path = registry.join(name);
    let file = record.persist_noclobber(&path)?;
    Ok(NamedTempFile::from_parts(
        file,
        TempPath::try_from_path(path)?,
    ))
}

/// Earlier registrations have no lock. Preserve them on PID reuse, on
/// permission errors, and whenever the state directory still exists.
#[cfg(unix)]
fn legacy_owner_gone(daemon: &LocalDaemon) -> bool {
    use rustix::process::{Pid, test_kill_process};

    let Some(pid) = i32::try_from(daemon.pid).ok().and_then(Pid::from_raw) else {
        return false;
    };
    // Signal zero checks for existence without delivering a signal.
    test_kill_process(pid) == Err(rustix::io::Errno::SRCH)
        && fs::symlink_metadata(&daemon.directory)
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

#[cfg(not(unix))]
fn legacy_owner_gone(_: &LocalDaemon) -> bool {
    false
}

/// A failed status probe tells us nothing about ownership.
fn abandoned(path: &Path, file: &fs::File, daemon: &LocalDaemon) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let matches = |prefix: &str, length| {
        name.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.len() == length && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
        })
    };
    let locked = matches(LOCKED_PREFIX, RANDOM);
    let legacy = matches(PREFIX, 6) && legacy_owner_gone(daemon);
    (locked || legacy)
        && file.try_lock().is_ok()
        && matches!(airc_state::files::private_file(path), Ok(true))
}

fn records(registry: &Path) -> io::Result<Vec<LocalDaemon>> {
    match private(registry) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    }
    let entries = fs::read_dir(registry)?;
    // Reuse one bounded buffer across the registry, including stale records.
    let mut bytes = Vec::with_capacity(RECORD_BYTES as usize + 1);
    Ok(entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(PREFIX))
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            bytes.clear();
            let path = entry.path();
            let file = fs::File::open(&path).ok()?;
            (&file)
                .take(RECORD_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() as u64 > RECORD_BYTES {
                return None;
            }
            let daemon: LocalDaemon = serde_json::from_slice(&bytes).ok()?;
            if !daemon.directory.is_absolute() || text::parse_identity(&daemon.identity).is_none() {
                return None;
            }
            if abandoned(&path, &file, &daemon) {
                let _ = fs::remove_file(&path);
                return None;
            }
            Some(daemon)
        })
        .collect())
}

async fn find(registry: &Path) -> io::Result<Vec<LocalDaemon>> {
    let mut matches = BTreeMap::new();
    let mut probes = tokio::task::JoinSet::new();
    for daemon in records(registry)? {
        probes.spawn(async move {
            let paths = Paths::at(&daemon.directory);
            let response =
                tokio::time::timeout(PROBE_TIMEOUT, client::call(&paths, &Request::Status))
                    .await
                    .ok()?
                    .ok()?;
            let status: Status = serde_json::from_value(response).ok()?;
            (status.pid == daemon.pid && status.identity == daemon.identity).then_some(daemon)
        });
    }
    while let Some(result) = probes.join_next().await {
        if let Ok(Some(daemon)) = result {
            matches.insert(daemon.directory.clone(), daemon);
        }
    }
    Ok(matches.into_values().collect())
}

/// Finds registered daemons in this user's local registry and probes their API.
/// Call this from a background thread. Collects abandoned registrations
/// and ignores unresponsive daemons.
pub fn running() -> io::Result<Vec<LocalDaemon>> {
    running_in(&directory()?)
}

/// Discover daemons and collect abandoned registrations in a private registry.
pub fn running_in(registry: &Path) -> io::Result<Vec<LocalDaemon>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(find(registry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn legacy_cleanup_requires_both_a_gone_process_and_a_gone_directory() {
        let temp = tempfile::tempdir().unwrap();
        let registry = temp.path().join(DIRECTORY);
        let directory = temp.path().join("state");
        create_state_dir(&directory).unwrap();
        create_state_dir(&registry).unwrap();
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let daemon = LocalDaemon {
            directory: directory.clone(),
            identity: "0001:aa".into(),
            pid: child.id(),
        };
        child.wait().unwrap();
        let old = registry.join("daemon-Abc123");
        airc_state::files::write_new(&old, &serde_json::to_vec(&daemon).unwrap()).unwrap();
        assert_eq!(records(&registry).unwrap(), vec![daemon]);
        fs::remove_dir(directory).unwrap();
        assert!(records(&registry).unwrap().is_empty());
        assert!(!old.exists());
    }

    #[tokio::test]
    async fn discovery_collects_a_crashed_owner_but_keeps_an_unresponsive_one() {
        let temp = tempfile::tempdir().unwrap();
        let registry = temp.path().join(DIRECTORY);
        let paths = Paths::at(temp.path().join("state"));
        create_state_dir(&paths.dir).unwrap();
        let live = register_in(&registry, &paths, "0001:aa").unwrap();
        let abandoned = register_in(&registry, &paths, "0001:bb").unwrap();
        // Model the unlocked file left by a crash. Release explicitly so a
        // concurrent test forking a child cannot briefly retain the lock.
        let (file, stale) = abandoned.keep().unwrap();
        file.unlock().unwrap();
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            fs::set_permissions(&stale, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(find(&registry).await.unwrap().is_empty());
            assert!(stale.exists());
            fs::set_permissions(&stale, fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert!(find(&registry).await.unwrap().is_empty());
        assert!(live.path().exists());
        assert!(!stale.exists());
        assert!(paths.dir.is_dir());
    }

    #[test]
    fn discovery_leaves_legacy_and_unrecognised_records_alone() {
        let temp = tempfile::tempdir().unwrap();
        let registry = temp.path().join(DIRECTORY);
        let paths = Paths::at(temp.path().join("state"));
        let registration = register_in(&registry, &paths, "0001:aa").unwrap();
        let old = registry.join("daemon-ABCabc");
        fs::copy(registration.path(), &old).unwrap();
        let backup = registration.path().with_extension("bak");
        fs::copy(registration.path(), &backup).unwrap();
        let partial = registry.join("daemon-locked-abcdefghijklmnop");
        fs::write(&partial, b"{").unwrap();
        #[cfg(unix)]
        let link = registry.join("daemon-locked-0123456789ABCDEF");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&old, &link).unwrap();
        drop(registration);
        assert_eq!(records(&registry).unwrap().len(), 2);
        assert!(old.exists() && partial.exists() && backup.exists());
        #[cfg(unix)]
        assert!(link.is_symlink());
    }

    #[tokio::test]
    async fn stale_registrations_are_ignored_and_the_guard_removes_its_record() {
        let temp = tempfile::tempdir().unwrap();
        let registry = temp.path().join("running");
        let daemon = LocalDaemon {
            directory: temp.path().join("stopped"),
            identity: "0001:aa".into(),
            pid: std::process::id(),
        };
        let registration = add(&registry, &daemon).unwrap();
        let other = LocalDaemon {
            directory: temp.path().join("another-stopped-daemon"),
            ..daemon.clone()
        };
        let other_registration = add(&registry, &other).unwrap();
        let found = records(&registry).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.contains(&daemon) && found.contains(&other));
        assert!(find(&registry).await.unwrap().is_empty());
        let marker = registration.path().to_path_buf();
        drop(registration);
        assert!(!marker.exists());
        assert_eq!(records(&registry).unwrap(), vec![other]);
        drop(other_registration);
        assert!(records(&registry).unwrap().is_empty());
    }
}
