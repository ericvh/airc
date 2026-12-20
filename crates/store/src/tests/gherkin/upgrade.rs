//! Steps of `upgrade/`: version fixtures, refusals, the caller's upgrade,
//! and the copy kept before an upgrade.

use super::{Journal, Outcome, file_bytes, records};
use crate::tests::scalar;
use crate::{Contents, Error, LEVEL, VERSION, copy, inspect, read_state_and_tail};
use cucumber::{given, then, when};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::path::Path;

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Build the historical schema directly, independently of the migration under test.
fn database(path: &Path, version: u32, contents: Contents) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA journal_mode = WAL;
         CREATE TABLE checkpoint (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             contents BLOB NOT NULL
         ) STRICT;
         CREATE TABLE records (
             position INTEGER PRIMARY KEY AUTOINCREMENT,
             record BLOB NOT NULL
         ) STRICT;",
    )
    .unwrap();
    if version >= 18 {
        db.execute_batch("CREATE TABLE rows (key BLOB PRIMARY KEY, value BLOB NOT NULL) STRICT;")
            .unwrap();
    }
    if version >= 32 {
        db.execute_batch(crate::PRIVATE_TABLE).unwrap();
    }
    if version >= 39 {
        db.execute_batch("ALTER TABLE checkpoint ADD COLUMN encoding INTEGER NOT NULL DEFAULT 1")
            .unwrap();
    }
    db.pragma_update(None, "user_version", version).unwrap();
    if let Some(value) = contents.checkpoint {
        // Version 17 stores the value as given, 18 to 38 as a zstd frame,
        // and 39 tags it: a short value is stored as given.
        if version >= 39 {
            db.execute(
                "INSERT INTO checkpoint VALUES (1, ?1, ?2)",
                rusqlite::params![value, crate::RAW],
            )
            .unwrap();
        } else {
            let stored = if version == 17 {
                value
            } else {
                zstd::bulk::compress(&value, LEVEL).unwrap()
            };
            db.execute("INSERT INTO checkpoint VALUES (1, ?1)", [stored])
                .unwrap();
        }
    }
    for row in contents.rows {
        db.execute("INSERT INTO rows VALUES (?1, ?2)", row).unwrap();
    }
    for record in contents.records {
        db.execute("INSERT INTO records (record) VALUES (?1)", [record])
            .unwrap();
    }
    drop(db);
    #[cfg(unix)]
    set_mode(path, 0o600);
}

fn contents(checkpoint: &str, key: &str, value: &str, records: Vec<Vec<u8>>) -> Contents {
    Contents {
        checkpoint: Some(checkpoint.as_bytes().to_vec()),
        rows: (!key.is_empty())
            .then(|| (Vec::from(key), Vec::from(value)))
            .into_iter()
            .collect(),
        records,
    }
}

fn sample() -> Contents {
    contents("state", "key", "value", vec![])
}

/// The v31 step creates private state in its migration transaction.
/// Opening the upgraded log also creates any missing tables, so this
/// observation uses the migration step directly.
#[test]
fn the_v31_migration_creates_private_state_transactionally() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.db");
    database(&path, 31, sample());
    let mut connection = Connection::open(&path).unwrap();
    let transaction = connection.transaction().unwrap();
    crate::step(&transaction, 31, &mut |_, _| {
        panic!("the version 31 migration runs no caller upgrade")
    })
    .unwrap();
    assert_eq!(
        scalar::<i64>(&transaction, "SELECT count(*) FROM private_state"),
        0
    );
    transaction.rollback().unwrap();

    let sql = "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'private_state')";
    let table_exists: bool = scalar(&connection, sql);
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
    regex = r#"^a database of version (\d+)(?: at "([^"]+)")? with the checkpoint "([^"]*)"(?:, the row "([^"]+)" with the value "([^"]*)",)? and (the records? .+)$"#
)]
fn database_with_contents(
    s: &mut Journal,
    version: u32,
    name: String,
    checkpoint: String,
    key: String,
    value: String,
    list: String,
) {
    assert!((17..=VERSION).contains(&version));
    assert_eq!(version == 17, key.is_empty(), "only version 17 has no row");
    let path = s.at(&name);
    let data = contents(&checkpoint, &key, &value, records(&list));
    database(&path, version, data);
    s.stage(&path);
}

#[given(
    regex = r"^a database of version (\d+) (?:without tables|with the layout of version (17|30|31|32))$"
)]
fn layout_stamped(s: &mut Journal, version: u32, layout: String) {
    let path = s.path.clone();
    match layout.as_str() {
        "" => {}
        "17" => database(&path, 17, Contents::default()),
        "32" => drop(crate::Log::open(&path).unwrap()),
        other => database(&path, other.parse().unwrap(), sample()),
    }
    stamp(&path, version);
    s.stage(&path);
}

