//! Steps of `journal/`: appends, checkpoints, rows, compaction, and erasure.

use super::{Journal, Outcome, records};
use crate::{Change, Contents, Error};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The key of the row that holds a body or a value of several pages.
const ROW: &[u8] = b"entry";

/// What the row that holds a body keeps when a checkpoint replaces its
/// value. The body follows it in the row, so the replacement overwrites
/// only the start of the old value.
const KEPT: &[u8] = b"header:";

/// The length of the shortest part of a body that the erasure steps find.
const PART: usize = 16;

/// A body that a later checkpoint removes: bytes that occur nowhere else
/// in the files, on more than one database page.
fn body(s: &Journal) -> Vec<u8> {
    noise(2 * page_size(s))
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

/// The size of a page of the open log's database.
fn page_size(s: &Journal) -> usize {
    s.log
        .as_ref()
        .expect("open the log first")
        .connection
        .pragma_query_value(None, "page_size", |row| row.get::<_, u32>(0))
        .map(|size| usize::try_from(size).unwrap())
        .unwrap()
}

/// The checkpoint value that `kind` describes. The values that do not
/// compress or that repeat fill two database pages, so that SQLite stores
/// them across pages.
fn value(s: &Journal, kind: &str) -> Vec<u8> {
    let large = 2 * page_size(s);
    match kind {
        "an empty checkpoint value" => Vec::new(),
        "a checkpoint value of one byte" => noise(1),
        "a checkpoint value that does not compress" => noise(large),
        "a long checkpoint value that repeats a short sequence" => {
            (0..34u8).cycle().take(large).collect()
        }
        _ => panic!("unknown checkpoint value {kind:?}"),
    }
}

/// Bytes as text, for comparisons whose failures show the values.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[given("the caller opens a new log")]
#[when("the caller opens a new log")]
fn create(s: &mut Journal) {
    let path = s.at("journal.db");
    assert!(!path.exists(), "{} exists", path.display());
    s.open(path);
    s.contents();
}

#[when("the caller opens the log again")]
fn reopen(s: &mut Journal) {
    s.open(s.path.clone());
}

#[given(regex = r#"^the caller appends (no records|the records? "[^"]*"(?:, "[^"]*")*)$"#)]
#[when(regex = r#"^the caller appends (no records|the records? "[^"]*"(?:, "[^"]*")*)$"#)]
fn append(s: &mut Journal, list: String) {
    let records = match list.as_str() {
        "no records" => Vec::new(),
        list => records(list),
    };
    s.log().append(records.iter().map(Vec::as_slice)).unwrap();
}

#[given("the caller appends a record")]
#[when("the caller appends a record")]
fn append_any(s: &mut Journal) {
    s.log().append([b"record".as_slice()]).unwrap();
}

#[given(regex = r#"^the private state holds "([^"]+)"$"#)]
fn private_state(s: &mut Journal, value: String) {
    s.log()
        .append_with_private([], Some(Change::Put(b"private", value.as_bytes())))
        .unwrap();
}

#[given("the database refuses updates to private state")]
fn refuse_private_update(s: &mut Journal) {
    let connection = &s.log().connection;
    let prior_records: i64 = connection
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    connection
        .execute_batch(&format!(
            "CREATE TEMP TRIGGER refuse_private BEFORE UPDATE ON private_state
             WHEN NEW.key = CAST('private' AS BLOB)
             BEGIN
                 SELECT CASE WHEN
                     (SELECT count(*) FROM records) > {prior_records}
                     AND EXISTS (
                         SELECT 1 FROM private_state
                         WHERE key = CAST('progress' AS BLOB)
                         AND value = CAST('awaiting grant' AS BLOB)
                     )
                     THEN RAISE(ABORT, 'private state write refused')
                     ELSE RAISE(ABORT, 'the append has not staged the record and progress')
                 END;
             END",
        ))
        .unwrap();
}

#[when(regex = r#"^the caller appends "([^"]+)" with private state "([^"]+)"$"#)]
fn append_private(s: &mut Journal, record: String, value: String) {
    let result = s.log().append_with_private(
        [record.as_bytes()],
        [
            Change::Put(b"progress", b"awaiting grant"),
            Change::Put(b"private", value.as_bytes()),
        ],
    );
    s.outcome = Some(Outcome::Appended(result));
}

#[then(regex = r"^the append (succeeds|is refused by the second private update)$")]
fn private_append_result(s: &mut Journal, expected: String) {
    let Some(Outcome::Appended(result)) = &s.outcome else {
        panic!("the caller must append records and private state first");
    };
    if expected == "succeeds" {
        result.as_ref().unwrap();
    } else {
        let error = result.as_ref().unwrap_err();
        assert!(
            matches!(
                error,
                Error::Sqlite {
                    path,
                    source: rusqlite::Error::SqliteFailure(code, Some(message)),
                } if *path == s.path && code.code == rusqlite::ErrorCode::ConstraintViolation
                    && message == "private state write refused"
            ),
            "{error:?}"
        );
    }
}

#[then(regex = r#"^the log gives the private state "([^"]+)"$"#)]
fn check_private_state(s: &mut Journal, expected: String) {
    assert_eq!(
        s.log.as_ref().unwrap().private(b"private").unwrap(),
        Some(expected.into_bytes())
    );
}

#[then(regex = r#"^the log gives (?:join progress "([^"]+)"|no join progress)$"#)]
fn check_progress(s: &mut Journal, value: String) {
    let expected = (!value.is_empty()).then_some(value.as_bytes());
    assert_eq!(
        s.log
            .as_ref()
            .unwrap()
            .private(b"progress")
            .unwrap()
            .as_deref(),
        expected,
    );
}

/// Keeps `body` for the erasure observation, after a check that the files
/// hold a part of it: an absence observed later is then the effect of the
/// checkpoint and the compaction.
fn hold_body(s: &mut Journal, body: Vec<u8>) {
    assert!(
        part_of_body(&s.path, &body).is_some(),
        "no part of the body is in {} or its write-ahead log",
        s.path.display()
    );
    s.body = Some(body);
}

#[given("a record of the log holds a body")]
fn record_with_body(s: &mut Journal) {
    let body = body(s);
    s.log().append([body.as_slice()]).unwrap();
    hold_body(s, body);
}

#[given("a row of the log holds a body")]
fn row_with_body(s: &mut Journal) {
    let body = body(s);
    let value = [KEPT, &body].concat();
    s.log()
        .checkpoint(b"state", [Change::Put(ROW, &value)])
        .unwrap();
    hold_body(s, body);
}

#[when("the caller writes a checkpoint")]
fn checkpoint_any(s: &mut Journal) {
    s.log().checkpoint(b"state", []).unwrap();
}

#[when(regex = r"^the caller writes a checkpoint that (deletes|replaces the value of) the row$")]
fn checkpoint_removes_body(s: &mut Journal, change: String) {
    let change = match change.as_str() {
        "deletes" => Change::Delete(ROW),
        _ => Change::Put(ROW, KEPT),
    };
    s.log().checkpoint(b"state", [change]).unwrap();
}

#[given(regex = r#"^the caller writes the checkpoint "([^"]*)"$"#)]
#[when(regex = r#"^the caller writes the checkpoint "([^"]*)"$"#)]
fn checkpoint(s: &mut Journal, value: String) {
    s.log().checkpoint(value.as_bytes(), []).unwrap();
    s.written = Some(value.into_bytes());
}

#[given(
    regex = r#"^the caller writes (?:a checkpoint|the checkpoint "([^"]*)") with these row changes:$"#
)]
#[when(
    regex = r#"^the caller writes (?:a checkpoint|the checkpoint "([^"]*)") with these row changes:$"#
)]
fn checkpoint_with_changes(s: &mut Journal, value: String, step: &Step) {
    let rows: Vec<_> = cucumber::arguments::rows(step, ["Change", "Key", "Value"]).collect();
    let changes = rows
        .iter()
        .map(|[change, key, value]| match change.as_str() {
            "put" => Change::Put(key.as_bytes(), value.as_bytes()),
            "delete" => {
                assert!(value.is_empty(), "a deletion of {key:?} has no value");
                Change::Delete(key.as_bytes())
            }
            other => panic!("unknown row change {other:?}"),
        });
    s.log().checkpoint(value.as_bytes(), changes).unwrap();
    s.written = Some(value.into_bytes());
}

