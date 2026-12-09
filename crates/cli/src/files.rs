//! File input and output shared by commands that send or save data.

use std::io::{self, Write};
use std::path::Path;

use airc_api::attachment::ReadError;
use serde_json::Value;

use crate::output::{Failure, failure};

/// Reads at most `limit` bytes of the file at `path`. `what` names the
/// file in the read error; `too_large` is the error for a longer file.
pub(crate) fn read_bounded(
    path: &Path,
    limit: usize,
    what: &str,
    too_large: &str,
) -> Result<Vec<u8>, Failure> {
    airc_api::attachment::read_bounded(path, limit).map_err(|error| match error {
        ReadError::Io(e) => failure("invalid_argument", format!("cannot read {what}: {e}")),
        ReadError::TooLarge { .. } => failure("invalid_argument", too_large),
    })
}

/// Decodes the hexadecimal `data` of `size` bytes that the daemon sent and
/// writes it to a new file at `path`. `what` names the data in errors.
pub(crate) fn save_hex(path: &Path, data: &str, size: u64, what: &str) -> Result<(), Failure> {
    let bytes = airc_api::text::unhex(data)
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

/// Reads the file at `path` of at most `limit` bytes. `what` names the file
/// in errors.
pub(crate) fn read_limited(path: &Path, limit: usize, what: &str) -> Result<Vec<u8>, Failure> {
    read_bounded(path, limit, what, &format!("{what} exceeds {limit} bytes"))
}

/// [`read_limited`] in hexadecimal, as a request carries it.
pub(crate) fn read_limited_hex(path: &Path, limit: usize, what: &str) -> Result<String, Failure> {
    read_limited(path, limit, what).map(|bytes| airc_api::text::hex(&bytes))
}

/// Writes `bytes` to a new file at `path`. Returns the path as shown.
pub(crate) fn save_new(path: &Path, bytes: &[u8], what: &str) -> Result<String, Failure> {
    write_new(path, bytes)
        .map_err(|error| failure("invalid_argument", format!("cannot save {what}: {error}")))?;
    Ok(path.display().to_string())
}

/// Decodes the hexadecimal `hex` that the daemon sent and writes it to a new
/// file at `path`. Returns the path as shown.
pub(crate) fn save_new_hex(path: &Path, hex: &str, what: &str) -> Result<String, Failure> {
    let bytes = airc_api::text::unhex(hex)
        .ok_or_else(|| failure("connection_failed", format!("unexpected {what} data")))?;
    save_new(path, &bytes, what)
}

/// Saves the hexadecimal field `field` of `value` to a new file at `to` and
/// replaces the field with `file`, the path as shown, which it returns.
pub(crate) fn to_file(
    value: &mut Value,
    field: &str,
    to: &Path,
    what: &str,
) -> Result<String, Failure> {
    let hex = value[field]
        .as_str()
        .ok_or_else(|| failure("connection_failed", format!("unexpected {what} data")))?;
    let file = save_new_hex(to, hex, what)?;
    value.as_object_mut().map(|object| object.remove(field));
    value["file"] = file.clone().into();
    Ok(file)
}
