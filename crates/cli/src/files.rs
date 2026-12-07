//! File output shared by commands that save downloaded data.

use std::io::{self, Write};
use std::path::Path;

/// Writes a complete new file in the destination directory and preserves any
/// file that already occupies the destination path.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    temporary
        .persist_noclobber(path)
        .map(drop)
        .map_err(|error| error.error)
}