#[when(
    regex = r"^the caller writes (an empty checkpoint value|a checkpoint value of one byte|a checkpoint value that does not compress|a long checkpoint value that repeats a short sequence)$"
)]
fn checkpoint_of_kind(s: &mut Journal, kind: String) {
    let value = value(s, &kind);
    s.log().checkpoint(&value, []).unwrap();
    s.written = Some(value);
}

#[given("a row of the log holds a value of several pages")]
fn row_of_several_pages(s: &mut Journal) {
    // A compaction moves each change from the write-ahead log into the
    // database, so that the size of the database shows the change.
    s.log().checkpoint(b"state", []).unwrap();
    s.log().compact().unwrap();
    let without = file_size(&s.path);
    let value = noise(8 * page_size(s));
    s.log()
        .checkpoint(b"state", [Change::Put(ROW, &value)])
        .unwrap();
    s.log().compact().unwrap();
    let with = file_size(&s.path);
    assert!(
        with > without,
        "{with} bytes with the row, not more than {without} bytes without it"
    );
    s.without_row = Some(without);
}

#[when("the caller compacts the log")]
fn compact(s: &mut Journal) {
    s.log().compact().unwrap();
}

#[given("the caller tries to compact the log")]
#[when("the caller tries to compact the log")]
fn try_compact(s: &mut Journal) {
    let started = Instant::now();
    let result = s.log().compact();
    s.compaction = Some((result, started.elapsed()));
}

