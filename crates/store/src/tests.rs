//! Tests that stay in Rust under ADR 0041. The features in `tests/features/`
//! and their bindings in [`gherkin`] cover the rest of the crate.

use super::*;

mod gherkin;

/// A single value observed directly on the test connection.
fn scalar<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> T {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// A deferred transaction holds the read lock from its first read until it ends.
fn live_reader(path: &Path) -> Connection {
    let reader = Connection::open(path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = scalar(&reader, "SELECT count(*) FROM records");
    reader
}

#[test]
fn reopening_a_current_journal_does_not_commit_header_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.db");
    let (mut writer, _) = Log::open(&path).unwrap();
    writer.append([b"entry".as_slice()]).unwrap();
    let version = || scalar::<i64>(&writer.connection, "PRAGMA data_version");
    let before = version();
    let (reopened, contents) = Log::open(&path).unwrap();
    assert_eq!(contents.records, [b"entry".as_slice()]);
    assert_eq!(version(), before);
    assert_eq!(
        scalar::<i32>(&reopened.connection, "PRAGMA cache_size"),
        scalar::<i32>(&Connection::open(&path).unwrap(), "PRAGMA cache_size")
    );
    let rows = reopened.row_reader().unwrap();
    assert_eq!(rows.row(b"absent").unwrap(), None);
    assert_eq!(
        scalar::<i32>(&rows.connection.lock().unwrap().0, "PRAGMA cache_size"),
        -ROW_READER_CACHE_KIB
    );
    assert_eq!(scalar::<u32>(&reopened.connection, "PRAGMA auto_vacuum"), 2);
    assert_eq!(scalar::<u32>(&reopened.connection, "PRAGMA synchronous"), 2);
    assert_eq!(
        scalar::<u32>(&reopened.connection, "PRAGMA secure_delete"),
        1
    );
}

#[test]
fn private_pages_reuse_one_query_plan() {
    use rusqlite::StatementStatus;

    let dir = tempfile::tempdir().unwrap();
    let (log, _) = Log::open(&dir.path().join("journal.db")).unwrap();
    log.private_page::<48>(None, 32, 65536).unwrap();
    log.private_page(Some(&[1; 48]), 16, 4096).unwrap();
    let cached = log.connection.prepare_cached(PRIVATE_PAGE).unwrap();
    assert_eq!(cached.get_status(StatementStatus::Run), 2);
    assert_eq!(cached.get_status(StatementStatus::RePrepare), 0);
}

/// Compaction does not wait for the busy timeout that writes use, and puts
/// it back after a refusal. The busy timeout is a setting of the private
/// connection that no caller can set, so this stays in Rust. The feature
/// `journal/compaction.feature` covers the refusal, the retry, and the
/// checkpoint that a refused compaction keeps.
#[test]
fn compaction_does_not_wait_for_the_busy_timeout_and_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.db");
    let (log, _) = Log::open(&path).unwrap();

    let _reader = live_reader(&path);

    // Far longer than a compaction takes, so that a wait for it shows.
    let busy_timeout = Duration::from_secs(10);
    log.connection.busy_timeout(busy_timeout).unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(log.compact(), Err(Error::Busy(_))));
    let elapsed = started.elapsed();
    assert!(elapsed < busy_timeout, "compaction waited {elapsed:?}");
    let timeout_ms: u32 = scalar(&log.connection, "PRAGMA busy_timeout");
    assert_eq!(u128::from(timeout_ms), busy_timeout.as_millis());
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
    let before = log.connection.total_changes();
    log.checkpoint(b"next", [Change::Put(b"new", b"row")])
        .unwrap();
    // The value, the one row, and the empty tail.
    assert_eq!(log.connection.total_changes() - before, 2);
    log.compact().unwrap();
    let wal = dir.path().join("pages.db-wal");
    assert!(std::fs::metadata(&wal).map_or(0, |m| m.len()) <= WAL_LIMIT);
}
