//! Steps of `upgrade/`: version fixtures, refusals, the caller's upgrade,
//! and the copy kept before an upgrade.

use super::{Journal, Outcome, Rewrite, records};
use crate::{Error, LEVEL, VERSION, copy, inspect, read_state_and_tail};
use cucumber::{given, then, when};
use rusqlite::Connection;
use std::path::Path;

/// Gives the file at `path` mode 0600, the mode in which the store creates a
/// journal, so that the copy-path checks other than the mode are reached.
fn make_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Writes a database as version 17 wrote it: an uncompressed checkpoint
/// and no rows.
fn version_17(path: &Path, checkpoint: Option<&[u8]>, records: &[Vec<u8>]) {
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
    drop(connection);
    make_private(path);
}

/// Writes a database in the layout that versions 18 to 31 share: a
/// compressed checkpoint, rows, and records.
fn version_with_rows(
    path: &Path,
    version: u32,
    checkpoint: &[u8],
    row: (&[u8], &[u8]),
    records: &[Vec<u8>],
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
    if version >= 32 {
        connection.execute_batch(crate::PRIVATE_TABLE).unwrap();
    }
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
    connection
        .execute(
            "INSERT INTO rows (key, value) VALUES (?1, ?2)",
            [row.0, row.1],
        )
        .unwrap();
    for record in records {
        connection
            .execute("INSERT INTO records (record) VALUES (?1)", [record])
            .unwrap();
    }
    drop(connection);
    make_private(path);
}

/// The v31 step creates private state in its migration transaction.
/// Opening the upgraded log also creates any missing tables, so this
/// observation uses the migration step directly.
#[test]
fn the_v31_migration_creates_private_state_transactionally() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.db");
    version_with_rows(&path, 31, b"state", (b"key", b"value"), &[]);
    let mut connection = Connection::open(&path).unwrap();
    let transaction = connection.transaction().unwrap();
    crate::step(&transaction, 31, &mut |_, _| {
        panic!("the version 31 migration runs no caller upgrade")
    })
    .unwrap();
    let count: i64 = transaction
        .query_row("SELECT count(*) FROM private_state", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    transaction.rollback().unwrap();

    let table_exists: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'private_state')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!table_exists, "the private table survived rollback");
}

/// Writes `version` as the version of the database at `path`.
fn stamp(path: &Path, version: u32) {
    Connection::open(path)
        .unwrap()
        .pragma_update(None, "user_version", version)
        .unwrap();
}

#[given(
    regex = r#"^a database of version 17(?: at "([^"]+)")? with (no checkpoint|the checkpoint "[^"]*") and (no records|the records? .+)$"#
)]
fn database_17(s: &mut Journal, name: String, checkpoint: String, list: String) {
    let path = s.at(&name);
    let checkpoint = checkpoint
        .strip_prefix("the checkpoint \"")
        .map(|value| value.trim_end_matches('"').as_bytes().to_vec());
    version_17(&path, checkpoint.as_deref(), &records(&list));
    s.stage(&path);
}

#[given(
    regex = r#"^a database of version (\d+)(?: at "([^"]+)")? with the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$"#
)]
fn database_with_rows(
    s: &mut Journal,
    version: u32,
    name: String,
    checkpoint: String,
    key: String,
    value: String,
    list: String,
) {
    assert!(
        (18..=VERSION).contains(&version),
        "versions 18 to {VERSION} have rows"
    );
    let path = s.at(&name);
    version_with_rows(
        &path,
        version,
        checkpoint.as_bytes(),
        (key.as_bytes(), value.as_bytes()),
        &records(&list),
    );
    s.stage(&path);
}

#[given(regex = r#"^a database of version (\d+) without tables(?: at "([^"]+)")?$"#)]
fn empty_stamped(s: &mut Journal, version: u32, name: String) {
    let path = s.at(&name);
    stamp(&path, version);
    s.stage(&path);
}

