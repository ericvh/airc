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
    assert_eq!(scalar::<u32>(&reopened.connection, "PRAGMA fullfsync"), 1);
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

/// Blocks run without and with `PRAGMA fullfsync`, in an order that cancels
/// a drift of the machine's speed.
const SYNC_BLOCKS: [bool; 4] = [false, true, true, false];

/// Bytes that zstd cannot shrink, as an entry's ciphertext and signature.
fn incompressible(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    })
    .flatten()
    .take(len)
    .collect()
}

/// Times each journal write without and with `PRAGMA fullfsync`, which
/// changes a sync on Apple systems only. Each block opens a journal of its
/// own and repeats the runtime's cycle: single appends, a batch of 64
/// entries, a checkpoint and a compaction.
#[test]
#[ignore = "release benchmark of journal writes without and with fullfsync"]
fn benchmark_full_sync() {
    use std::collections::BTreeMap;
    use std::time::Instant;

    const ENTRY: usize = 4096;
    const BATCH: u64 = 64;
    let count = |name: &str, default| {
        std::env::var(name).map_or(default, |value| value.parse::<u64>().unwrap())
    };
    let rounds = count("AIRC_SYNC_ROUNDS", 5);
    let appends = count("AIRC_SYNC_APPENDS", 192);
    let state = incompressible(64 * 1024, 1);
    let mut times = BTreeMap::<(&str, bool), Vec<Duration>>::new();
    for full in (0..rounds).flat_map(|_| SYNC_BLOCKS) {
        let dir = tempfile::tempdir().unwrap();
        let (mut log, _) = Log::open(&dir.path().join("journal.db")).unwrap();
        log.connection
            .pragma_update(None, "fullfsync", full)
            .unwrap();
        let mut timed = |operation, run: &mut dyn FnMut()| {
            let start = Instant::now();
            run();
            let elapsed = start.elapsed();
            times.entry((operation, full)).or_default().push(elapsed);
        };
        let mut next = 0..;
        let mut entries = |number: u64| {
            next.by_ref()
                .take(number as usize)
                .map(|id: u64| (id.to_be_bytes(), incompressible(ENTRY, id + 2)))
                .collect::<Vec<_>>()
        };
        for _cycle in 0..3 {
            for _ in 0..appends {
                let entry = entries(1);
                timed("append", &mut || append(&mut log, &entry));
            }
            let batch = entries(BATCH);
            timed("append_64", &mut || append(&mut log, &batch));
            timed("checkpoint", &mut || log.checkpoint(&state, None).unwrap());
            timed("compact", &mut || log.compact().unwrap());
        }
    }
    let micros = |duration: Duration| duration.as_secs_f64() * 1_000_000.0;
    for ((operation, full), mut samples) in times {
        samples.sort();
        let total: Duration = samples.iter().sum();
        println!(
            "operation={operation} fullfsync={} samples={} mean_us={:.0} p50_us={:.0} \
             p99_us={:.0} max_us={:.0}",
            u8::from(full),
            samples.len(),
            micros(total) / samples.len() as f64,
            micros(samples[samples.len() / 2]),
            micros(samples[samples.len() * 99 / 100]),
            micros(samples[samples.len() - 1]),
        );
    }
}

/// Stores each entry as the runtime does: its row and a record that names it.
fn append(log: &mut Log, entries: &[([u8; 8], Vec<u8>)]) {
    log.append_with_rows(
        entries.iter().map(|(key, _)| key.as_slice()),
        entries.iter().map(|(key, value)| Change::Put(key, value)),
        None,
    )
    .unwrap();
}
