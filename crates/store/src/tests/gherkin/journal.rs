//! Steps of `journal/`: appends, checkpoints, rows, compaction, and erasure.

use super::{Journal, Outcome, records};
use crate::tests::scalar;
use crate::{COMPRESS_FROM, Change, Contents, Error, LEVEL};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use std::path::{Path, PathBuf};

/// The key of the row that holds a body or a value of several pages.
const ROW: &[u8] = b"entry";

/// What the row that holds a body keeps when a checkpoint replaces its
/// value. The body follows it in the row, so the replacement overwrites
/// only the start of the old value.
const KEPT: &[u8] = b"header:";

/// The length of the shortest part of a body that the erasure steps find.
const PART: usize = 16;

/// Bytes that the store's zstd level shortens, but by less than an eighth:
/// incompressible bytes whose last sixteenth repeats their start.
fn slightly_repeating(len: usize) -> Vec<u8> {
    let repeated = len / 16;
    let mut value = noise(len - repeated);
    value.extend_from_within(..repeated);
    let compressed = zstd::bulk::compress(&value, LEVEL).unwrap().len();
    assert!(
        compressed < len && compressed > len - len / 8,
        "{compressed} bytes from {len}"
    );
    value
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
    let size: u32 = scalar(&s.log.as_ref().unwrap().connection, "PRAGMA page_size");
    size.try_into().unwrap()
}

#[given(regex = r#"^the caller appends (no records|the records? "[^"]*"(?:, "[^"]*")*)$"#)]
#[when(regex = r#"^the caller appends (no records|the records? "[^"]*"(?:, "[^"]*")*)$"#)]
fn append(s: &mut Journal, list: String) {
    let records = records(&list);
    s.log().append(records.iter().map(Vec::as_slice)).unwrap();
}

#[when(
    regex = r#"^the caller writes "([^"]+)" expecting (?:no private state|private state "([^"]+)")$"#
)]
fn replace_private(s: &mut Journal, value: String, prior: String) {
    let old = (!prior.is_empty()).then_some(prior.as_bytes());
    let changed = s
        .log()
        .compare_exchange_private(b"private", old, value.as_bytes())
        .unwrap();
    s.outcome = Some(Outcome::Replaced(changed));
}

#[when("the caller saves private keys of different widths out of order")]
fn page_keys(s: &mut Journal) {
    let keys: &[&[u8]] = &[&[255, 0], &[0], &[1, 0], &[0, 0], &[1, 0, 0]];
    s.log()
        .append_with_private([], keys.iter().map(|key| Change::Put(key, b"value")))
        .unwrap();
}

#[then("two private keys fit the first page and one remains on the next")]
fn key_pages(s: &mut Journal) {
    let log = s.log();
    assert!(log.private_page::<2>(None, 0, 5).unwrap().is_empty());
    let first = log.private_page::<2>(None, 2, 5).unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].key, [0, 0]);
    assert_eq!(first[1].key, [1, 0]);
    assert_eq!(first[1].value.as_deref(), Some(&b"value"[..]));
    let next = log.private_page(Some(&first[1].key), 2, 4).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].key, [255, 0]);
    assert!(next[0].value.is_none());
    assert!(
        log.private_page(Some(&next[0].key), 2, 5)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        log.private(&next[0].key).unwrap().as_deref(),
        Some(&b"value"[..])
    );
}

#[when("the caller records a block")]
fn block(s: &mut Journal) {
    s.log()
        .append_with_private([], Some(Change::Put(b"block", b"present")))
        .unwrap();
}

#[when(regex = r"^the caller attempts a guarded (insert|update|retry)$")]
fn guarded(s: &mut Journal, operation: String) {
    let old = (operation != "insert").then_some(&b"pending"[..]);
    let new = (operation != "retry").then_some(&b"pending"[..]);
    let changed = s
        .log()
        .commit_private(b"private", old, new, Some(b"block"))
        .unwrap();
    s.outcome = Some(Outcome::Replaced(changed));
}