#[given(
    regex = r#"^a database of version (\d+) with the layout of version (17|30|31|32)(?: at "([^"]+)")?$"#
)]
fn layout_stamped(s: &mut Journal, version: u32, layout: u32, name: String) {
    let path = s.at(&name);
    if layout == 17 {
        version_17(&path, None, &[]);
    } else if layout < 32 {
        version_with_rows(&path, layout, b"state", (b"key", b"value"), &[]);
    } else {
        drop(crate::Log::open(&path).unwrap());
    }
    stamp(&path, version);
    s.stage(&path);
}

#[given(regex = r#"^a file that is not a database(?: at "([^"]+)")?$"#)]
fn not_a_database(s: &mut Journal, name: String) {
    let path = s.at(&name);
    std::fs::write(
        &path,
        b"airc-journal 2\nnot a database, and long enough to be read as one page header",
    )
    .unwrap();
    s.stage(&path);
}

#[given(regex = r#"^an empty file(?: at "([^"]+)")?$"#)]
fn empty_file(s: &mut Journal, name: String) {
    let path = s.at(&name);
    std::fs::write(&path, b"").unwrap();
    s.stage(&path);
}

#[given(regex = r#"^(?:no file at "([^"]+)"|a path without a file)$"#)]
fn no_file(s: &mut Journal, name: String) {
    let path = s.at(&name);
    s.stage(&path);
    assert_eq!(s.staged[&path], None, "{} exists", path.display());
}

#[given(regex = r#"^a directory at "([^"]+)"$"#)]
fn directory(s: &mut Journal, name: String) {
    std::fs::create_dir(s.at(&name)).unwrap();
}

#[given(regex = r#"^a copy of another database of version 17 is at "([^"]+)"$"#)]
fn unrelated_copy(s: &mut Journal, name: String) {
    let other = s.at("unrelated.db");
    version_17(&other, Some(b"kept"), &[b"other".to_vec()]);
    let path = s.at(&name);
    copy(&other, &path).unwrap();
    s.stage(&path);
}

#[given(regex = r#"^a copy of "([^"]+)" with another version is at "([^"]+)"$"#)]
fn other_version_copy(s: &mut Journal, original: String, name: String) {
    let path = s.at(&name);
    copy(&s.at(&original), &path).unwrap();
    let version = inspect(&path).unwrap().expect("a version");
    stamp(&path, version + 1);
    s.stage(&path);
}

#[given(regex = r#"^a hard link to "([^"]+)" is at "([^"]+)"$"#)]
fn hard_link(s: &mut Journal, original: String, name: String) {
    let path = s.at(&name);
    std::fs::hard_link(s.at(&original), &path).unwrap();
    s.stage(&path);
}

#[given(regex = r#"^a matching copy of "([^"]+)" is at "([^"]+)"$"#)]
fn same_contents_copy(s: &mut Journal, original: String, name: String) {
    let path = s.at(&name);
    copy(&s.at(&original), &path).unwrap();
    s.stage(&path);
}

#[cfg(unix)]
#[given(regex = r#"^a copy of "([^"]+)" that others can read is at "([^"]+)"$"#)]
fn readable_copy(s: &mut Journal, original: String, name: String) {
    use std::os::unix::fs::PermissionsExt;
    let path = s.at(&name);
    copy(&s.at(&original), &path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    s.stage(&path);
}

#[cfg(unix)]
#[given(regex = r#"^a symbolic link to a matching copy of "([^"]+)" is at "([^"]+)"$"#)]
fn linked_copy(s: &mut Journal, original: String, name: String) {
    let target = s.at("copy.db");
    copy(&s.at(&original), &target).unwrap();
    let path = s.at(&name);
    std::os::unix::fs::symlink(&target, &path).unwrap();
    s.stage(&path);
}

#[given(
    regex = r#"^the caller's upgrade returns the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$"#
)]
fn rewrite_replaces(s: &mut Journal, checkpoint: String, key: String, value: String, list: String) {
    s.rewrite = Rewrite::Replace {
        checkpoint: checkpoint.into_bytes(),
        row: (key.into_bytes(), value.into_bytes()),
        records: records(&list),
    };
}

