//! SQLite storage for what a node has accepted.
//!
//! A [`Log`] stores a checkpoint and its append-only tail in one SQLite database.
//! A checkpoint is one value and a set of keyed rows; a new checkpoint
//! replaces the value and changes only the rows it names. The records and
//! rows are opaque here: the daemon stores the canonical encoding of what its
//! node accepted, its replica state, and one row per held entry. SQLite
//! supplies atomic, durable appends and the recovery of an interrupted one.
//! The checkpoint value is stored as given, or compressed with zstd where
//! that saves at least an eighth of it, tagged with its encoding; rows and
//! records are stored as given. Deleted content is overwritten with zeros
//! (`secure_delete`), so a body a checkpoint replaces leaves the file once
//! the checkpoint and the following compaction are written.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension};

mod backup;

pub use backup::copy;

/// Version of the database layout and of the records in it, kept in
/// SQLite's `user_version`.
pub const VERSION: u32 = 41;

const PRIVATE_TABLE: &str = "CREATE TABLE IF NOT EXISTS private_state (
    key BLOB PRIMARY KEY,
    value BLOB NOT NULL
) STRICT;";

// SQLite specialises a bare LIMIT parameter and recompiles the cached
// statement after bindings are cleared. The limit is already a u16.
const PRIVATE_PAGE: &str = "SELECT key, CASE WHEN length(value) <= ?4 THEN value END
    FROM private_state WHERE key > ?1 AND length(key) = ?2
    ORDER BY key LIMIT CAST(?3 AS INTEGER)";

/// Oldest version [`Log::open_upgrading`] brings to [`VERSION`]. A change
/// of [`VERSION`] adds a step to [`step`] and keeps this value, so that
/// every database written since this version stays readable.
pub const OLDEST: u32 = 17;
/// The first version whose checkpoint state and tail
/// [`read_state_and_tail`] reads: journals that store owner histories.
pub const STATE_AND_TAIL_SINCE: u32 = 21;

/// Bytes of write-ahead log kept on disk after SQLite resets it.
const WAL_LIMIT: u64 = 1 << 20;

/// zstd level of the checkpoint value.
const LEVEL: i32 = 3;

/// The encoding of a checkpoint value stored as given.
const RAW: i64 = 0;
/// The encoding of a checkpoint value stored as a zstd frame: every value
/// before version 39.
const ZSTD: i64 = 1;

/// The length from which a checkpoint value is offered to zstd. A value
/// that zstd does not shrink by an eighth is stored as given, and the next
/// value is offered once it is twice as long.
pub const COMPRESS_FROM: usize = 4096;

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
    /// The database was written by another version of this software. It is
    /// left as it was.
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
    /// The database fails SQLite's integrity check, or its checkpoint value
    /// does not decompress.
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
#[cfg_attr(test, derive(Clone))]
pub struct Contents {
    /// The latest checkpoint, if one has been written.
    pub checkpoint: Option<Vec<u8>>,
    /// The checkpoint's rows, as key and value, in the byte order of the
    /// keys.
    pub rows: Vec<(Vec<u8>, Vec<u8>)>,
    /// Records in append order.
    pub records: Vec<Vec<u8>>,
}

/// A candidate from a bounded private-state scan.
pub struct PrivateRow<const WIDTH: usize> {
    /// Opaque key, also the exclusive cursor for the next page.
    pub key: [u8; WIDTH],
    /// Absent when the value exceeds the scan budget. The row still
    /// exists and counts toward the page limit.
    pub value: Option<Vec<u8>>,
}

/// A change a checkpoint or an append makes to one row.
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
    /// The compressor of checkpoints and its output, kept between
    /// checkpoints while compression saves enough: allocating and freeing
    /// a buffer of the compressed state at each one leaves the freed memory
    /// with the allocator (ADR 0089).
    compressor: Option<zstd::bulk::Compressor<'static>>,
    compressed: Vec<u8>,
    /// The length from which the next checkpoint value is offered to zstd.
    compress_from: usize,
}

/// The contents of a database of version `from`, rewritten for the next
/// version by [`Log::open_upgrading`]'s caller, or why they cannot be.
pub type Upgrade<'a> = &'a mut dyn FnMut(u32, Contents) -> Result<Contents, String>;

/// The page cache of a [`RowReader`]'s connection, in KiB.
pub const ROW_READER_CACHE_KIB: i32 = 256;

