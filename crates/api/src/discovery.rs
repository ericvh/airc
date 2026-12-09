//! Per-user discovery of running local API endpoints.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::api::{Request, Status};
use crate::{client, text};
use airc_state::{Paths, create_state_dir};

/// The registry's directory inside the platform's default state directory.
pub const DIRECTORY: &str = "running-v1";
/// The prefix of the file name of each record in the registry.
pub const PREFIX: &str = "daemon-";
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
    add(
        &directory()?,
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
        .prefix(PREFIX)
        .tempfile_in(registry)?;
    serde_json::to_writer(&mut record, daemon)?;
    record.flush()?;
    Ok(record)
}

fn records(registry: &Path) -> io::Result<Vec<LocalDaemon>> {
    match private(registry) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    }
    let entries = fs::read_dir(registry)?;
    Ok(entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(PREFIX))
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let mut bytes = Vec::new();
            fs::File::open(entry.path())
                .ok()?
                .take(RECORD_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            (bytes.len() as u64 <= RECORD_BYTES)
                .then(|| serde_json::from_slice::<LocalDaemon>(&bytes).ok())
                .flatten()
        })
        .filter(|daemon| {
            daemon.directory.is_absolute() && text::parse_identity(&daemon.identity).is_some()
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
/// Call this from a background thread. Stale records and unresponsive daemons
/// are ignored.
pub fn running() -> io::Result<Vec<LocalDaemon>> {
    let registry = directory()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(find(&registry))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(records(&registry).unwrap(), vec![daemon]);
        assert!(find(&registry).await.unwrap().is_empty());
        let marker = registration.path().to_path_buf();
        drop(registration);
        assert!(!marker.exists());
        assert!(records(&registry).unwrap().is_empty());
    }
}