#[given(regex = r"^(a path without a file|an empty file|a file that is not a database)$")]
fn invalid_file(s: &mut Journal, kind: String) {
    let path = s.path.clone();
    match kind.as_str() {
        "a path without a file" => assert!(!path.exists()),
        "an empty file" => std::fs::write(&path, []).unwrap(),
        _ => std::fs::write(
            &path,
            "airc-journal 2\nnot a database, and long enough to be read as one page header",
        )
        .unwrap(),
    }
    s.stage(&path);
}

#[given(regex = r#"^a directory at "([^"]+)"$"#)]
fn directory(s: &mut Journal, name: String) {
    std::fs::create_dir(s.at(&name)).unwrap();
}

#[given(regex = r#"^the database at "([^"]+)" has private state "([^"]+)"$"#)]
fn stage_private(s: &mut Journal, name: String, value: String) {
    let path = s.at(&name);
    let db = Connection::open(&path).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO private_state (key, value) VALUES (?1, ?2)",
        [b"private".as_slice(), value.as_bytes()],
    )
    .unwrap();
    drop(db);
    s.stage(&path);
}

#[given(
    regex = r#"^a (matching copy of|hard link to|copy with another version of|publicly readable copy of|symbolic link to a matching copy of) "([^"]+)" is at "([^"]+)"$"#
)]
fn database_copy(s: &mut Journal, kind: String, original: String, name: String) {
    let path = s.at(&name);
    let source = s.at(&original);
    match kind.as_str() {
        "hard link to" => std::fs::hard_link(source, &path).unwrap(),
        #[cfg(unix)]
        "symbolic link to a matching copy of" => {
            let target = s.at("copy.db");
            copy(&source, &target).unwrap();
            std::os::unix::fs::symlink(target, &path).unwrap();
        }
        "matching copy of" => copy(&source, &path).unwrap(),
        "copy with another version of" => {
            copy(&source, &path).unwrap();
            stamp(&path, inspect(&path).unwrap().unwrap() + 1);
        }
        #[cfg(unix)]
        "publicly readable copy of" => {
            copy(&source, &path).unwrap();
            set_mode(&path, 0o644);
        }
        _ => panic!("unsupported copy: {kind}"),
    }
    s.stage(&path);
}

#[given(
    regex = r#"^the caller's upgrade returns the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$"#
)]
fn rewrite_replaces(s: &mut Journal, checkpoint: String, key: String, value: String, list: String) {
    s.rewrite = Some(Ok(contents(&checkpoint, &key, &value, records(&list))));
}

#[given(regex = r#"^the caller's upgrade fails with "([^"]*)"$"#)]
fn rewrite_fails(s: &mut Journal, reason: String) {
    s.rewrite = Some(Err(reason));
}

// The process cannot stop inside a test. The caller's upgrade fails, which
// stops the upgrade after the copy is written, as a stop of the process does.
#[given(regex = r#"^an interrupted upgrade of "([^"]+)" left its copy at "([^"]+)"$"#)]
fn interrupted_upgrade(s: &mut Journal, name: String, copy_name: String) {
    s.rewrite = Some(Err("the upgrade stops".to_owned()));
    s.open(s.at(&name), true);
    let error = s.error();
    assert!(matches!(error, Error::Upgrade { .. }), "{error:?}");
    s.rewrite = None;
    let copy = s.at(&copy_name);
    assert!(copy.is_file(), "missing {}", copy.display());
    s.stage(&copy);
}

#[given(
    regex = r#"^the caller (opens|upgrades) (a new log|the log(?: again)?)(?: at "([^"]+)")?$"#
)]
#[when(regex = r#"^the caller (opens|upgrades) (a new log|the log(?: again)?)(?: at "([^"]+)")?$"#)]
fn open_log(s: &mut Journal, action: String, log: String, name: String) {
    let path = s.at(&name);
    let new = log == "a new log";
    if new {
        assert!(!path.exists(), "{} exists", path.display());
    }
    s.open(path, action == "upgrades");
    if new {
        s.contents();
    }
}

#[when(regex = r"^a reader reads the (version|checkpoint state and records)$")]
fn read_state(s: &mut Journal, what: String) {
    s.outcome = Some(if what == "version" {
        Outcome::Version(inspect(&s.path))
    } else {
        Outcome::StateAndTail(read_state_and_tail(&s.path))
    });
}

#[then(
    regex = r#"^(the reader gets|the caller's upgrade got) the checkpoint "([^"]*)" and (the records? .+?)(?: in order)?$"#
)]
fn reader_gets(s: &mut Journal, receiver: String, checkpoint: String, list: String) {
    let (value, tail) = if receiver == "the reader gets" {
        let Some(Outcome::StateAndTail(Ok(read))) = &s.outcome else {
            panic!("expected checkpoint and records, got {:?}", s.outcome);
        };
        (&read.checkpoint, &read.records)
    } else {
        let (_, given) = s.upgraded.last().expect("the caller's upgrade did not run");
        assert!(given.rows.is_empty(), "rows given: {:?}", given.rows);
        (&given.checkpoint, &given.records)
    };
    assert_eq!(value.as_deref(), Some(checkpoint.as_bytes()));
    assert_eq!(*tail, records(&list));
}

