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

/// Version of the database layout and of the records in it, kept in
/// SQLite's `user_version`. A database of another version is refused.
pub const VERSION: u32 = 18;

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

impl Log {
    /// Opens the log at `path`, creating it readable by the user only, and
    /// returns its checkpoint and tail.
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
        let found: u32 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(sqlite)?;
        let tables: u32 = connection
            .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))
            .map_err(sqlite)?;
        if tables > 0 && found != VERSION {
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