#[given("a reader is reading the log")]
fn read_transaction(s: &mut Journal) {
    let reader = Connection::open(&s.path).unwrap();
    // A deferred transaction takes its read lock at its first read and keeps
    // it until it ends.
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    s.reader = Some(reader);
}

#[when("the reader stops reading the log")]
fn end_read_transaction(s: &mut Journal) {
    let reader = s.reader.take().expect("open a read transaction first");
    reader.execute_batch("COMMIT").unwrap();
}

#[then("the compaction succeeds")]
fn compaction_succeeds(s: &mut Journal) {
    let (result, _) = s.compaction.as_ref().expect("try to compact first");
    assert!(result.is_ok(), "compaction failed: {result:?}");
}

#[given(
    "the store refuses compaction because a live reader prevents the truncation of the write-ahead log"
)]
#[then(
    "the store refuses compaction because a live reader prevents the truncation of the write-ahead log"
)]
fn compaction_refused(s: &mut Journal) {
    let (result, _) = s.compaction.as_ref().expect("try to compact first");
    assert!(
        matches!(result, Err(Error::Busy(path)) if *path == s.path),
        "expected the busy refusal for {}, got {result:?}",
        s.path.display()
    );
}

// The process cannot stop inside a test. The step inserts the records in a
// transaction of the log, as an append does, and closes the log with neither
// a commit nor a rollback, as a stop of the process does.
#[when(regex = r"^the process stops before the end of an append that wrote (the records? .+)$")]
fn uncommitted(s: &mut Journal, list: String) {
    let mut log = s.log.take().expect("open the log first");
    s.stale = true;
    let transaction = log.connection.transaction().unwrap();
    for record in records(&list) {
        transaction
            .execute("INSERT INTO records (record) VALUES (?1)", [record])
            .unwrap();
    }
    std::mem::forget(transaction);
    drop(log);
}

#[given("the stored checkpoint value of the log does not decompress")]
fn damage_checkpoint(s: &mut Journal) {
    s.log().checkpoint(b"state", []).unwrap();
    // A zstd frame starts with the bytes 28 B5 2F FD; these bytes do not.
    let changed = s
        .log()
        .connection
        .execute("UPDATE checkpoint SET contents = x'00010203'", [])
        .unwrap();
    assert_eq!(changed, 1, "stored checkpoints changed");
}

#[then("the store refuses to open the log because it is damaged")]
fn damaged(s: &mut Journal) {
    let error = s.error();
    assert!(
        matches!(error, Error::Damaged { path, detail }
            if *path == s.path && detail.starts_with("checkpoint: ")),
        "expected a damaged checkpoint, got {error:?}"
    );
}

#[then("the log has no checkpoint, no rows, and no records")]
fn empty(s: &mut Journal) {
    assert_eq!(*s.contents(), Contents::default());
}

#[then(regex = r#"^the log gives the checkpoint "([^"]*)"$"#)]
fn holds_checkpoint(s: &mut Journal, expected: String) {
    let actual = s
        .contents()
        .checkpoint
        .as_deref()
        .map(String::from_utf8_lossy);
    assert_eq!(actual.as_deref(), Some(expected.as_str()), "checkpoint");
}

#[then("the log gives the checkpoint value that the caller wrote")]
fn holds_written(s: &mut Journal) {
    let written = s.written.as_ref().expect("write a checkpoint first");
    let actual = s.contents().checkpoint.as_ref().expect("a checkpoint");
    assert!(
        actual == written,
        "checkpoint of {} bytes differs from the {} bytes written",
        actual.len(),
        written.len()
    );
}

