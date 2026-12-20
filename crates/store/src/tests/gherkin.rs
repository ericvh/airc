//! Executable features of the store, in `tests/features/`: the runner, the
//! scenario state, and the operations its steps share.
//!
//! The bindings run in the crate's test module because some steps act on
//! the private connection of [`Log`]: an uncommitted insert, a changed
//! stored checkpoint, the busy timeout, and the stored size of the
//! checkpoint. The other steps use the public interface.

mod journal;
mod upgrade;

use crate::{Contents, Error, Log, RowReader, StateAndTail};
use cucumber::World;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// What the last operation on a file gave.
#[derive(Debug)]
enum Outcome {
    Replaced(bool),
    /// The result of appending journal records and private updates together.
    Appended(Result<(), Error>),
    /// [`Log::open`] or [`Log::open_upgrading`].
    Opened(Result<Contents, Error>),
    /// [`crate::inspect`].
    Version(Result<Option<u32>, Error>),
    /// [`crate::read_state_and_tail`].
    StateAndTail(Result<StateAndTail, Error>),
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
    /// Original bytes by path, including absent files.
    staged: BTreeMap<PathBuf, Option<Vec<u8>>>,
    rewrite: Option<Result<Contents, String>>,
    /// The version and contents of each call to the caller's upgrade
    /// during the last upgrade.
    upgraded: Vec<(u32, Contents)>,
    /// A connection that holds a read transaction.
    reader: Option<Connection>,
    compaction: Option<Result<(), Error>>,
    /// The size of the database before a row of several pages was put.
    without_row: Option<u64>,
    /// The checkpoint value the caller last wrote.
    written: Option<Vec<u8>>,
    /// The body that a record or a row holds, for the erasure observation.
    body: Option<Vec<u8>>,
    /// A row reader of the open log, and what it last read.
    row_reader: Option<RowReader>,
    row: Option<Result<Option<Vec<u8>>, Error>>,
}

impl fmt::Debug for Journal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Journal")
            .field("path", &self.path)
            .field("outcome", &self.outcome)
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
            rewrite: None,
            upgraded: Vec::new(),
            reader: None,
            compaction: None,
            without_row: None,
            written: None,
            body: None,
            row_reader: None,
            row: None,
        }
    }

    /// The path that `name` gives in the scenario's directory. `\xNN` in
    /// `name` stands for the byte NN, which on Unix need not be UTF-8.
    fn at(&self, name: &str) -> PathBuf {
        // A step that names no path acts on the database of the scenario.
        if name.is_empty() {
            return self.path.clone();
        }
        #[cfg(unix)]
        if name.contains(r"\x") {
            use std::os::unix::ffi::OsStrExt;
            let mut parts = name.split(r"\x");
            let mut bytes = parts.next().unwrap().as_bytes().to_vec();
            for part in parts {
                let (hex, rest) = part.split_at(2);
                bytes.push(u8::from_str_radix(hex, 16).unwrap());
                bytes.extend_from_slice(rest.as_bytes());
            }
            return self.dir.path().join(std::ffi::OsStr::from_bytes(&bytes));
        }
        self.dir.path().join(name)
    }

    /// Keeps the bytes of the file at `path`, to compare them later.
    fn stage(&mut self, path: &Path) {
        self.staged.insert(path.to_owned(), file_bytes(path));
    }

    fn open(&mut self, path: PathBuf, upgrading: bool) {
        self.log = None;
        self.path = path;
        let opened = if upgrading {
            self.upgraded.clear();
            Log::open_upgrading(&self.path, &mut |from, held| {
                self.upgraded.push((from, held.clone()));
                self.rewrite.clone().unwrap_or(Ok(held))
            })
        } else {
            Log::open(&self.path)
        };
        self.outcome = Some(Outcome::Opened(opened.map(|(log, contents)| {
            self.log = Some(log);
            contents
        })));
    }

    /// The open log. Its contents are out of date from here until the next
    /// opening.
    fn log(&mut self) -> &mut Log {
        self.outcome = None;
        self.log.as_mut().expect("open the log first")
    }

    fn contents(&self) -> &Contents {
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

fn file_bytes(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("{}: {error}", path.display()),
    }
}

/// The records in `list`: `no records`, `the record` and one quoted text,
/// or `the records` and quoted texts.
fn records(list: &str) -> Vec<Vec<u8>> {
    if list == "no records" {
        return Vec::new();
    }
    let (noun, values) = list.strip_prefix("the ").unwrap().split_once(' ').unwrap();
    let texts = cucumber::arguments::quoted(values);
    assert!(
        matches!((noun, texts.len()), ("record", 1) | ("records", 2..)),
        "{list}"
    );
    texts.into_iter().map(Vec::from).collect()
}

#[test]
fn scenarios() {
    cucumber::Features::<Journal>::new("AIRC_STORE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Journal, FEATURES);
