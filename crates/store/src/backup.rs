//! Consistent SQLite copies for migration and rehearsal.

use std::fs;
use std::io;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use tempfile::NamedTempFile;

use super::{Error, backup_suffix, format_version};

/// Writes a consistent copy of `path` to `to`, readable by the user only.
/// The source may be open for writing. Replaces `to` in one rename.
pub fn copy(path: &Path, to: &Path) -> Result<(), Error> {
    stage_copy(path, to)?
        .persist(to)
        .map_err(|error| io_at(to)(error.error))?;
    sync_directory(to).map_err(io_at(to))
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

fn stage_copy(path: &Path, backup: &Path) -> Result<NamedTempFile, Error> {
    let dir = parent(backup);
    let file = NamedTempFile::new_in(dir).map_err(io_at(dir))?;
    #[cfg(unix)]
    let destination = rusqlite::types::ToSqlOutput::Borrowed(rusqlite::types::ValueRef::Text(
        std::os::unix::ffi::OsStrExt::as_bytes(file.path().as_os_str()),
    ));
    #[cfg(not(unix))]
    let destination = file.path().to_str().ok_or_else(|| {
        io_at(file.path())(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid SQLite path",
        ))
    })?;
    let sqlite = |source| Error::Sqlite {
        path: path.to_owned(),
        source,
    };
    // SQLite copies both the database and any committed write-ahead log.
    read_only(path)
        .and_then(|source| source.execute("VACUUM INTO ?1", [destination]))
        .map_err(sqlite)?;
    file.as_file().sync_all().map_err(io_at(file.path()))?;
    Ok(file)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(parent(path))?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(super) fn before_upgrade(source: &Connection, path: &Path, version: u32) -> Result<(), Error> {
    let mut name = path.as_os_str().to_owned();
    name.push(backup_suffix(version));
    let backup = Path::new(&name);
    if !backup.try_exists().map_err(io_at(backup))? {
        match stage_copy(path, backup)?.persist_noclobber(backup) {
            Ok(_) => return sync_directory(backup).map_err(io_at(backup)),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_at(backup)(error.error)),
        }
    }
    let metadata = fs::symlink_metadata(backup).map_err(io_at(backup))?;
    let private = metadata.is_file();
    #[cfg(unix)]
    let private =
        private && std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 == 0;
    if private
        && !same_file::is_same_file(path, backup).map_err(io_at(backup))?
        && verifiable_copy(source, backup, version).unwrap_or(false)
    {
        return sync_directory(backup).map_err(io_at(backup));
    }
    Err(Error::Upgrade {
        path: path.to_owned(),
        from: version,
        detail: format!(
            "{} already exists and is not a private copy of this journal",
            backup.display()
        ),
    })
}

fn verifiable_copy(source: &Connection, path: &Path, version: u32) -> rusqlite::Result<bool> {
    let backup = read_only(path)?;
    let detail: String = backup.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if detail != "ok" || format_version(&backup)? != Some(version) {
        return Ok(false);
    }
    let queries = [
        "SELECT id, contents FROM checkpoint ORDER BY id",
        "SELECT position, record FROM records ORDER BY position",
    ];
    for sql in queries {
        if !same_rows(source, &backup, sql)? {
            return Ok(false);
        }
    }
    // Version 17 keeps entries inside the checkpoint value.
    Ok(version == 17 || same_rows(source, &backup, "SELECT key, value FROM rows ORDER BY key")?)
}

fn same_rows(left: &Connection, right: &Connection, sql: &str) -> rusqlite::Result<bool> {
    let mut left = left.prepare(sql)?;
    let mut right = right.prepare(sql)?;
    let columns = left.column_count();
    let mut left = left.query([])?;
    let mut right = right.query([])?;
    loop {
        match (left.next()?, right.next()?) {
            (Some(a), Some(b)) => {
                for column in 0..columns {
                    if a.get_ref(column)? != b.get_ref(column)? {
                        return Ok(false);
                    }
                }
            }
            (None, None) => return Ok(true),
            _ => return Ok(false),
        }
    }
}

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}