#[then(regex = r"^the conditional write (succeeds|is stale)$")]
fn replaced(s: &mut Journal, outcome: String) {
    let Some(Outcome::Replaced(changed)) = s.outcome else {
        panic!("no conditional write");
    };
    assert_eq!(changed, outcome == "succeeds");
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
    let prior_records: i64 = scalar(connection, "SELECT count(*) FROM records");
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

#[when(regex = r#"^the caller appends "([^"]+)" with join progress and private state "([^"]+)"$"#)]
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
        let Error::Sqlite { path, source } = error else {
            panic!("{error:?}")
        };
        assert_eq!(path, &s.path);
        let rusqlite::Error::SqliteFailure(code, Some(message)) = source else {
            panic!("{source}")
        };
        assert_eq!(code.code, rusqlite::ErrorCode::ConstraintViolation);
        assert_eq!(message, "private state write refused");
    }
}

#[then(
    regex = r#"^the log gives (?:(the private state|join progress) "([^"]+)"|no join progress)$"#
)]
fn private_value(s: &mut Journal, item: String, value: String) {
    let actual = s.log.as_ref().unwrap().private(private_key(&item)).unwrap();
    let expected = (!item.is_empty()).then(|| value.into_bytes());
    assert_eq!(actual, expected, "{item}");
}

/// The key of a private value the steps name; join progress when empty.
fn private_key(item: &str) -> &'static [u8] {
    match item {
        "the private state" => b"private",
        _ => b"progress",
    }
}

/// Reads one private value with [`crate::read_private`], after the caller
/// closed the log.
#[then(
    regex = r#"^a read of the closed journal gives (?:(the private state|join progress) "([^"]+)"|no join progress)$"#
)]
fn closed_private_value(s: &mut Journal, item: String, value: String) {
    s.log = None;
    let actual = crate::read_private(&s.path, private_key(&item)).unwrap();
    let expected = (!item.is_empty()).then(|| value.into_bytes());
    assert_eq!(actual, expected, "{item}");
}

#[given(regex = r"^a (record|row) of the log holds a body$")]
fn stored_body(s: &mut Journal, location: String) {
    let body = noise(2 * page_size(s));
    if location == "record" {
        s.log().append([body.as_slice()]).unwrap();
    } else {
        let value = [KEPT, &body].concat();
        s.log()
            .checkpoint(b"state", [Change::Put(ROW, &value)])
            .unwrap();
    }
    assert!(
        part_of_body(&s.path, &body).is_some(),
        "the body must be present before erasure"
    );
    s.body = Some(body);
}

/// A checkpoint value: a quoted literal, or generated data of two SQLite
/// pages, or of the length the step names relative to the compression
/// threshold.
#[given(
    regex = r#"^the caller writes the checkpoint ("[^"]*"|with (?:incompressible|repeating|slightly repeating) data)(?: of the compression threshold( - 1)? bytes)?( with these row changes:)?$"#
)]
#[when(
    regex = r#"^the caller writes the checkpoint ("[^"]*"|with (?:incompressible|repeating|slightly repeating) data)(?: of the compression threshold( - 1)? bytes)?( with these row changes:)?$"#
)]
fn checkpoint(s: &mut Journal, value: String, below: String, table: String, step: &Step) {
    let length = if step.value.contains(" of the compression threshold") {
        COMPRESS_FROM - usize::from(!below.is_empty())
    } else {
        // Span two SQLite pages.
        2 * page_size(s)
    };
    let value = match value.as_str() {
        "with incompressible data" => noise(length),
        "with repeating data" => (0..34u8).cycle().take(length).collect(),
        "with slightly repeating data" => slightly_repeating(length),
        literal => Vec::from(literal.trim_matches('"')),
    };
    assert_eq!(step.table.is_some(), !table.is_empty());
    s.log().checkpoint(&value, row_changes(step)).unwrap();
    s.written = Some(value);
}

