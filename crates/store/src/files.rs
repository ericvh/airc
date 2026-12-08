//! File checks and directory flushes that the store and the daemon's state
//! files share.

use std::fs::{self, Metadata};
use std::io;
use std::path::Path;

/// The directory that holds `path`: `.` for a bare file name.
pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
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

/// Whether `path` is a regular file, not a symbolic link, that grants no
/// access to the group or to others: a usable private upgrade backup.
pub fn private_file(path: &Path) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(metadata.is_file() && owner_only(&metadata))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
