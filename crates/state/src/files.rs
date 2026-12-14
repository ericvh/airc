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

const TEMPORARY: &str = ".tmp";

/// Whether the file name matches the generic temporary name used by
/// unpublished replacements. The name alone cannot establish ownership.
pub fn is_temporary_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| crate::staging::matches_name(name, TEMPORARY))
}

/// Lists regular files with generic temporary names, without opening them.
/// An active writer or another program may own any of these files.
pub fn temporary_files(dir: &Path) -> Result<Vec<String>, crate::Error> {
    let mut names = crate::staging::pending(dir, TEMPORARY)?;
    names.sort_unstable();
    Ok(names)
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

#[cfg(all(test, unix))]
#[test]
fn the_parent_of_a_bare_filename_can_be_flushed() {
    sync_parent(Path::new("relative")).unwrap();
}