/// Reads checkpoint rows by key, from [`Log::row_reader`].
pub struct RowReader {
    path: PathBuf,
    /// The connection, and whether its cache is limited yet.
    connection: std::sync::Mutex<(Connection, bool)>,
}

impl RowReader {
    /// The value of the row `key` in the latest committed checkpoint, if
    /// there is one.
    pub fn row(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        // A panic while the lock was held leaves the connection usable.
        let mut guard = self
            .connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (connection, limited) = &mut *guard;
        // Reads by key touch a few pages each, which the system's file
        // cache holds as well: SQLite's default cache of 2 MiB would hold
        // the pages of every row read, as much as the entries themselves.
        // Set at the first read: a statement attaches the connection to
        // the write-ahead log, which a writer that closes first then
        // leaves in place.
        if !*limited {
            connection
                .pragma_update(None, "cache_size", -ROW_READER_CACHE_KIB)
                .map_err(sqlite_at(&self.path))?;
            *limited = true;
        }
        connection
            .prepare_cached("SELECT value FROM rows WHERE key = ?1")
            .and_then(|mut statement| statement.query_row([key], |row| row.get(0)).optional())
            .map_err(sqlite_at(&self.path))
    }
}

/// Suffix of the copy [`Log::open_upgrading`] keeps of a database of
/// version `from` before it changes it: `.v` and the version.
pub fn backup_suffix(from: u32) -> String {
    format!(".v{from}")
}

/// The version of the database at `path`, read without changing it and
/// while another process may have it open. `None`: no file, or an empty
/// one. Fails for a file that is no database and for a version outside
/// [`OLDEST`]`..=`[`VERSION`].
pub fn inspect(path: &Path) -> Result<Option<u32>, Error> {
    let sqlite = sqlite_at(path);
    if !path.exists() {
        return Ok(None);
    }
    let connection = connect(path, false).map_err(sqlite)?;
    let Some(found) = format_version(&connection).map_err(sqlite)? else {
        return Ok(None);
    };
    check_version(path, found, OLDEST..=VERSION)?;
    Ok(Some(found))
}

/// Opens the database at `path` for one thread, for writing or reading only.
fn connect(path: &Path, writable: bool) -> rusqlite::Result<Connection> {
    let access = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    if writable {
        // On Apple systems `fsync` leaves data in the drive's write cache,
        // which a power cut empties. This makes SQLite sync with
        // `F_FULLFSYNC`, for commits and for WAL checkpoints. It changes
        // nothing on other systems.
        connection.pragma_update(None, "fullfsync", true)?;
    }
    Ok(connection)
}

/// Refuses a database that SQLite's quick check finds damaged.
fn quick_check(connection: &Connection, path: &Path) -> Result<(), Error> {
    let detail: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(sqlite_at(path))?;
    if detail != "ok" {
        return Err(Error::Damaged {
            path: path.to_owned(),
            detail,
        });
    }
    Ok(())
}

/// Refuses a format version outside `supported`.
fn check_version(
    path: &Path,
    found: u32,
    supported: std::ops::RangeInclusive<u32>,
) -> Result<(), Error> {
    if !supported.contains(&found) {
        return Err(Error::Version {
            path: path.to_owned(),
            found,
        });
    }
    Ok(())
}

