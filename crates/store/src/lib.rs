//! SQLite storage for what a node has accepted.
//!
//! A [`Log`] stores a checkpoint and its append-only tail in one SQLite database.
//! A checkpoint is one value and a set of keyed rows; a new checkpoint
//! replaces the value and changes only the rows it names. The records and
//! rows are opaque here: the daemon stores the canonical encoding of what its
//! node accepted, its replica state, and one row per held entry. SQLite
//! supplies atomic, durable appends and the recovery of an interrupted one.
//! The checkpoint value is stored compressed with zstd; rows and records
//! are stored as given.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

mod backup;

pub use backup::copy;

/// Version of the database layout and of the records in it, kept in
/// SQLite's `user_version`.
pub const VERSION: u32 = 20;

/// Oldest version [`Log::open_upgrading`] brings to [`VERSION`]. A change
/// of [`VERSION`] adds a step to [`step`] and keeps this value, so that
/// every database written since this version stays readable.
pub const OLDEST: u32 = 17;

/// Bytes of write-ahead log kept on disk after SQLite resets it.
const WAL_LIMIT: u64 = 1 << 20;

/// zstd level of the checkpoint value.
const LEVEL: i32 = 3;

/// Storage failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database could not be read or written.
    #[error("{path}: {source}")]
    Sqlite {
        /// The database file.
        path: PathBuf,
        /// The failure.
        source: rusqlite::Error,
    },
    /// The file could not be created.
    #[error("{path}: {source}")]
    Io {
        /// The database file.
        path: PathBuf,
        /// The failure.
        source: std::io::Error,
    },
    /// The database was written by another version of this software.
    #[error("{path} has format version {found}; this version reads {VERSION}")]
    Version {
        /// The database file.
        path: PathBuf,
        /// The version found.
        found: u32,
    },
    /// The database could not be brought to the current version. It is
    /// left as it was.
    #[error("{path} could not be upgraded from format version {from}: {detail}")]
    Upgrade {
        /// The database file.
        path: PathBuf,
        /// The version the failed step started from.
        from: u32,
        /// Why the step failed.
        detail: String,
    },
    /// A live reader is preventing write-ahead log truncation.
    #[error("{0} is busy during compaction")]
    Busy(PathBuf),
    /// The database fails SQLite's integrity check.
    #[error("{path} is damaged: {detail}")]
    Damaged {
        /// The database file.
        path: PathBuf,
        /// What the check reported.
        detail: String,
    },
}

/// A checkpoint and the records appended after it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// The latest checkpoint, if one has been written.
    pub checkpoint: Option<Vec<u8>>,
    /// The checkpoint's rows, as key and value, in key order.
    pub rows: Vec<(Vec<u8>, Vec<u8>)>,
    /// Records in append order.
    pub records: Vec<Vec<u8>>,
}

/// A change a checkpoint makes to one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change<'a> {
    /// Stores the value under the key, replacing any earlier one.
    Put(&'a [u8], &'a [u8]),
    /// Removes the row with the key, if there is one.
    Delete(&'a [u8]),
}

/// Durable checkpoint and append-only records.
pub struct Log {
    path: PathBuf,
    connection: Connection,
}

/// The contents of a database of version `from`, rewritten for the next
/// version by [`Log::open_upgrading`]'s caller, or why they cannot be.
pub type Upgrade<'a> = &'a mut dyn FnMut(u32, Contents) -> Result<Contents, String>;

/// Suffix of the copy [`Log::open_upgrading`] keeps of a database of
/// version `from` before it changes it.
pub fn backup_suffix(from: u32) -> String {
    format!(".v{from}")
}