#[given(regex = r#"^the caller's upgrade fails with "([^"]*)"$"#)]
fn rewrite_fails(s: &mut Journal, reason: String) {
    s.rewrite = Rewrite::Fail(reason);
}

// The process cannot stop inside a test. The caller's upgrade fails, which
// stops the upgrade after the copy is written, as a stop of the process does.
#[given(regex = r#"^an interrupted upgrade of "([^"]+)" left its copy at "([^"]+)"$"#)]
fn interrupted_upgrade(s: &mut Journal, name: String, copy_name: String) {
    s.rewrite = Rewrite::Fail("the upgrade stops".to_owned());
    s.upgrade(s.at(&name));
    assert!(
        matches!(s.error(), Error::Upgrade { .. }),
        "expected a failed upgrade, got {:?}",
        s.error()
    );
    s.rewrite = Rewrite::Keep;
    let copy = s.at(&copy_name);
    assert!(
        copy.is_file(),
        "the failed upgrade left no {}",
        copy.display()
    );
    s.stage(&copy);
}

#[when(regex = r#"^the caller opens the log(?: at "([^"]+)")?$"#)]
fn open_named(s: &mut Journal, name: String) {
    s.open(s.at(&name));
}

#[given(regex = r#"^the caller upgrades the log(?: at "([^"]+)")?$"#)]
#[when(regex = r#"^the caller upgrades the log(?: at "([^"]+)")?$"#)]
fn upgrade(s: &mut Journal, name: String) {
    s.upgrade(s.at(&name));
}

#[when(regex = r#"^a reader reads the version(?: of "([^"]+)")?$"#)]
fn read_version(s: &mut Journal, name: String) {
    s.read_version(&s.at(&name));
}

#[when(regex = r#"^a reader reads the checkpoint state and records(?: of "([^"]+)")?$"#)]
fn read_state(s: &mut Journal, name: String) {
    let read = read_state_and_tail(&s.at(&name));
    s.outcome = Some(Outcome::StateAndTail(read));
}

#[then(
    regex = r#"^the reader gets the checkpoint "([^"]*)" and (the records? .+?)(?: in order)?$"#
)]
fn reader_gets(s: &mut Journal, checkpoint: String, list: String) {
    let Some(Outcome::StateAndTail(Ok(read))) = &s.outcome else {
        panic!(
            "expected a read checkpoint and records, got {:?}",
            s.outcome
        );
    };
    assert_eq!(
        read.checkpoint.as_deref(),
        Some(checkpoint.as_bytes()),
        "checkpoint"
    );
    assert_eq!(read.records, records(&list), "records");
}

#[then(regex = r#"^the database(?: at "([^"]+)")? has version (\d+)$"#)]
fn has_version(s: &mut Journal, name: String, expected: u32) {
    let path = s.at(&name);
    let found = inspect(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(found, Some(expected), "version of {}", path.display());
}

#[then(
    regex = r#"^the database of version 17 at "([^"]+)" has the checkpoint "([^"]*)" and (the records? .+)$"#
)]
fn version_17_contents(s: &mut Journal, name: String, checkpoint: String, list: String) {
    // Reads the layout of version 17 read-only, as `step` does, so that the
    // file stays as it is.
    let path = s.at(&name);
    let connection =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let version: u32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 17, "version of {}", path.display());
    let actual: Vec<u8> = connection
        .query_row("SELECT contents FROM checkpoint WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        actual,
        checkpoint.as_bytes(),
        "checkpoint of {}",
        path.display()
    );
    let mut statement = connection
        .prepare("SELECT record FROM records ORDER BY position")
        .unwrap();
    let actual: Vec<Vec<u8>> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(actual, records(&list), "records of {}", path.display());
}

#[then(
    regex = r#"^(?:the (?:file|database)(?: at "([^"]+)")? is unchanged|the store makes no file)$"#
)]
fn unchanged(s: &mut Journal, name: String) {
    let path = s.at(&name);
    let staged = s
        .staged
        .get(&path)
        .unwrap_or_else(|| panic!("no fixture wrote {}", path.display()));
    let actual = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("{}: {error}", path.display()),
    };
    assert!(
        actual == *staged,
        "{} changed: {:?} bytes before, {:?} after",
        path.display(),
        staged.as_ref().map(Vec::len),
        actual.as_ref().map(Vec::len)
    );
}