#[then(regex = r#"^the database(?: at "([^"]+)")? has version (\d+)$"#)]
fn has_version(s: &mut Journal, name: String, expected: u32) {
    let path = s.at(&name);
    let found = inspect(&path).unwrap();
    assert_eq!(found, Some(expected), "version of {}", path.display());
}

#[then(
    regex = r#"^the database of version 17 at "([^"]+)" has the checkpoint "([^"]*)" and (the records? .+)$"#
)]
fn version_17_contents(s: &mut Journal, name: String, checkpoint: String, list: String) {
    // Reads the layout of version 17 read-only, as `step` does, so that the
    // file stays as it is.
    let path = s.at(&name);
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(scalar::<u32>(&db, "PRAGMA user_version"), 17);
    let sql = "SELECT contents FROM checkpoint WHERE id = 1";
    assert_eq!(scalar::<Vec<u8>>(&db, sql), checkpoint.as_bytes());
    let sql = "SELECT record FROM records ORDER BY position";
    let mut query = db.prepare(sql).unwrap();
    let rows = query.query_map([], |row| row.get(0)).unwrap();
    let actual: Vec<Vec<u8>> = rows.collect::<Result<_, _>>().unwrap();
    assert_eq!(actual, records(&list), "records of {}", path.display());
}

#[then(
    regex = r#"^(?:the (?:file|database)(?: at "([^"]+)")? is unchanged|the store makes no file)$"#
)]
fn unchanged(s: &mut Journal, name: String) {
    let path = s.at(&name);
    let before = &s.staged[&path];
    let after = file_bytes(&path);
    assert_eq!(before.as_deref(), after.as_deref(), "{}", path.display());
}

#[then(regex = r#"^the directory at "([^"]+)" is empty$"#)]
fn directory_empty(s: &mut Journal, name: String) {
    let path = s.at(&name);
    let mut entries = std::fs::read_dir(&path).unwrap();
    assert!(entries.next().is_none(), "{}", path.display());
}

#[then(regex = r"^the store refuses version (\d+) and gives the current version (\d+)$")]
fn refuses_version(s: &mut Journal, found: u32, supported: u32) {
    let error = s.error();
    let Error::Version { found: actual, .. } = error else {
        panic!("{error:?}")
    };
    assert_eq!(*actual, found);
    let expected = format!("has format version {found}; this version reads {supported}");
    assert!(error.to_string().ends_with(&expected), "{error}");
}

#[then("the store refuses the file because it is not a database")]
fn refuses_file(s: &mut Journal) {
    let error = s.error();
    let Error::Sqlite { source, .. } = error else {
        panic!("{error:?}")
    };
    assert_eq!(source.sqlite_error_code(), Some(ErrorCode::NotADatabase));
}

#[then("the store finds no version")]
fn finds_no_version(s: &mut Journal) {
    assert!(
        matches!(s.outcome, Some(Outcome::Version(Ok(None)))),
        "{s:?}"
    );
}

#[then(
    regex = r#"^the store refuses the upgrade from version (\d+) (?:with "([^"]+)"|because "([^"]+)" is a conflicting copy)$"#
)]
fn refuses_upgrade(s: &mut Journal, version: u32, reason: String, copy: String) {
    let expected = if copy.is_empty() {
        reason
    } else {
        format!(
            "{} already exists and is not a private copy of this journal",
            s.at(&copy).display()
        )
    };
    let Error::Upgrade { from, detail, .. } = s.error() else {
        panic!("{:?}", s.error())
    };
    assert_eq!((*from, detail), (version, &expected));
}

#[then(regex = r"^the caller's upgrade (?:ran for version (\d+) only|did not run)$")]
fn upgrade_calls(s: &mut Journal, version: String) {
    let expected = (!version.is_empty()).then(|| version.parse::<u32>().unwrap());
    let versions: Vec<_> = s.upgraded.iter().map(|(version, _)| *version).collect();
    assert_eq!(versions, expected.as_slice());
}

#[then("the store makes no copy")]
fn no_copy(s: &mut Journal) {
    for entry in std::fs::read_dir(s.dir.path()).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(
            !name.to_string_lossy().contains(".db.v"),
            "unexpected {name:?}"
        );
    }
}

#[cfg(unix)]
#[given(regex = r#"^others can read the database(?: at "([^"]+)")?$"#)]
fn readable_original(s: &mut Journal, name: String) {
    let path = s.at(&name);
    s.log = None;
    s.outcome = None;
    set_mode(&path, 0o644);
    s.stage(&path);
}
