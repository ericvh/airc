//! Shared locking and backup publication for local file upgrades.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use serde::Deserialize;
use zeroize::Zeroizing;

use super::{Error, io_at, replace, stage};

#[derive(Deserialize)]
struct Version {
    version: u32,
}

/// The `version` field of the JSON file at `path`. A version above
/// `supported` is refused with [`Error::NewerVersion`].
pub fn version_of_json(path: &Path, bytes: &[u8], supported: u32) -> Result<u32, Error> {
    let Version { version } =
        serde_json::from_slice(bytes).map_err(|_| Error::Malformed(path.to_owned()))?;
    if version > supported {
        return Err(Error::NewerVersion {
            path: path.to_owned(),
            found: version,
            supported,
        });
    }
    Ok(version)
}

/// Opens a stable advisory lock file and holds an exclusive lock until the
/// returned file closes. Writers pass the same lock path before reading.
pub fn lock(path: &Path) -> Result<File, Error> {
    let file = open_lock(path).map_err(io_at(path))?;
    file.lock().map_err(io_at(path))?;
    Ok(file)
}

/// Opens the lock file at `path`, creating it with mode 0600, without
/// taking the lock.
pub fn open_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Preserves `original` in a private `path.vN` file before replacing `path`.
/// The caller holds the owning writer lock from the original read through
/// replacement. An identical backup left by an interrupted upgrade is reused.
pub fn replace_upgraded(
    path: &Path,
    version: u32,
    original: &[u8],
    updated: &[u8],
) -> Result<(), Error> {
    let mut backup = path.as_os_str().to_owned();
    backup.push(format!(".v{version}"));
    let backup = Path::new(&backup);
    match stage(backup, original)?.persist_noclobber(backup) {
        Ok(_) => {}
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            check_backup(backup, original)?;
        }
        Err(error) => return Err(io_at(backup)(error.error)),
    }
    crate::files::sync_parent(backup).map_err(io_at(backup))?;
    replace(path, updated)
}

fn check_backup(path: &Path, original: &[u8]) -> Result<(), Error> {
    if crate::files::private_file(path).map_err(io_at(path))?
        && Zeroizing::new(fs::read(path).map_err(io_at(path))?).as_slice() == original
    {
        return Ok(());
    }
    Err(io_at(path)(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "upgrade backup already exists and is not a private copy of the original",
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflicting_backup_blocks_the_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let backup = dir.path().join("state.json.v1");
        replace(&path, b"old").unwrap();
        replace(&backup, b"conflict").unwrap();
        assert!(replace_upgraded(&path, 1, b"old", b"new").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(fs::read(&backup).unwrap(), b"conflict");
    }

    #[test]
    fn an_interrupted_upgrade_reuses_the_original_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let backup = dir.path().join("state.json.v1");
        replace(&path, b"old").unwrap();
        replace(&backup, b"old").unwrap();
        replace_upgraded(&path, 1, b"old", b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(&backup).unwrap(), b"old");
    }
}
