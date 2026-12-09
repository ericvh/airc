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
    let (_, contents) = Log::open_upgrading(&path, &mut |_, _| panic!("upgraded twice")).unwrap();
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

/// The database layout shared by versions 18 through 21.
fn version_with_rows(
    path: &Path,
    version: u32,
    checkpoint: &[u8],
    rows: &[(&[u8], &[u8])],
    records: &[&[u8]],
) {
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
             ) STRICT;",
        )
        .unwrap();
    connection
        .pragma_update(None, "user_version", version)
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
fn databases_with_rows_are_read_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    for version in [18, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29] {
        let path = dir.path().join(format!("from-{version}.db"));
        version_with_rows(
            &path,
            version,
            b"state",
            &[(b"a", b"entry")],
            &[b"one", b"two"],
        );
        if version >= 21 {
            let read_only = read_state_and_tail(&path).unwrap();
            assert_eq!(read_only.checkpoint, Some(b"state".to_vec()));
            assert_eq!(read_only.records, [b"one".to_vec(), b"two".to_vec()]);
            assert_eq!(inspect(&path).unwrap(), Some(version));
        }
        let (_, contents) =
            Log::open_upgrading(&path, &mut |_, _| panic!("layout already matches")).unwrap();
        assert_eq!(
            contents,
            Contents {
                checkpoint: Some(b"state".to_vec()),
                rows: vec![(b"a".to_vec(), b"entry".to_vec())],
                records: vec![b"one".to_vec(), b"two".to_vec()],
            }
        );
        assert_eq!(inspect(&path).unwrap(), Some(VERSION));
        let backup = dir.path().join(format!("from-{version}.db.v{version}"));
        assert_eq!(inspect(&backup).unwrap(), Some(version));
    }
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
fn a_reader_can_delay_compaction_without_losing_the_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.db");
    let (mut log, _) = Log::open(&path).unwrap();
    log.append([b"tail".as_slice()]).unwrap();

    let mut reader = Connection::open(&path).unwrap();
    let snapshot = reader.transaction().unwrap();
    let count: i64 = snapshot
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);

    log.checkpoint(b"state", [Change::Put(b"id", b"entry")])
        .unwrap();
    let busy_timeout = Duration::from_secs(10);
    log.connection.busy_timeout(busy_timeout).unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(log.compact(), Err(Error::Busy(_))));
    let elapsed = started.elapsed();
    assert!(elapsed < busy_timeout / 2, "compaction waited {elapsed:?}");
    let timeout_ms: u32 = log
        .connection
        .pragma_query_value(None, "busy_timeout", |row| row.get(0))
        .unwrap();
    assert_eq!(u128::from(timeout_ms), busy_timeout.as_millis());

    drop(snapshot);
    log.compact().unwrap();
    let (_, contents) = Log::open(&path).unwrap();
    assert_eq!(contents.checkpoint.as_deref(), Some(b"state".as_slice()));
    assert_eq!(contents.rows, [(b"id".to_vec(), b"entry".to_vec())]);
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

#[test]
fn a_replaced_row_leaves_the_file_after_a_checkpoint_and_compaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secure.db");
    let (mut log, _) = Log::open(&path).unwrap();
    let body = b"retracted body: the credential hunter2 must not stay".repeat(64);
    let mut held = b"header|".to_vec();
    held.extend_from_slice(&body);
    log.append([held.as_slice()]).unwrap();
    log.checkpoint(b"state", [Change::Put(b"entry", &held)])
        .unwrap();
    log.compact().unwrap();
    let contains = |path: &Path| {
        let mut bytes = std::fs::read(path).unwrap_or_default();
        let wal = path.with_extension("db-wal");
        bytes.extend(std::fs::read(wal).unwrap_or_default());
        bytes.windows(body.len()).any(|window| window == body)
    };
    assert!(contains(&path));
    // The next checkpoint rewrites the row without the body.
    log.checkpoint(b"state", [Change::Put(b"entry", b"header|")])
        .unwrap();
    log.compact().unwrap();
    assert!(!contains(&path));
    drop(log);
    assert!(!contains(&path));
    let (_, contents) = Log::open(&path).unwrap();
    assert_eq!(contents.rows, [(b"entry".to_vec(), b"header|".to_vec())]);
}
