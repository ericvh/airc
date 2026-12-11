//! Executable features of the store, in `tests/features/`: the runner, the
//! scenario state, and the operations its steps share.
//!
//! The bindings run in the crate's test module because some steps act on
//! the private connection of [`Log`]: an uncommitted insert, a changed
//! stored checkpoint, the busy timeout, and the stored size of the
//! checkpoint. The other steps use the public interface.

mod journal;
mod upgrade;

use crate::{Contents, Error, Log, StateAndTail, inspect};
use cucumber::World;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the last operation on a file gave.
#[derive(Debug)]
enum Outcome {
    /// The result of appending journal records and private updates together.
    Appended(Result<(), Error>),
    /// [`Log::open`] or [`Log::open_upgrading`].
    Opened(Result<Contents, Error>),
    /// [`inspect`].
    Version(Result<Option<u32>, Error>),
    /// [`crate::read_state_and_tail`].
    StateAndTail(Result<StateAndTail, Error>),
}

/// What the caller's upgrade does with the contents it is given.
#[derive(Debug, Default)]
enum Rewrite {
    /// Gives them back as they are.
    #[default]
    Keep,
    /// Replaces the checkpoint, the rows, and the records.
    Replace {
        checkpoint: Vec<u8>,
        row: (Vec<u8>, Vec<u8>),
        records: Vec<Vec<u8>>,
    },
    /// Fails with this reason.
    Fail(String),
}

/// The state of one scenario: a temporary directory and what the caller,
/// the reader, and the caller's upgrade did in it.
#[derive(World)]
#[world(init = Self::new)]
pub(super) struct Journal {
    dir: tempfile::TempDir,
    /// The database the caller last opened.
    path: PathBuf,
    /// The open log, if the caller has one.
    log: Option<Log>,
    outcome: Option<Outcome>,
    /// The bytes of each file as the fixture wrote it; `None` for no file.
    staged: BTreeMap<PathBuf, Option<Vec<u8>>>,
    rewrite: Rewrite,
    /// The version and contents of each call to the caller's upgrade
    /// during the last upgrade.
    upgraded: Vec<(u32, Contents)>,
    /// A connection that holds a read transaction.
    reader: Option<Connection>,
    /// The result of the last compaction the caller tried, and its time.
    compaction: Option<(Result<(), Error>, Duration)>,
    /// Whether the caller changed or closed the log since the last
    /// opening, so that the contents that opening gave are out of date.
    stale: bool,
    /// The size of the database before a row of several pages was put.
    without_row: Option<u64>,
    /// The checkpoint value the caller last wrote.
    written: Option<Vec<u8>>,
    /// The body that a record or a row holds, for the erasure observation.
    body: Option<Vec<u8>>,
}

impl fmt::Debug for Journal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Journal")
            .field("dir", &self.dir.path())
            .field("path", &self.path)
            .field("outcome", &self.outcome)
            .field("staged", &self.staged.keys().collect::<Vec<_>>())
            .field("rewrite", &self.rewrite)
            .field("upgraded", &self.upgraded)
            .finish_non_exhaustive()
    }
}