/// The version of the database at `path`, read without changing it and
/// while another process may have it open. `None`: no file, or an empty
/// one. Fails for a file that is no database and for a version outside
/// [`OLDEST`]`..=`[`VERSION`].
pub fn inspect(path: &Path) -> Result<Option<u32>, Error> {
    let sqlite = |source| Error::Sqlite {
        path: path.to_owned(),
        source,
    };
    if !path.exists() {
        return Ok(None);
    }
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(sqlite)?;
    let Some(found) = format_version(&connection).map_err(sqlite)? else {
        return Ok(None);
    };
    if !(OLDEST..=VERSION).contains(&found) {
        return Err(Error::Version {
            path: path.to_owned(),
            found,
        });
    }
    Ok(Some(found))
}

fn format_version(connection: &Connection) -> rusqlite::Result<Option<u32>> {
    let found = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let empty = found == 0
        && connection.query_row("SELECT count(*) = 0 FROM sqlite_master", [], |row| {
            row.get(0)
        })?;
    Ok((!empty).then_some(found))
}

/// Brings a database of version `from` to version `from + 1` inside
/// `transaction`: reads its contents in the old layout, changes the layout,
/// has `upgrade` rewrite the contents, and stores them in the new layout.
///
/// A new [`VERSION`] adds an arm here. An arm reads with the SQL of its own
/// version, never with code that later versions change.
fn step(
    transaction: &rusqlite::Transaction<'_>,
    from: u32,
    upgrade: Upgrade<'_>,
) -> Result<(), String> {
    let sqlite = |error: rusqlite::Error| error.to_string();
    match from {
        // 17: the checkpoint is one uncompressed value that holds every
        // entry. 18: the value is compressed and entries are rows.
        17 => {
            let checkpoint: Option<Vec<u8>> = transaction
                .query_row("SELECT contents FROM checkpoint WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(sqlite)?;
            let records = {
                let mut statement = transaction
                    .prepare("SELECT record FROM records ORDER BY position")
                    .map_err(sqlite)?;
                let rows = statement
                    .query_map([], |row| row.get::<_, Vec<u8>>(0))
                    .map_err(sqlite)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)?
            };
            let contents = upgrade(
                from,
                Contents {
                    checkpoint,
                    rows: Vec::new(),
                    records,
                },
            )?;
            transaction
                .execute_batch(
                    "CREATE TABLE rows (
                         key BLOB PRIMARY KEY,
                         value BLOB NOT NULL
                     ) STRICT;
                     DELETE FROM checkpoint;
                     DELETE FROM records;",
                )
                .map_err(sqlite)?;
            if let Some(value) = &contents.checkpoint {
                let compressed =
                    zstd::bulk::compress(value, LEVEL).map_err(|error| error.to_string())?;
                transaction
                    .execute(
                        "INSERT INTO checkpoint (id, contents) VALUES (1, ?1)",
                        [compressed],
                    )
                    .map_err(sqlite)?;
            }
            let mut row = transaction
                .prepare("INSERT INTO rows (key, value) VALUES (?1, ?2)")
                .map_err(sqlite)?;
            for (key, value) in &contents.rows {
                row.execute([key, value]).map_err(sqlite)?;
            }
            let mut record = transaction
                .prepare("INSERT INTO records (record) VALUES (?1)")
                .map_err(sqlite)?;
            for bytes in &contents.records {
                record.execute([bytes]).map_err(sqlite)?;
            }
            Ok(())
        }
        // 19: records and rows may hold envelopes of the forward version.
        // The layout is that of 18 and what 18 stored reads as it is.
        18 => Ok(()),
        // 20: records and checkpoint rows may carry local arrival times
        // and envelopes with operators. Earlier bytes keep their meaning.
        19 => Ok(()),
        _ => Err("this build holds no upgrade from that version".to_owned()),
    }
}