/// Maps an I/O failure to [`Error::Io`] at `path`.
fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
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
        // 21 adds records for verified owner histories. Drivers still read
        // version 4 checkpoints and encode version 5 at the next checkpoint.
        20 => Ok(()),
        // 22 admits demotion envelopes and the appended checkpoint ACL operation.
        21 => Ok(()),
        // 23 adds durable migration policies and vote locks. The replica
        // reader still supports v5 checkpoints and writes v6 at its next checkpoint.
        22 => Ok(()),
        // 24 adds the detached bootstrap approval lock record. Version 6
        // checkpoints stay readable and the next checkpoint writes version 7.
        23 => Ok(()),
        // 25 adds applied channel cutovers and envelopes of version 19.
        // Version 7 checkpoints stay readable and the next one writes 8.
        24 => Ok(()),
        // 26: the replica state leaves out the ACL ancestry. Version 8
        // checkpoints stay readable and the next one writes 9.
        25 => Ok(()),
        // 27: records and rows may hold envelopes of version 21, whose
        // bodies are detachable, and moderation notices. Stored entries and
        // their bodies keep their bytes. Version 9 checkpoints stay
        // readable and the next one writes 10.
        26 => Ok(()),
        // 28 adds the record of a migration pin with the bootstrap it was
        // verified from. Version 10 checkpoints stay readable and the next
        // one writes 11.
        27 => Ok(()),
        // 29 seals queued moderation notices and adds the signing hold.
        // Records and version 10 and 11 checkpoints that hold notices in
        // clear stay readable: the node seals them as it restores them, and
        // the driver then writes a version 12 checkpoint, which replaces
        // them, and compacts the journal.
        28 => Ok(()),
        // 30 adds the records of abandoned migration proposals and of
        // migration unlocks. Version 12 checkpoints stay readable and the
        // next checkpoint writes version 13.
        29 => Ok(()),
        // 31 adds signed mailbox registrations. The version 30 checkpoint
        // and tail remain readable without rewriting their records.
        30 => Ok(()),
        // 32 adds local state that can be committed with node records.
        31 => transaction.execute_batch(PRIVATE_TABLE).map_err(sqlite),
        // 33 adds lifecycle receipt records and checkpoint version 15.
        // The database layout and all records of version 32 stay readable.
        32 => Ok(()),
        // 34 checkpoints can retain tombstone routing without retired rows.
        // Version 33 remains readable and its next checkpoint writes version 16.
        33 => Ok(()),
        // 35 admits sealed introduction state in private_state. An absent
        // value means no exchanges. Version 34 checkpoint and tail bytes
        // retain their meaning, as do the existing private rows.
        34 => Ok(()),
        // 36 adds refusal receipts and retains the issued second request
        // digest on closure. Both are new sealed state variants. Existing
        // encrypted rows, replica checkpoints and records need no rewrite.
        35 => Ok(()),
        // 37: an append can put rows, and a record can name an entry by
        // the row its append put. Existing checkpoints, rows and records
        // keep their meaning and need no rewrite.
        36 => Ok(()),
        // 38: an entry's row can leave out its author's key, which a row of
        // its own holds once per channel. Rows of earlier versions keep
        // their meaning and need no rewrite.
        37 => Ok(()),
        // 39: the checkpoint value is tagged with its encoding, and stored
        // as given unless zstd shrinks it enough. The value of 38 is a zstd
        // frame, which the column's default names.
        38 => {
            if has_encoding(transaction).map_err(sqlite)? {
                return Ok(());
            }
            transaction
                .execute_batch(
                    "ALTER TABLE checkpoint ADD COLUMN encoding INTEGER NOT NULL DEFAULT 1",
                )
                .map_err(sqlite)
        }
        // 40: an entry's row can leave out its run's signature, which a row
        // of its own holds once per run (ADR 0090). Rows of earlier
        // versions keep their meaning and need no rewrite.
        39 => Ok(()),
        // 41: an introduction row can hold route hints (ADR 0094), in a
        // new sealed state variant and after a delivered contact. Rows of
        // earlier versions keep their meaning and need no rewrite.
        40 => Ok(()),
        _ => Err("this build holds no upgrade from that version".to_owned()),
    }
}

/// The checkpoint value and appended records, without its envelope rows.
#[derive(Debug)]
pub struct StateAndTail {
    /// The latest checkpoint state, if present.
    pub checkpoint: Option<Vec<u8>>,
    /// Records in append order.
    pub records: Vec<Vec<u8>>,
}

/// Reads checkpoint state and tail in one read-only transaction. Journals
/// that store owner histories (21 and later) share this table layout.
/// The per-entry checkpoint rows are not loaded.
pub fn read_state_and_tail(path: &Path) -> Result<StateAndTail, Error> {
    read_state_and_private(path, None).map(|(state, _)| state)
}

/// Reads the checkpoint and tail with one private value, in the same
/// read-only transaction. Private values are supported from version 32.
pub fn read_state_and_tail_with_private(
    path: &Path,
    key: &[u8],
) -> Result<(StateAndTail, Option<Vec<u8>>), Error> {
    read_state_and_private(path, Some(key))
}

