//! File input and output shared by commands that send or save data.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use crate::output::{Failure, failure};

/// Reads at most `limit` bytes of the file at `path`. `what` names the
/// file in the read error; `too_large` is the error for a longer file.
pub(crate) fn read_bounded(
    path: &Path,
    limit: usize,
    what: &str,
    too_large: &str,
) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| failure("invalid_argument", format!("cannot read {what}: {e}")))?;
    if bytes.len() > limit {
        return Err(failure("invalid_argument", too_large));
    }
    Ok(bytes)
}

/// Decodes the hexadecimal `data` of `size` bytes that the daemon sent and
/// writes it to a new file at `path`. `what` names the data in errors.
pub(crate) fn save_hex(path: &Path, data: &str, size: u64, what: &str) -> Result<(), Failure> {
    let bytes = airc_daemon::text::unhex(data)
        .filter(|bytes| bytes.len() as u64 == size)
        .ok_or_else(|| failure("connection_failed", format!("unexpected {what} data")))?;
    write_new(path, &bytes)
        .map_err(|error| failure("invalid_argument", format!("cannot save {what}: {error}")))
}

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