#[then(regex = r#"^the directory at "([^"]+)" is empty$"#)]
fn directory_empty(s: &mut Journal, name: String) {
    let path = s.at(&name);
    let entries: Vec<_> = std::fs::read_dir(&path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(entries.is_empty(), "{} holds {entries:?}", path.display());
}

#[then(regex = r"^the store refuses version (\d+) and gives the current version (\d+)$")]
fn refuses_version(s: &mut Journal, found: u32, supported: u32) {
    let error = s.error();
    assert!(
        matches!(error, Error::Version { found: actual, .. } if *actual == found),
        "expected a refusal of version {found}, got {error:?}"
    );
    let message = error.to_string();
    let expected = format!("has format version {found}; this version reads {supported}");
    assert!(
        message.ends_with(&expected),
        "{message:?} does not end with {expected:?}"
    );
}

#[then("the store refuses the file because it is not a database")]
fn refuses_file(s: &mut Journal) {
    let error = s.error();
    assert!(
        matches!(error, Error::Sqlite { source, .. }
            if source.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase)),
        "expected a file that is not a database, got {error:?}"
    );
}

#[then("the store finds no version")]
fn finds_no_version(s: &mut Journal) {
    assert!(
        matches!(s.outcome, Some(Outcome::Version(Ok(None)))),
        "expected no version, got {:?}",
        s.outcome
    );
}

#[then(regex = r#"^the store refuses the upgrade from version (\d+) with "([^"]*)"$"#)]
fn refuses_upgrade(s: &mut Journal, from: u32, reason: String) {
    let error = s.error();
    assert!(
        matches!(error, Error::Upgrade { from: actual, detail, .. }
            if *actual == from && *detail == reason),
        "expected the upgrade from {from} to fail with {reason:?}, got {error:?}"
    );
}

#[then(
    regex = r#"^the store refuses the upgrade from version (\d+) because "([^"]+)" is a conflicting copy$"#
)]
fn refuses_backup(s: &mut Journal, from: u32, name: String) {
    let reason = format!(
        "{} already exists and is not a private copy of this journal",
        s.at(&name).display()
    );
    refuses_upgrade(s, from, reason);
}

#[then(regex = r"^the caller's upgrade ran for version (\d+) only$")]
fn upgraded_from(s: &mut Journal, from: u32) {
    let versions: Vec<u32> = s.upgraded.iter().map(|(version, _)| *version).collect();
    assert_eq!(versions, [from], "versions the caller's upgrade was given");
}

#[then("the caller's upgrade did not run")]
fn upgraded_nothing(s: &mut Journal) {
    let versions: Vec<u32> = s.upgraded.iter().map(|(version, _)| *version).collect();
    assert!(
        versions.is_empty(),
        "the caller's upgrade ran from {versions:?}"
    );
}

#[then(regex = r#"^the caller's upgrade got the checkpoint "([^"]*)" and (the records? .+)$"#)]
fn caller_got(s: &mut Journal, checkpoint: String, list: String) {
    let (_, given) = s.upgraded.last().expect("the caller's upgrade did not run");
    assert_eq!(
        given.checkpoint.as_deref(),
        Some(checkpoint.as_bytes()),
        "checkpoint given"
    );
    assert!(given.rows.is_empty(), "rows given: {:?}", given.rows);
    assert_eq!(given.records, records(&list), "records given");
}

#[then("the store makes no copy")]
fn no_copy(s: &mut Journal) {
    let copies: Vec<_> = std::fs::read_dir(s.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().contains(".db.v"))
        .collect();
    assert!(copies.is_empty(), "the store made {copies:?}");
}

#[cfg(unix)]
#[given(regex = r#"^others can read the database at "([^"]+)"$"#)]
fn readable_original(s: &mut Journal, name: String) {
    use std::os::unix::fs::PermissionsExt;
    let path = s.at(&name);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    s.stage(&path);
}