impl Journal {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.db");
        Self {
            dir,
            path,
            log: None,
            outcome: None,
            staged: BTreeMap::new(),
            rewrite: Rewrite::default(),
            upgraded: Vec::new(),
            reader: None,
            compaction: None,
            stale: false,
            without_row: None,
            written: None,
            body: None,
        }
    }

    /// The path that `name` gives in the scenario's directory. `\xNN` in
    /// `name` stands for the byte NN, which on Unix need not be UTF-8.
    fn at(&self, name: &str) -> PathBuf {
        // A step that names no path acts on the database of the scenario.
        let name = if name.is_empty() { "journal.db" } else { name };
        let mut bytes = Vec::new();
        let mut rest = name.as_bytes();
        while let Some((&first, tail)) = rest.split_first() {
            if let Some(hex) = rest.strip_prefix(b"\\x") {
                let digits = std::str::from_utf8(&hex[..2]).unwrap();
                bytes.push(u8::from_str_radix(digits, 16).unwrap());
                rest = &hex[2..];
            } else {
                bytes.push(first);
                rest = tail;
            }
        }
        #[cfg(unix)]
        let relative =
            PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&bytes));
        #[cfg(not(unix))]
        let relative = PathBuf::from(String::from_utf8(bytes).unwrap());
        self.dir.path().join(relative)
    }

    /// Keeps the bytes of the file at `path`, to compare them later.
    fn stage(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => panic!("{}: {error}", path.display()),
        };
        self.staged.insert(path.to_owned(), bytes);
    }

    /// Closes the open log and opens the database at `path` with
    /// [`Log::open`].
    fn open(&mut self, path: PathBuf) {
        self.log = None;
        let opened = Log::open(&path).map(|(log, contents)| {
            self.log = Some(log);
            contents
        });
        self.path = path;
        self.outcome = Some(Outcome::Opened(opened));
        self.stale = false;
    }

    /// Closes the open log and opens the database at `path` with
    /// [`Log::open_upgrading`] and the caller's upgrade.
    fn upgrade(&mut self, path: PathBuf) {
        self.log = None;
        self.upgraded.clear();
        let (rewrite, upgraded) = (&self.rewrite, &mut self.upgraded);
        let opened = Log::open_upgrading(&path, &mut |from, held| {
            upgraded.push((from, copy_of(&held)));
            match rewrite {
                Rewrite::Keep => Ok(held),
                Rewrite::Replace {
                    checkpoint,
                    row,
                    records,
                } => Ok(Contents {
                    checkpoint: Some(checkpoint.clone()),
                    rows: vec![row.clone()],
                    records: records.clone(),
                }),
                Rewrite::Fail(reason) => Err(reason.clone()),
            }
        })
        .map(|(log, contents)| {
            self.log = Some(log);
            contents
        });
        self.path = path;
        self.outcome = Some(Outcome::Opened(opened));
        self.stale = false;
    }

    /// Reads the version of the file at `path` with [`inspect`].
    fn read_version(&mut self, path: &Path) {
        self.outcome = Some(Outcome::Version(inspect(path)));
    }

    /// The open log. Its contents are out of date from here until the next
    /// opening.
    fn log(&mut self) -> &mut Log {
        self.stale = true;
        self.log.as_mut().expect("open the log first")
    }

    /// The contents the last opening gave.
    ///
    /// # Panics
    ///
    /// When the caller changed or closed the log after that opening: the
    /// caller reads the log only when it opens it.
    fn contents(&self) -> &Contents {
        assert!(
            !self.stale,
            "the log changed after it was opened: open the log again before reading it"
        );
        match &self.outcome {
            Some(Outcome::Opened(Ok(contents))) => contents,
            other => panic!("expected an opened log, got {other:?}"),
        }
    }

    /// The error the last operation gave.
    fn error(&self) -> &Error {
        match &self.outcome {
            Some(Outcome::Opened(Err(error)))
            | Some(Outcome::Version(Err(error)))
            | Some(Outcome::StateAndTail(Err(error))) => error,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }
}

/// A copy of `contents`, which has no `Clone`.
fn copy_of(contents: &Contents) -> Contents {
    Contents {
        checkpoint: contents.checkpoint.clone(),
        rows: contents.rows.clone(),
        records: contents.records.clone(),
    }
}

/// The records in `list`: `no records`, `the record` and one quoted text,
/// or `the records` and quoted texts.
fn records(list: &str) -> Vec<Vec<u8>> {
    if list == "no records" {
        return Vec::new();
    }
    let (texts, single) = if let Some(text) = list.strip_prefix("the record ") {
        (cucumber::arguments::quoted(text), true)
    } else if let Some(texts) = list.strip_prefix("the records ") {
        (cucumber::arguments::quoted(texts), false)
    } else {
        panic!("expected \"no records\", \"the record ...\", or \"the records ...\", got {list:?}");
    };
    assert_eq!(
        single,
        texts.len() == 1,
        "the grammatical number of {list:?}"
    );
    texts
        .into_iter()
        .map(|text| text.as_bytes().to_vec())
        .collect()
}

#[test]
fn scenarios() {
    cucumber::Features::<Journal>::new("AIRC_STORE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Journal, FEATURES);