/// The row changes of a step's table, none without a table.
fn row_changes(step: &Step) -> impl Iterator<Item = Change<'_>> {
    step.table
        .iter()
        .flat_map(|_| cucumber::arguments::rows(step, ["Change", "Key", "Value"]))
        .map(|[change, key, value]| match change.as_str() {
            "put" => Change::Put(key.as_bytes(), value.as_bytes()),
            "delete" => {
                assert!(value.is_empty(), "a deletion of {key:?} has no value");
                Change::Delete(key.as_bytes())
            }
            other => panic!("unknown row change {other:?}"),
        })
}

#[when(regex = r#"^the caller appends the record "([^"]+)" with these row changes:$"#)]
fn append_with_rows(s: &mut Journal, record: String, step: &Step) {
    s.log()
        .append_with_rows([record.as_bytes()], row_changes(step), None)
        .unwrap();
}

#[given("a row of the log holds a value of several pages")]
fn row_of_several_pages(s: &mut Journal) {
    // A compaction moves each change from the write-ahead log into the
    // database, so that the size of the database shows the change.
    let without = file_size(&s.path);
    let value = noise(8 * page_size(s));
    s.log()
        .checkpoint(b"state", [Change::Put(ROW, &value)])
        .unwrap();
    s.log().compact().unwrap();
    let with = file_size(&s.path);
    assert!(
        with > without,
        "row did not grow database: {with} <= {without}"
    );
    s.without_row = Some(without);
}

#[given("the caller tries to compact the log")]
#[when("the caller tries to compact the log")]
fn try_compact(s: &mut Journal) {
    s.compaction = Some(s.log().compact());
}

#[given("a reader is reading the log")]
fn read_transaction(s: &mut Journal) {
    s.reader = Some(crate::tests::live_reader(&s.path));
}

#[when("the reader stops reading the log")]
fn end_read_transaction(s: &mut Journal) {
    s.reader.take().unwrap().execute_batch("COMMIT").unwrap();
}

#[given(regex = r"^the compaction (succeeds|is blocked by a live reader)$")]
#[then(regex = r"^the compaction (succeeds|is blocked by a live reader)$")]
fn compaction_result(s: &mut Journal, expected: String) {
    let result = s.compaction.as_ref().expect("try to compact first");
    if expected == "succeeds" {
        result.as_ref().unwrap();
    } else {
        assert!(
            matches!(result, Err(Error::Busy(path)) if *path == s.path),
            "{result:?}"
        );
    }
}

// The process cannot stop inside a test. The step inserts the records in a
// transaction of the log, as an append does, and closes the log with neither
// a commit nor a rollback, as a stop of the process does.
#[when(regex = r"^the process stops before the end of an append that wrote (the records? .+)$")]
fn uncommitted(s: &mut Journal, list: String) {
    let mut log = s.log.take().expect("open the log first");
    s.outcome = None;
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
    // A zstd frame starts with the bytes 28 B5 2F FD; these bytes do not.
    let sql = "UPDATE checkpoint SET contents = x'00010203'";
    assert_eq!(s.log().connection.execute(sql, []).unwrap(), 1);
}