fn read_state_and_private(
    path: &Path,
    key: Option<&[u8]>,
) -> Result<(StateAndTail, Option<Vec<u8>>), Error> {
    let sqlite = sqlite_at(path);
    let mut connection = connect(path, false).map_err(sqlite)?;
    let transaction = connection.transaction().map_err(sqlite)?;
    let found = format_version(&transaction)
        .map_err(sqlite)?
        .unwrap_or_default();
    let oldest = if key.is_some() {
        32
    } else {
        STATE_AND_TAIL_SINCE
    };
    check_version(path, found, oldest..=VERSION)?;
    let head = read_head(&transaction, path)?;
    let private = key
        .map(|key| private_value(&transaction, key))
        .transpose()
        .map_err(sqlite)?
        .flatten();
    transaction.commit().map_err(sqlite)?;
    Ok((head, private))
}

/// Reads one private value from a journal without upgrading it or reading replica state.
pub fn read_private(path: &Path, key: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let sqlite = sqlite_at(path);
    let connection = connect(path, false).map_err(sqlite)?;
    let found = format_version(&connection)
        .map_err(sqlite)?
        .unwrap_or_default();
    check_version(path, found, 32..=VERSION)?;
    private_value(&connection, key).map_err(sqlite)
}

fn private_value(connection: &Connection, key: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    connection
        .prepare_cached("SELECT value FROM private_state WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()
}

/// Whether the checkpoint table tags its value with an encoding, as it
/// does since version 39.
fn has_encoding(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT count(*) FROM pragma_table_info('checkpoint') WHERE name = 'encoding'",
        [],
        |row| row.get(0),
    )
}

fn read_head(connection: &Connection, path: &Path) -> Result<StateAndTail, Error> {
    let sqlite = sqlite_at(path);
    let records = {
        let mut statement = connection
            .prepare("SELECT record FROM records ORDER BY position")
            .map_err(sqlite)?;
        let rows = statement
            .query_map([], |row| row.get::<_, Vec<u8>>(0))
            .map_err(sqlite)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)?
    };
    // Decode while SQLite still owns the blob so the compressed checkpoint
    // never needs a second allocation. Before version 39 the table has no
    // encoding, and every value is a zstd frame.
    let select = if has_encoding(connection).map_err(sqlite)? {
        "SELECT contents, encoding FROM checkpoint WHERE id = 1"
    } else {
        "SELECT contents, 1 FROM checkpoint WHERE id = 1"
    };
    let checkpoint = connection
        .query_row(select, [], |row| {
            let contents = row.get_ref(0)?.as_blob()?;
            Ok(match row.get::<_, i64>(1)? {
                RAW => Ok(contents.to_vec()),
                ZSTD => zstd::decode_all(contents),
                other => Err(std::io::Error::other(format!("encoding {other}"))),
            })
        })
        .optional()
        .map_err(sqlite)?
        .transpose()
        .map_err(|error| Error::Damaged {
            path: path.to_owned(),
            detail: format!("checkpoint: {error}"),
        })?;
    Ok(StateAndTail {
        checkpoint,
        records,
    })
}

