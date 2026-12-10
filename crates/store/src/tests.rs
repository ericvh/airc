//! Tests that stay in Rust under ADR 0041. The features in `tests/features/`
//! and their bindings in [`gherkin`] cover the rest of the crate.

use super::*;

mod gherkin;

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

    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();

    // Far longer than a compaction takes, so that a wait for it shows.
    let busy_timeout = Duration::from_secs(10);
    log.connection.busy_timeout(busy_timeout).unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(log.compact(), Err(Error::Busy(_))));
    let elapsed = started.elapsed();
    assert!(elapsed < busy_timeout, "compaction waited {elapsed:?}");
    let timeout_ms: u32 = log
        .connection
        .pragma_query_value(None, "busy_timeout", |row| row.get(0))
        .unwrap();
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
