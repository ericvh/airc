//! The archive files kept by the daemon for restoring imported history.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use airc_crypto::{Registry, suites::Classic};
use airc_node::Node;
use airc_proto::ChannelId;
use airc_proto::limits::{MAX_HISTORY_ARCHIVE_BYTES, MAX_HISTORY_ARCHIVE_PART_BYTES};
use airc_proto::migration::{
    HistoryArchive, HistoryArchivePart, HistoryManifest, history_archive_version,
};
use airc_state::{Error, Paths, files::sync_parent, io_at};

pub(crate) const ARCHIVE: &str = "archive";
pub(crate) const PART: &str = "part";

/// Lists regular archive, manifest, and part files in name order.
pub(crate) fn list(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    Ok(managed_paths(dir)?
        .into_iter()
        .filter(|path| extension(path).is_some())
        .collect())
}

fn managed_paths(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_at(dir)(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_at(dir))?;
        let path = entry.path();
        if (extension(&path).is_some() || abandoned_stage(&path))
            && entry.file_type().map_err(io_at(&path))?.is_file()
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn extension(path: &Path) -> Option<&str> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| matches!(*extension, ARCHIVE | PART))
}

/// The managed history directory reserves the staging names written by
/// `airc_state::replace`. A stage left by interruption was never published.
fn abandoned_stage(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(".tmp"))
        .is_some_and(|suffix| {
            suffix.len() == 6 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

/// Writes an import under the classic hash of its bytes.
pub(crate) fn keep(paths: &Paths, bytes: &[u8], extension: &str) -> Result<(), Error> {
    let dir = paths.history_archives();
    fs::create_dir_all(&dir).map_err(io_at(&dir))?;
    let registry = Registry::default();
    let classic = registry
        .get(Classic::ID)
        .expect("the classic suite is built in");
    let name = crate::text::hex(&classic.hash(&[bytes]).bytes);
    airc_state::replace(&dir.join(format!("{name}.{extension}")), bytes)
}

/// Reads a managed import within the same limits as its parser.
fn read(path: &Path) -> Result<Vec<u8>, Error> {
    let limit = if extension(path) == Some(PART) {
        MAX_HISTORY_ARCHIVE_PART_BYTES
    } else {
        MAX_HISTORY_ARCHIVE_PART_BYTES.max(MAX_HISTORY_ARCHIVE_BYTES)
    };
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(io_at(path))?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io_at(path))?;
    if bytes.len() > limit {
        return Err(Error::Malformed(path.to_owned()));
    }
    Ok(bytes)
}

/// Imports archives and manifests before parts, after journal replay.
pub(crate) fn restore(paths: &Paths, node: &mut Node) {
    let files = match list(&paths.history_archives()) {
        Ok(files) => files,
        Err(error) => {
            tracing::warn!(%error, "history archives could not be listed");
            return;
        }
    };
    for kind in [ARCHIVE, PART] {
        for path in files.iter().filter(|path| extension(path) == Some(kind)) {
            let imported = read(path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    if kind == PART {
                        node.history_import_part(&bytes)
                    } else {
                        node.history_import(&bytes)
                    }
                    .map_err(|error| error.to_string())
                });
            if let Err(error) = imported {
                tracing::warn!(path = %path.display(), %error, "history archive not imported");
            }
        }
    }
}

fn source(path: &Path, registry: &Registry) -> Result<ChannelId, Error> {
    let bytes = read(path)?;
    let source = if extension(path) == Some(PART) {
        HistoryArchivePart::from_bytes(&bytes, registry).map(|part| part.source().clone())
    } else if history_archive_version(&bytes) == Some(1) {
        HistoryArchive::from_bytes(&bytes, registry).map(|archive| archive.source().clone())
    } else {
        HistoryManifest::from_bytes(&bytes, registry).map(|manifest| manifest.source().clone())
    };
    source.map_err(|_| Error::Malformed(path.to_owned()))
}

/// Whether the snapshot would include a managed import of a deleted group.
pub(crate) fn has_deleted(dir: &Path, deleted: &BTreeSet<ChannelId>) -> Result<bool, Error> {
    if deleted.is_empty() {
        return Ok(false);
    }
    let registry = Registry::default();
    for path in managed_paths(dir)? {
        if abandoned_stage(&path) || deleted.contains(&source(&path, &registry)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Removes every identified import of a deleted group. Each part identifies
/// its source independently of the manifest, including after interruption.
pub(crate) fn remove_deleted(dir: &Path, deleted: &BTreeSet<ChannelId>) -> Result<(), Error> {
    let registry = Registry::default();
    let mut first_error = None;
    for path in managed_paths(dir)? {
        let remove = if abandoned_stage(&path) {
            Ok(true)
        } else {
            source(&path, &registry).map(|channel| deleted.contains(&channel))
        };
        let removed = remove.and_then(|remove| {
            if remove {
                fs::remove_file(&path).map_err(io_at(&path))?;
            }
            Ok(())
        });
        if let Err(error) = removed {
            first_error.get_or_insert(error);
        }
    }
    // Flush removals even when a later file could not be processed. Retry the
    // flush on the next sweep even if the removed files are already gone.
    let child = dir.join(".purge");
    if let Err(error) = sync_parent(&child)
        && error.kind() != io::ErrorKind::NotFound
    {
        first_error.get_or_insert_with(|| io_at(dir)(error));
    }
    first_error.map_or(Ok(()), Err)
}