#[given("the stored checkpoint value of the log has an encoding the store does not know")]
fn unknown_encoding(s: &mut Journal) {
    // 0 is the value as given and 1 a zstd frame.
    let sql = "UPDATE checkpoint SET encoding = 7";
    assert_eq!(s.log().connection.execute(sql, []).unwrap(), 1);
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

#[then(regex = r#"^the log gives the checkpoint ("[^"]*"|value that the caller wrote)$"#)]
fn holds_checkpoint(s: &mut Journal, expected: String) {
    let value = if expected.starts_with('"') {
        expected.trim_matches('"').as_bytes()
    } else {
        s.written.as_deref().expect("write a checkpoint first")
    };
    assert_eq!(s.contents().checkpoint.as_deref(), Some(value));
}

#[then(regex = r"^the log gives (no records|the records? .+?)(?: in order)?$")]
fn holds_records(s: &mut Journal, list: String) {
    assert_eq!(s.contents().records, records(&list));
}

#[then("the log gives these rows:")]
fn holds_rows(s: &mut Journal, step: &Step) {
    let expected: Vec<_> = cucumber::arguments::rows(step, ["Key", "Value"])
        .map(|[key, value]| (key.as_bytes().to_vec(), value.as_bytes().to_vec()))
        .collect();
    assert_eq!(s.contents().rows, expected, "rows in key order");
}

#[then("the database stores the checkpoint value in fewer bytes than the value")]
fn compressed(s: &mut Journal) {
    let written = s.written.as_ref().expect("write a checkpoint first").len();
    let sql = "SELECT length(contents) FROM checkpoint";
    let stored: i64 = scalar(&s.log.as_ref().unwrap().connection, sql);
    assert!(
        usize::try_from(stored).unwrap() < written,
        "{stored} >= {written}"
    );
}

#[then("the database stores the checkpoint value as it is")]
fn stored_as_given(s: &mut Journal) {
    let written = s.written.as_ref().expect("write a checkpoint first");
    let stored: Vec<u8> = scalar(
        &s.log.as_ref().unwrap().connection,
        "SELECT contents FROM checkpoint",
    );
    assert_eq!(&stored, written);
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
            let bytes = super::file_bytes(&file)?;
            let offset = bytes.windows(PART).position(|part| parts.contains(part))?;
            Some((file, offset))
        })
}

#[then("no part of the body is in the database or in its write-ahead log")]
fn body_erased(s: &mut Journal) {
    let body = s.body.as_ref().expect("store a body first");
    let found = part_of_body(&s.path, body);
    assert!(found.is_none(), "{PART} body bytes remain at {found:?}");
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

#[then("the database is not larger than the compacted database was without the row")]
fn not_larger_than_without_row(s: &mut Journal) {
    let without = s.without_row.expect("store a row of several pages first");
    let size = file_size(&s.path);
    assert!(size <= without, "compacted size {size} exceeds {without}");
}

#[then("the write-ahead log of the database is empty")]
fn wal_empty(s: &mut Journal) {
    let wal = wal_of(&s.path);
    let size = std::fs::metadata(&wal).map_or(0, |file| file.len());
    assert_eq!(size, 0, "bytes of {}", wal.display());
}

#[then(
    regex = r#"^the (write-ahead log of the )?database(?: at "([^"]+)")? is readable by the user only$"#
)]
fn readable_by_user(s: &mut Journal, wal: String, name: String) {
    let path = s.at(&name);
    let file = if wal.is_empty() { path } else { wal_of(&path) };
    let private = airc_state::files::private_file(&file).unwrap();
    assert!(private, "not private: {}", file.display());
}

#[cfg(unix)]
#[then("others can read the database")]
fn still_readable(s: &mut Journal) {
    use std::os::unix::fs::PermissionsExt;
    assert!(s.log.is_some(), "the log is not open");
    let mode = std::fs::metadata(&s.path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "mode of {}", s.path.display());
}

#[given("the caller has a row reader of the log")]
fn row_reader(s: &mut Journal) {
    s.row_reader = Some(s.log.as_ref().expect("an open log").row_reader().unwrap());
}

#[when(regex = r#"^the row reader reads the row "([^"]+)"$"#)]
fn read_row(s: &mut Journal, key: String) {
    if s.row_reader.is_none() {
        row_reader(s);
    }
    s.row = Some(s.row_reader.as_ref().unwrap().row(key.as_bytes()));
}

#[then(regex = r#"^the row reader gives (no row|"[^"]*")$"#)]
fn row_given(s: &mut Journal, expected: String) {
    let row = s.row.take().expect("a row read").unwrap();
    let expected = expected
        .strip_prefix('"')
        .map(|value| value.trim_end_matches('"').as_bytes().to_vec());
    assert_eq!(row, expected);
}