impl Log {
    /// As [`Log::open`], after bringing a database of a version from
    /// [`OLDEST`] on to [`VERSION`].
    ///
    /// Each version is one step and one transaction: the layout changes
    /// here, and `upgrade` rewrites what the caller stored, given the
    /// version the step starts from. `upgrade` runs only in a step that
    /// changes the layout: of the steps from [`OLDEST`] on, the step from
    /// 17. A step that fails leaves the database at the version it had. Before the first step the database is copied
    /// beside itself, under its name and [`backup_suffix`], readable by the
    /// user only: the account that owns the file. A matching copy left by
    /// an interrupted upgrade is reused; a conflicting copy stops the
    /// upgrade and leaves the database and the copy unchanged. A matching
    /// copy is a regular file, readable by the user only, that is not the
    /// database itself and has its version, checkpoint, rows, records and,
    /// from version 32 onward, all its private state.
    /// The copy is never removed here.
    pub fn open_upgrading(path: &Path, upgrade: Upgrade<'_>) -> Result<(Self, Contents), Error> {
        let sqlite = sqlite_at(path);
        if let Some(found) = inspect(path)?.filter(|found| *found < VERSION) {
            let mut connection = connect(path, true).map_err(sqlite)?;
            quick_check(&connection, path)?;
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
    /// returns its checkpoint and tail. The user is the account that owns
    /// the file. The write-ahead log beside a database that this creates is
    /// readable by the user only too. The mode of a database that exists is
    /// left as it is. A database of another version than [`VERSION`] is
    /// refused.
    pub fn open(path: &Path) -> Result<(Self, Contents), Error> {
        let sqlite = sqlite_at(path);
        if !path.exists() {
            // SQLite gives its write-ahead log the mode of the database.
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(path).map_err(io_at(path))?;
        }
        let mut connection = connect(path, true).map_err(sqlite)?;
        // A file that is no database fails here.
        let version = format_version(&connection).map_err(sqlite)?;
        if let Some(found) = version {
            check_version(path, found, VERSION..=VERSION)?;
        }
        // Setting either persistent pragma to its existing value still
        // writes the header page and forces a durable commit on reopen.
        const INCREMENTAL: u32 = 2;
        let vacuum: u32 = connection
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .map_err(sqlite)?;
        if vacuum != INCREMENTAL {
            connection
                .execute_batch("PRAGMA auto_vacuum = INCREMENTAL")
                .map_err(sqlite)?;
        }
        // A commit returns once the record is on the device.
        connection
            .execute_batch(&format!(
                "PRAGMA journal_mode = WAL;
                 PRAGMA journal_size_limit = {WAL_LIMIT};
                 PRAGMA synchronous = FULL;
                 PRAGMA secure_delete = ON;
                 CREATE TABLE IF NOT EXISTS checkpoint (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     contents BLOB NOT NULL,
                     encoding INTEGER NOT NULL DEFAULT 1
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS rows (
                     key BLOB PRIMARY KEY,
                     value BLOB NOT NULL
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS records (
                     position INTEGER PRIMARY KEY AUTOINCREMENT,
                     record BLOB NOT NULL
                 ) STRICT;
                 {PRIVATE_TABLE}"
            ))
            .map_err(sqlite)?;
        if version.is_none() {
            connection
                .pragma_update(None, "user_version", VERSION)
                .map_err(sqlite)?;
        }
        // The integrity check and sequential scan stream historical pages
        // that the node will hold in memory. Limit SQLite's cache to 256 KiB
        // during startup, then restore its usual budget for writes.
        let normal_cache: i32 = connection
            .pragma_query_value(None, "cache_size", |row| row.get(0))
            .map_err(sqlite)?;
        connection
            .pragma_update(None, "cache_size", -256)
            .map_err(sqlite)?;
        quick_check(&connection, path)?;
        let transaction = connection.transaction().map_err(sqlite)?;
        let StateAndTail {
            checkpoint,
            records,
        } = read_head(&transaction, path)?;
        let mut rows = {
            let mut statement = transaction
                .prepare("SELECT key, value FROM rows")
                .map_err(sqlite)?;
            let rows = statement
                .query_map([], |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?)))
                .map_err(sqlite)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)?
        };
        transaction.commit().map_err(sqlite)?;
        connection
            .pragma_update(None, "cache_size", normal_cache)
            .map_err(sqlite)?;
        // Scan sequentially instead of seeking from the index into the table
        // for every entry. Sort the unique keys after releasing the snapshot.
        rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let log = Self {
            path: path.to_owned(),
            connection,
            compressor: None,
            compressed: Vec::new(),
            compress_from: COMPRESS_FROM,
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
        self.append_with_private(records, None)
    }

    /// Appends records and applies private state changes in the same transaction.
    pub fn append_with_private<'a, 'state>(
        &mut self,
        records: impl IntoIterator<Item = &'a [u8]>,
        private: impl IntoIterator<Item = Change<'state>>,
    ) -> Result<(), Error> {
        self.append_with_rows(records, None, private)
    }

    /// Appends records, applies row changes and private state changes in
    /// the same transaction. A row put here is kept by later checkpoints
    /// that do not name it, and read by [`Log::row_reader`] once the
    /// transaction commits, so that a record can name it instead of
    /// holding its value.
    pub fn append_with_rows<'a, 'row, 'state>(
        &mut self,
        records: impl IntoIterator<Item = &'a [u8]>,
        rows: impl IntoIterator<Item = Change<'row>>,
        private: impl IntoIterator<Item = Change<'state>>,
    ) -> Result<(), Error> {
        let sqlite = sqlite_at(&self.path);
        let mut records = records.into_iter().peekable();
        let mut rows = rows.into_iter().peekable();
        let mut private = private.into_iter().peekable();
        if records.peek().is_none() && rows.peek().is_none() && private.peek().is_none() {
            return Ok(());
        }
        let transaction = self.connection.transaction().map_err(&sqlite)?;
        if rows.peek().is_some() {
            let mut put = transaction
                .prepare_cached(
                    "INSERT INTO rows (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )
                .map_err(&sqlite)?;
            let mut delete = transaction
                .prepare_cached("DELETE FROM rows WHERE key = ?1")
                .map_err(&sqlite)?;
            for change in rows {
                match change {
                    Change::Put(key, value) => put.execute([key, value]),
                    Change::Delete(key) => delete.execute([key]),
                }
                .map_err(&sqlite)?;
            }
        }
        if records.peek().is_some() {
            let mut insert = transaction
                .prepare_cached("INSERT INTO records (record) VALUES (?1)")
                .map_err(&sqlite)?;
            for record in records {
                insert.execute([record]).map_err(&sqlite)?;
            }
        }
        for change in private {
            match change {
                Change::Put(key, value) => transaction
                    .prepare_cached(
                        "INSERT INTO private_state (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    )
                    .map_err(sqlite)?
                    .execute([key, value]),
                Change::Delete(key) => transaction
                    .prepare_cached("DELETE FROM private_state WHERE key = ?1")
                    .map_err(sqlite)?
                    .execute([key]),
            }
            .map_err(&sqlite)?;
        }
        transaction.commit().map_err(&sqlite)
    }

    /// Reads one opaque local value, which remains separate from replica checkpoints.
    pub fn private(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        private_value(&self.connection, key).map_err(sqlite_at(&self.path))
    }

    /// Atomically replaces a local value if it still matches the caller’s
    /// previous read. An absent expectation inserts only when the key is
    /// missing. A stale writer receives false and changes nothing.
    pub fn compare_exchange_private(
        &mut self,
        key: &[u8],
        expected: Option<&[u8]>,
        value: &[u8],
    ) -> Result<bool, Error> {
        self.commit_private(key, expected, Some(value), None)
    }

    /// Confirm a previously read value, optionally replacing it, only
    /// while a separate blocking key is absent. Both comparisons and
    /// the optional update use a single SQLite statement. A retry with
    /// no replacement never rewrites the row.
    pub fn commit_private(
        &mut self,
        key: &[u8],
        expected: Option<&[u8]>,
        value: Option<&[u8]>,
        unless: Option<&[u8]>,
    ) -> Result<bool, Error> {
        let sqlite = sqlite_at(&self.path);
        let Some(value) = value else {
            return self
                .connection
                .prepare_cached(
                    "SELECT (SELECT value FROM private_state WHERE key = ?1) IS ?2
                 AND NOT EXISTS (SELECT 1 FROM private_state WHERE key = ?3)",
                )
                .map_err(sqlite)?
                .query_row([Some(key), expected, unless], |row| row.get(0))
                .map_err(sqlite);
        };
        let changed = match expected {
            Some(old) => self
                .connection
                .prepare_cached(
                    "UPDATE private_state SET value = ?2 WHERE key = ?1 AND value = ?3
                 AND NOT EXISTS (SELECT 1 FROM private_state WHERE key = ?4)",
                )
                .map_err(sqlite)?
                .execute([Some(key), Some(value), Some(old), unless]),
            None => self
                .connection
                .prepare_cached(
                    "INSERT INTO private_state (key, value) SELECT ?1, ?2
                 WHERE NOT EXISTS (SELECT 1 FROM private_state WHERE key = ?3)
                 ON CONFLICT(key) DO NOTHING",
                )
                .map_err(sqlite)?
                .execute([Some(key), Some(value), unless]),
        }
        .map_err(sqlite)?;
        Ok(changed == 1)
    }

    /// Read at most `limit` rows with nonempty private keys of this
    /// width, in byte order strictly after the optional cursor. Oversized
    /// values stay on disk. Each call observes its own snapshot. Restart
    /// from the beginning to see concurrent inserts behind the cursor.
    pub fn private_page<const WIDTH: usize>(
        &self,
        after: Option<&[u8; WIDTH]>,
        limit: u16,
        max_bytes: u32,
    ) -> Result<Vec<PrivateRow<WIDTH>>, Error> {
        let sqlite = sqlite_at(&self.path);
        let mut statement = self
            .connection
            .prepare_cached(PRIVATE_PAGE)
            .map_err(sqlite)?;
        let lower = after.map_or(&[][..], |key| &key[..]);
        let width = i64::try_from(WIDTH).unwrap_or(i64::MAX);
        statement
            .query_map(rusqlite::params![lower, width, limit, max_bytes], |row| {
                Ok(PrivateRow {
                    key: row.get(0)?,
                    value: row.get(1)?,
                })
            })
            .map_err(sqlite)?
            .collect::<rusqlite::Result<_>>()
            .map_err(sqlite)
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
        let compressed = self.compress(bytes)?;
        let sqlite = sqlite_at(&self.path);
        let (stored, encoding) = if compressed {
            (&self.compressed[..], ZSTD)
        } else {
            (bytes, RAW)
        };
        let transaction = self.connection.transaction().map_err(&sqlite)?;
        transaction
            .execute(
                "INSERT INTO checkpoint (id, contents, encoding) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET contents = excluded.contents,
                 encoding = excluded.encoding",
                rusqlite::params![stored, encoding],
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

    /// Compresses `bytes` into the kept output when it is long enough to be
    /// offered and zstd shrinks it by an eighth: whether it did. Otherwise
    /// the compressor and its output are released, and the next value is
    /// offered once it is twice as long.
    fn compress(&mut self, bytes: &[u8]) -> Result<bool, Error> {
        if bytes.len() < self.compress_from {
            return Ok(false);
        }
        let compressor = match &mut self.compressor {
            Some(compressor) => compressor,
            empty => empty.insert(zstd::bulk::Compressor::new(LEVEL).map_err(io_at(&self.path))?),
        };
        self.compressed.clear();
        self.compressed
            .reserve(zstd::zstd_safe::compress_bound(bytes.len()));
        compressor
            .compress_to_buffer(bytes, &mut self.compressed)
            .map_err(io_at(&self.path))?;
        if self.compressed.len() <= bytes.len() - bytes.len() / 8 {
            return Ok(true);
        }
        self.compressor = None;
        self.compressed = Vec::new();
        self.compress_from = bytes.len().saturating_mul(2);
        Ok(false)
    }

    /// A reader of this log's checkpoint rows on a connection of its own,
    /// so that its reads wait neither for appends nor for compaction. It
    /// reads the rows of the latest committed checkpoint.
    pub fn row_reader(&self) -> Result<RowReader, Error> {
        let connection = connect(&self.path, false).map_err(sqlite_at(&self.path))?;
        Ok(RowReader {
            path: self.path.clone(),
            connection: std::sync::Mutex::new((connection, false)),
        })
    }

    /// Reclaims unused database pages and truncates its write-ahead log.
    /// The checkpoint, the rows, and the records stay as they are, also when
    /// compaction fails. Compaction does not wait to acquire conflicting
    /// SQLite locks: while a live reader prevents the truncation it fails
    /// with [`Error::Busy`], and the caller can compact later.
    /// Writes retain their configured busy timeout.
    pub fn compact(&self) -> Result<(), Error> {
        let sqlite = sqlite_at(&self.path);
        let timeout_ms: u32 = self
            .connection
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .map_err(&sqlite)?;
        self.connection
            .busy_timeout(Duration::ZERO)
            .map_err(&sqlite)?;
        let compacted = self.reclaim_pages().map_err(&sqlite);
        self.connection
            .busy_timeout(Duration::from_millis(timeout_ms.into()))
            .map_err(sqlite)?;
        if compacted? {
            return Err(Error::Busy(self.path.clone()));
        }
        Ok(())
    }

    /// Returns whether a reader blocked WAL truncation.
    fn reclaim_pages(&self) -> rusqlite::Result<bool> {
        {
            let mut vacuum = self.connection.prepare("PRAGMA incremental_vacuum")?;
            let mut pages = vacuum.query([])?;
            while pages.next()?.is_some() {}
        }
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
    }
}

impl From<Error> for airc_state::Error {
    fn from(error: Error) -> Self {
        Self::Store(Box::new(error))
    }
}

#[cfg(test)]
mod tests;

/// The error of a SQLite failure on the database at `path`.
pub(crate) fn sqlite_at(path: &Path) -> impl Fn(rusqlite::Error) -> Error + Copy + '_ {
    move |source| Error::Sqlite {
        path: path.to_owned(),
        source,
    }
}