impl Log {
    /// As [`Log::open`], after bringing a database of a version from
    /// [`OLDEST`] on to [`VERSION`].
    ///
    /// Each version is one step and one transaction: the layout changes
    /// here, and `upgrade` rewrites what the caller stored, given the
    /// version the step starts from. A step that fails leaves the database
    /// at the version it had. Before the first step the database is copied
    /// beside itself, under its name and [`backup_suffix`], readable by the
    /// user only. A matching copy left by an interrupted upgrade is
    /// reused; a conflicting copy stops the upgrade.
    pub fn open_upgrading(path: &Path, upgrade: Upgrade<'_>) -> Result<(Self, Contents), Error> {
        let sqlite = |source| Error::Sqlite {
            path: path.to_owned(),
            source,
        };
        if let Some(found) = inspect(path)?.filter(|found| *found < VERSION) {
            let mut connection = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(sqlite)?;
            let detail: String = connection
                .query_row("PRAGMA quick_check", [], |row| row.get(0))
                .map_err(sqlite)?;
            if detail != "ok" {
                return Err(Error::Damaged {
                    path: path.to_owned(),
                    detail,
                });
            }
            backup::before_upgrade(&connection, path, found)?;
            for from in found..VERSION {
                let failed = |detail| Error::Upgrade {
                    path: path.to_owned(),
                    from,
                    detail,
                };
                let transaction = connection.transaction().map_err(sqlite)?;
                step(&transaction, from, upgrade).map_err(failed)?;
                transaction
                    .execute_batch(&format!("PRAGMA user_version = {}", from + 1))
                    .map_err(sqlite)?;
                transaction.commit().map_err(sqlite)?;
            }
        }
        Self::open(path)
    }

    /// Opens the log at `path`, creating it readable by the user only, and
    /// returns its checkpoint and tail. A database of another version than
    /// [`VERSION`] is refused.
    pub fn open(path: &Path) -> Result<(Self, Contents), Error> {
        let sqlite = |source| Error::Sqlite {
            path: path.to_owned(),
            source,
        };
        if !path.exists() {
            // SQLite gives its write-ahead log the mode of the database.
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(path).map_err(|source| Error::Io {
                path: path.to_owned(),
                source,
            })?;
        }
        let mut connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(sqlite)?;
        // A file that is no database fails here.
        if let Some(found) = format_version(&connection).map_err(sqlite)?
            && found != VERSION
        {
            return Err(Error::Version {
                path: path.to_owned(),
                found,
            });
        }
        // A commit returns once the record is on the device.
        connection
            .execute_batch(&format!(
                "PRAGMA auto_vacuum = INCREMENTAL;
                 PRAGMA journal_mode = WAL;
                 PRAGMA journal_size_limit = {WAL_LIMIT};
                 PRAGMA synchronous = FULL;
                 CREATE TABLE IF NOT EXISTS checkpoint (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     contents BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS rows (
                     key BLOB PRIMARY KEY,
                     value BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS records (
                     position INTEGER PRIMARY KEY AUTOINCREMENT,
                     record BLOB NOT NULL
                 ) STRICT;
                 PRAGMA user_version = {VERSION};"
            ))
            .map_err(sqlite)?;
        let detail: String = connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(sqlite)?;
        if detail != "ok" {
            return Err(Error::Damaged {
                path: path.to_owned(),
                detail,
            });
        }
        let transaction = connection.transaction().map_err(sqlite)?;
        let records = {
            let mut statement = transaction
                .prepare("SELECT record FROM records ORDER BY position")
                .map_err(sqlite)?;
            let rows = statement
                .query_map([], |row| row.get::<_, Vec<u8>>(0))
                .map_err(sqlite)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)?
        };
        let compressed: Option<Vec<u8>> = transaction
            .query_row("SELECT contents FROM checkpoint WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(sqlite)?;
        let checkpoint = compressed
            .map(|bytes| zstd::decode_all(bytes.as_slice()))
            .transpose()
            .map_err(|error| Error::Damaged {
                path: path.to_owned(),
                detail: format!("checkpoint: {error}"),
            })?;
        let rows = {
            let mut statement = transaction
                .prepare("SELECT key, value FROM rows ORDER BY key")
                .map_err(sqlite)?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(sqlite)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)?
        };
        transaction.commit().map_err(sqlite)?;
        let log = Self {
            path: path.to_owned(),
            connection,
        };
        Ok((
            log,
            Contents {
                checkpoint,
                rows,
                records,
            },
        ))
    }

    /// Appends records in one transaction: all of them are stored, or, if
    /// the process stops first, none.
    pub fn append<'a>(&mut self, records: impl IntoIterator<Item = &'a [u8]>) -> Result<(), Error> {
        let path = self.path.clone();
        let sqlite = move |source| Error::Sqlite {
            path: path.clone(),
            source,
        };
        let transaction = self.connection.transaction().map_err(&sqlite)?;
        {
            let mut insert = transaction
                .prepare_cached("INSERT INTO records (record) VALUES (?1)")
                .map_err(&sqlite)?;
            for record in records {
                insert.execute([record]).map_err(&sqlite)?;
            }
        }
        transaction.commit().map_err(&sqlite)
    }