#[then(regex = r"^the log gives (no records|the records? .+?)(?: in order)?$")]
fn holds_records(s: &mut Journal, list: String) {
    let actual: Vec<_> = s
        .contents()
        .records
        .iter()
        .map(|record| text(record))
        .collect();
    let expected: Vec<_> = records(&list).iter().map(|record| text(record)).collect();
    assert_eq!(actual, expected, "records in append order");
}

#[then("the log gives these rows:")]
fn holds_rows(s: &mut Journal, step: &Step) {
    let actual: Vec<_> = s
        .contents()
        .rows
        .iter()
        .map(|(key, value)| (text(key), text(value)))
        .collect();
    let expected: Vec<_> = cucumber::arguments::rows(step, ["Key", "Value"])
        .map(|[key, value]| (key.clone(), value.clone()))
        .collect();
    assert_eq!(actual, expected, "rows in key order");
}

#[then("the database stores the checkpoint value in fewer bytes than the value")]
fn compressed(s: &mut Journal) {
    let written = s.written.as_ref().expect("write a checkpoint first").len();
    let stored: i64 = s
        .log()
        .connection
        .query_row("SELECT length(contents) FROM checkpoint", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(
        stored < i64::try_from(written).unwrap(),
        "{stored} bytes stored for a checkpoint of {written} bytes"
    );
}

/// The write-ahead log of the database at `path`.
fn wal_of(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    wal.into()
}

/// Where the database at `path` or its write-ahead log holds [`PART`]
/// successive bytes of `body`: the file and the offset in it.
fn part_of_body(path: &Path, body: &[u8]) -> Option<(PathBuf, usize)> {
    let parts: std::collections::HashSet<&[u8]> = body.windows(PART).collect();
    [path.to_owned(), wal_of(path)]
        .into_iter()
        .find_map(|file| {
            let bytes = std::fs::read(&file).unwrap_or_default();
            let offset = bytes.windows(PART).position(|part| parts.contains(part))?;
            Some((file, offset))
        })
}

#[then("no part of the body is in the database or in its write-ahead log")]
fn body_erased(s: &mut Journal) {
    let body = s.body.as_ref().expect("store a body first");
    if let Some((file, offset)) = part_of_body(&s.path, body) {
        panic!(
            "{PART} bytes of the body are at offset {offset} of {}",
            file.display()
        );
    }
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

#[then("the database is not larger than the compacted database was without the row")]
fn not_larger_than_without_row(s: &mut Journal) {
    let without = s.without_row.expect("store a row of several pages first");
    let size = file_size(&s.path);
    assert!(
        size <= without,
        "{size} bytes, more than {without} bytes without the row"
    );
}

#[then("the write-ahead log of the database is empty")]
fn wal_empty(s: &mut Journal) {
    let wal = wal_of(&s.path);
    let size = std::fs::metadata(&wal).map_or(0, |file| file.len());
    assert_eq!(size, 0, "bytes of {}", wal.display());
}

/// Checks that the file at `path` is a regular file whose mode grants no
/// access to the group or to others.
fn check_owner_only(path: &Path) {
    let private = airc_state::files::private_file(path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert!(
        private,
        "{} is not a regular file, or grants access to the group or to others",
        path.display()
    );
}

#[then(regex = r#"^the database at "([^"]+)" is readable by the user only$"#)]
fn readable_by_user(s: &mut Journal, name: String) {
    check_owner_only(&s.at(&name));
}

#[then("the database is readable by the user only")]
fn log_readable_by_user(s: &mut Journal) {
    check_owner_only(&s.path);
}

#[then("the write-ahead log of the database is readable by the user only")]
fn wal_readable_by_user(s: &mut Journal) {
    check_owner_only(&wal_of(&s.path));
}

/// The mode of a database that the group and others can read.
#[cfg(unix)]
const READABLE: u32 = 0o644;

#[cfg(unix)]
#[given("a database that others can read")]
fn readable_database(s: &mut Journal) {
    use std::os::unix::fs::PermissionsExt;
    // The store writes the database, so that only the mode differs from a
    // database that the store creates.
    s.open(s.path.clone());
    s.log = None;
    std::fs::set_permissions(&s.path, std::fs::Permissions::from_mode(READABLE)).unwrap();
}

#[cfg(unix)]
#[then("others can read the database")]
fn still_readable(s: &mut Journal) {
    use std::os::unix::fs::PermissionsExt;
    assert!(s.log.is_some(), "the log is not open");
    let mode = std::fs::metadata(&s.path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, READABLE, "mode of {}", s.path.display());
}
