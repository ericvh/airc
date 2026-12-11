//! File operations shared by the journal store, state files, and clients.

use std::fs::{self, Metadata};
use std::io::{self, Write};
use std::path::Path;

/// The directory that holds `path`: `.` for a bare file name.
pub fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Writes `bytes` beside `path` before publishing the complete file. Any
/// existing destination, including a symbolic link, is preserved.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(parent(path))?;
    file.write_all(bytes)?;
    file.persist_noclobber(path)
        .map(drop)
        .map_err(|error| error.error)
}

/// Flushes the directory that holds `path` to the device, so that a file
/// created or renamed there survives a power loss. Windows offers no
/// directory flush; there this does nothing.
pub fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(parent(path))?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Whether `metadata` grants no access to the group or to others. Always
/// true on Windows, which has no Unix mode.
pub fn owner_only(metadata: &Metadata) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 == 0;
    #[cfg(not(unix))]
    {
        let _ = metadata;
        true
    }
}

/// Whether the files at `a` and `b` are both readable and hold the same
/// bytes. Files of different lengths are not read.
pub fn same_bytes(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| fs::metadata(path).map(|metadata| metadata.len()).ok();
    length(a).is_some_and(|size| length(b) == Some(size))
        && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether `path` is a regular file, not a symbolic link, that grants no
/// access to the group or to others: a usable private upgrade backup.
pub fn private_file(path: &Path) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(metadata.is_file() && owner_only(&metadata))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn writes_complete_bytes_without_replacing_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new file");
        write_new(&path, b"contents\0here").unwrap();
        let error = write_new(&path, b"replacement").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"contents\0here");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_save_through_a_dangling_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("missing target");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let error = write_new(&link, b"contents").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn private_file_needs_a_regular_file_of_mode_0600() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("backup");
        fs::write(&file, b"x").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(private_file(&file).unwrap());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(!private_file(&file).unwrap());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(!private_file(&link).unwrap());
        assert!(!private_file(dir.path()).unwrap());
        sync_parent(&file).unwrap();
        sync_parent(Path::new("relative")).unwrap();
    }
}