    /// Replaces the checkpoint value, applies `changes` to its rows in
    /// order, and discards the tail, in one durable transaction. The caller
    /// supplies a checkpoint that already includes the tail. Rows that
    /// `changes` does not name are kept.
    pub fn checkpoint<'a>(
        &mut self,
        bytes: &[u8],
        changes: impl IntoIterator<Item = Change<'a>>,
    ) -> Result<(), Error> {
        let path = self.path.clone();
        let sqlite = |source| Error::Sqlite {
            path: path.clone(),
            source,
        };
        let compressed = zstd::bulk::compress(bytes, LEVEL).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        let transaction = self.connection.transaction().map_err(&sqlite)?;
        transaction
            .execute(
                "INSERT INTO checkpoint (id, contents) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET contents = excluded.contents",
                [compressed],
            )
            .map_err(&sqlite)?;
        {
            let mut put = transaction
                .prepare_cached(
                    "INSERT INTO rows (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )
                .map_err(&sqlite)?;
            let mut delete = transaction
                .prepare_cached("DELETE FROM rows WHERE key = ?1")
                .map_err(&sqlite)?;
            for change in changes {
                match change {
                    Change::Put(key, value) => put.execute([key, value]),
                    Change::Delete(key) => delete.execute([key]),
                }
                .map_err(&sqlite)?;
            }
        }
        transaction
            .execute("DELETE FROM records", [])
            .map_err(&sqlite)?;
        transaction.commit().map_err(&sqlite)
    }

    /// Reclaims unused database pages and truncates its write-ahead log.
    pub fn compact(&self) -> Result<(), Error> {
        let sqlite = |source| Error::Sqlite {
            path: self.path.clone(),
            source,
        };
        {
            let mut vacuum = self
                .connection
                .prepare("PRAGMA incremental_vacuum")
                .map_err(&sqlite)?;
            let mut pages = vacuum.query([]).map_err(&sqlite)?;
            while pages.next().map_err(&sqlite)?.is_some() {}
        }
        let busy: bool = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(sqlite)?;
        if busy {
            return Err(Error::Busy(self.path.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database as version 17 wrote it.
    fn version_17(path: &Path, checkpoint: Option<&[u8]>, records: &[&[u8]]) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "PRAGMA auto_vacuum = INCREMENTAL;
                 PRAGMA journal_mode = WAL;
                 CREATE TABLE checkpoint (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     contents BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE records (
                     position INTEGER PRIMARY KEY AUTOINCREMENT,
                     record BLOB NOT NULL
                 ) STRICT;
                 PRAGMA user_version = 17;",
            )
            .unwrap();
        if let Some(value) = checkpoint {
            connection
                .execute(
                    "INSERT INTO checkpoint (id, contents) VALUES (1, ?1)",
                    [value],
                )
                .unwrap();
        }
        for record in records {
            connection
                .execute("INSERT INTO records (record) VALUES (?1)", [record])
                .unwrap();
        }
    }

    #[test]
    fn an_older_database_is_upgraded_once_and_a_copy_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        version_17(&path, Some(b"entries and state"), &[b"one", b"two"]);
        assert_eq!(inspect(&path).unwrap(), Some(17));
        assert!(matches!(
            Log::open(&path),
            Err(Error::Version { found: 17, .. })
        ));

        let mut steps = Vec::new();
        let (mut log, contents) = Log::open_upgrading(&path, &mut |from, mut held| {
            steps.push(from);
            assert_eq!(
                held.checkpoint.as_deref(),
                Some(b"entries and state".as_slice())
            );
            assert_eq!(held.records, [b"one".to_vec(), b"two".to_vec()]);
            held.checkpoint = Some(b"state".to_vec());
            held.rows = vec![(b"a".to_vec(), b"entry".to_vec())];
            Ok(held)
        })
        .unwrap();
        assert_eq!(steps, [17]);
        let expected = Contents {
            checkpoint: Some(b"state".to_vec()),
            rows: vec![(b"a".to_vec(), b"entry".to_vec())],
            records: vec![b"one".to_vec(), b"two".to_vec()],
        };
        assert_eq!(contents, expected);
        log.append([b"three".as_slice()]).unwrap();
        drop(log);

        // The database is current: nothing is upgraded again.
        assert_eq!(inspect(&path).unwrap(), Some(VERSION));
        let (_, contents) =
            Log::open_upgrading(&path, &mut |_, _| panic!("upgraded twice")).unwrap();
        assert_eq!(contents.records.len(), 3);

        // The copy is the database as it was.
        let backup = dir.path().join("journal.db.v17");
        assert_eq!(inspect(&backup).unwrap(), Some(17));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&backup).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let (_, contents) = Log::open_upgrading(&backup, &mut |_, held| Ok(held)).unwrap();
        assert_eq!(
            contents.checkpoint.as_deref(),
            Some(b"entries and state".as_slice())
        );
    }

    /// A database as version 18 wrote it.
    fn version_18(path: &Path, checkpoint: &[u8], rows: &[(&[u8], &[u8])], records: &[&[u8]]) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "PRAGMA auto_vacuum = INCREMENTAL;
                 PRAGMA journal_mode = WAL;
                 CREATE TABLE checkpoint (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     contents BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE rows (
                     key BLOB PRIMARY KEY,
                     value BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE records (
                     position INTEGER PRIMARY KEY AUTOINCREMENT,
                     record BLOB NOT NULL
                 ) STRICT;
                 PRAGMA user_version = 18;",
            )
            .unwrap();
        let compressed = zstd::bulk::compress(checkpoint, LEVEL).unwrap();
        connection
            .execute(
                "INSERT INTO checkpoint (id, contents) VALUES (1, ?1)",
                [compressed],
            )
            .unwrap();
        for (key, value) in rows {
            connection
                .execute(
                    "INSERT INTO rows (key, value) VALUES (?1, ?2)",
                    [key, value],
                )
                .unwrap();
        }
        for record in records {
            connection
                .execute("INSERT INTO records (record) VALUES (?1)", [record])
                .unwrap();
        }
    }

    #[test]
    fn a_version_18_database_is_read_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        version_18(&path, b"state", &[(b"a", b"entry")], &[b"one", b"two"]);
        let mut steps = Vec::new();
        let (_, contents) = Log::open_upgrading(&path, &mut |from, held| {
            steps.push(from);
            Ok(held)
        })
        .unwrap();
        // The step changes no layout and leaves what was stored to be read
        // as it is: the caller is not asked to rewrite it.
        assert!(steps.is_empty());
        assert_eq!(
            contents,
            Contents {
                checkpoint: Some(b"state".to_vec()),
                rows: vec![(b"a".to_vec(), b"entry".to_vec())],
                records: vec![b"one".to_vec(), b"two".to_vec()],
            }
        );
        assert_eq!(inspect(&path).unwrap(), Some(VERSION));
        assert_eq!(
            inspect(&dir.path().join("journal.db.v18")).unwrap(),
            Some(18)
        );
    }

    #[test]
    fn a_failed_upgrade_leaves_the_database_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        version_17(&path, Some(b"value"), &[b"one"]);
        let failed = Log::open_upgrading(&path, &mut |_, _| Err("not understood".into()));
        assert!(matches!(
            failed,
            Err(Error::Upgrade { from: 17, ref detail, .. }) if detail == "not understood"
        ));
        assert_eq!(inspect(&path).unwrap(), Some(17));
        let (_, contents) = Log::open_upgrading(&path, &mut |_, held| Ok(held)).unwrap();
        assert_eq!(contents.checkpoint.as_deref(), Some(b"value".as_slice()));
        assert_eq!(contents.records, [b"one".to_vec()]);
    }

    #[test]
    fn an_unrelated_backup_cannot_authorize_overwriting_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let backup = dir.path().join("journal.db.v17");
        let unrelated = dir.path().join("unrelated.db");
        version_17(&path, Some(b"kept"), &[b"one"]);
        version_17(&unrelated, Some(b"kept"), &[b"other"]);
        copy(&unrelated, &backup).unwrap();
        let original = std::fs::read(&path).unwrap();
        let conflicting = std::fs::read(&backup).unwrap();

        let opened = Log::open_upgrading(&path, &mut |_, _| panic!("upgrade ran"));
        assert!(matches!(opened, Err(Error::Upgrade { from: 17, .. })));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read(&backup).unwrap(), conflicting);
    }

    #[test]
    fn a_hard_link_is_not_a_journal_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let backup = dir.path().join("journal.db.v17");
        version_17(&path, None, &[b"one"]);
        std::fs::hard_link(&path, &backup).unwrap();

        let opened = Log::open_upgrading(&path, &mut |_, _| panic!("upgrade ran"));
        assert!(matches!(opened, Err(Error::Upgrade { from: 17, .. })));
        assert_eq!(inspect(&path).unwrap(), Some(17));
    }

    #[test]
    fn a_stamp_in_an_empty_database_is_respected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let version = VERSION + 1;
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        drop(db);
        let original = std::fs::read(&path).unwrap();

        assert!(matches!(inspect(&path), Err(Error::Version { found, .. }) if found == version));
        assert!(matches!(Log::open(&path), Err(Error::Version { found, .. }) if found == version));
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_backup_uses_the_exact_unix_path() {
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(std::ffi::OsStr::from_bytes(b"state-\xff"));
        let lossy = dir.path().join("state-\u{fffd}");
        std::fs::create_dir(&state).unwrap();
        std::fs::create_dir(&lossy).unwrap();
        let path = state.join("journal.db");
        version_17(&path, Some(b"value"), &[b"record"]);
        Log::open_upgrading(&path, &mut |_, held| Ok(held)).unwrap();
        let backup = state.join("journal.db.v17");
        assert_eq!(inspect(&backup).unwrap(), Some(17));
        assert_eq!(std::fs::read_dir(lossy).unwrap().count(), 0);
    }

    #[test]
    fn versions_outside_the_upgrade_range_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for version in [OLDEST - 1, VERSION + 1] {
            let path = dir.path().join(format!("{version}.db"));
            version_17(&path, None, &[]);
            Connection::open(&path)
                .unwrap()
                .execute_batch(&format!("PRAGMA user_version = {version}"))
                .unwrap();
            assert!(matches!(
                inspect(&path),
                Err(Error::Version { found, .. }) if found == version
            ));
            let opened = Log::open_upgrading(&path, &mut |_, held| Ok(held));
            assert!(matches!(
                opened,
                Err(Error::Version { found, .. }) if found == version
            ));
        }
        assert_eq!(inspect(&dir.path().join("absent.db")).unwrap(), None);
    }

    #[test]
    fn records_are_kept_in_order_across_openings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let (mut log, held) = Log::open(&path).unwrap();
        assert!(held.records.is_empty());
        log.append([b"one".as_slice(), b"two"]).unwrap();
        log.append([b"".as_slice()]).unwrap();
        log.append(std::iter::empty()).unwrap();
        drop(log);
        let (mut log, held) = Log::open(&path).unwrap();
        assert_eq!(held.records, [b"one".to_vec(), b"two".to_vec(), Vec::new()]);
        log.append([b"three".as_slice()]).unwrap();
        drop(log);
        assert_eq!(Log::open(&path).unwrap().1.records.len(), 4);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn checkpoint_replaces_the_tail_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checkpoint.db");
        let (mut log, contents) = Log::open(&path).unwrap();
        assert_eq!(contents, Contents::default());
        log.append([b"old".as_slice()]).unwrap();
        log.checkpoint(b"checkpoint 1", []).unwrap();
        log.append([b"new".as_slice()]).unwrap();
        log.compact().unwrap();
        drop(log);
        let (mut log, contents) = Log::open(&path).unwrap();
        assert_eq!(
            contents.checkpoint.as_deref(),
            Some(b"checkpoint 1".as_slice())
        );
        assert_eq!(contents.records, [b"new".to_vec()]);
        log.checkpoint(b"checkpoint 2", []).unwrap();
        drop(log);
        let (_, contents) = Log::open(&path).unwrap();
        assert_eq!(
            contents.checkpoint.as_deref(),
            Some(b"checkpoint 2".as_slice())
        );
        assert!(contents.records.is_empty());
    }

    #[test]
    fn compact_reclaims_pages_after_history_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("compact.db");
        let (mut log, _) = Log::open(&path).unwrap();
        let old = noise(512 * 1024);
        log.checkpoint(&old, [Change::Put(b"row", &old)]).unwrap();
        log.compact().unwrap();
        let before = std::fs::metadata(&path).unwrap().len();
        log.checkpoint(b"retained", [Change::Delete(b"row")])
            .unwrap();
        log.compact().unwrap();
        let after = std::fs::metadata(&path).unwrap().len();
        assert!(before >= 2 * (old.len() as u64));
        assert!(after < before / 4, "{before} bytes before, {after} after");
        assert_eq!(Log::open(&path).unwrap().1.checkpoint.unwrap(), b"retained");
    }

    /// Incompressible bytes from a fixed seed.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()[0]
            })
            .collect()
    }

    #[test]
    fn the_checkpoint_value_is_stored_compressed_and_read_back_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("compressed.db");
        let (mut log, _) = Log::open(&path).unwrap();
        let repetitive: Vec<u8> = (0..64 * 1024).map(|i| (i % 34) as u8).collect();
        log.checkpoint(&repetitive, []).unwrap();
        let stored: i64 = log
            .connection
            .query_row("SELECT length(contents) FROM checkpoint", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(
            stored < (repetitive.len() / 10) as i64,
            "{stored} bytes stored"
        );
        drop(log);
        let (mut log, contents) = Log::open(&path).unwrap();
        assert_eq!(contents.checkpoint.unwrap(), repetitive);
        for value in [Vec::new(), noise(1), noise(100_000)] {
            log.checkpoint(&value, []).unwrap();
            drop(log);
            let (reopened, contents) = Log::open(&path).unwrap();
            assert_eq!(contents.checkpoint.unwrap(), value);
            log = reopened;
        }
    }

    #[test]
    fn a_checkpoint_that_does_not_decompress_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("damaged.db");
        let (mut log, _) = Log::open(&path).unwrap();
        log.checkpoint(b"state", []).unwrap();
        log.connection
            .execute("UPDATE checkpoint SET contents = x'00010203'", [])
            .unwrap();
        drop(log);
        assert!(matches!(Log::open(&path), Err(Error::Damaged { .. })));
    }

    #[test]
    fn rows_change_only_where_a_checkpoint_names_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rows.db");
        let (mut log, _) = Log::open(&path).unwrap();
        log.checkpoint(
            b"state 1",
            [
                Change::Put(b"b", b"two"),
                Change::Put(b"a", b"one"),
                Change::Put(b"c", b"three"),
            ],
        )
        .unwrap();
        log.append([b"tail".as_slice()]).unwrap();
        drop(log);
        let (mut log, contents) = Log::open(&path).unwrap();
        assert_eq!(
            contents.rows,
            [
                (b"a".to_vec(), b"one".to_vec()),
                (b"b".to_vec(), b"two".to_vec()),
                (b"c".to_vec(), b"three".to_vec()),
            ]
        );
        assert_eq!(contents.records, [b"tail".to_vec()]);
        log.checkpoint(
            b"state 2",
            [
                Change::Put(b"b", b"TWO"),
                Change::Delete(b"c"),
                Change::Delete(b"absent"),
                Change::Put(b"d", b""),
            ],
        )
        .unwrap();
        drop(log);
        let (_, contents) = Log::open(&path).unwrap();
        assert_eq!(contents.checkpoint.as_deref(), Some(b"state 2".as_slice()));
        assert_eq!(
            contents.rows,
            [
                (b"a".to_vec(), b"one".to_vec()),
                (b"b".to_vec(), b"TWO".to_vec()),
                (b"d".to_vec(), Vec::new()),
            ]
        );
        assert!(contents.records.is_empty());
    }

    #[test]
    fn a_checkpoint_writes_only_the_rows_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pages.db");
        let (mut log, _) = Log::open(&path).unwrap();
        let value = vec![0xAA; 4096];
        let keys: Vec<[u8; 4]> = (0u32..256).map(u32::to_be_bytes).collect();
        log.checkpoint(b"", keys.iter().map(|key| Change::Put(key, &value)))
            .unwrap();
        log.compact().unwrap();
        let changes = |log: &Log| -> i64 {
            log.connection
                .query_row("SELECT total_changes()", [], |row| row.get(0))
                .unwrap()
        };
        let before = changes(&log);
        log.checkpoint(b"next", [Change::Put(b"new", b"row")])
            .unwrap();
        // The value, the one row, and the empty tail.
        assert_eq!(changes(&log) - before, 2);
        log.compact().unwrap();
        let wal = dir.path().join("pages.db-wal");
        assert!(std::fs::metadata(&wal).map_or(0, |m| m.len()) <= WAL_LIMIT);
    }

    #[test]
    fn other_versions_and_other_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let (log, _) = Log::open(&path).unwrap();
        log.connection
            .execute_batch("PRAGMA user_version = 99")
            .unwrap();
        drop(log);
        assert!(matches!(
            Log::open(&path),
            Err(Error::Version { found: 99, .. })
        ));
        let other = dir.path().join("other.db");
        std::fs::write(
            &other,
            b"airc-journal 2\nnot a database, and long enough to be read as one page header",
        )
        .unwrap();
        assert!(matches!(Log::open(&other), Err(Error::Sqlite { .. })));
    }

    #[test]
    fn a_transaction_left_open_stores_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        let (mut log, _) = Log::open(&path).unwrap();
        log.append([b"kept".as_slice()]).unwrap();
        // As a process that stops between the insert and the commit.
        let transaction = log.connection.transaction().unwrap();
        transaction
            .execute(
                "INSERT INTO records (record) VALUES (?1)",
                [b"lost".as_slice()],
            )
            .unwrap();
        std::mem::forget(transaction);
        drop(log);
        assert_eq!(Log::open(&path).unwrap().1.records, [b"kept".to_vec()]);
    }
}
