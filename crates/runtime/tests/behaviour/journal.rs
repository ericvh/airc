//! Exercise the driver on an actual database, including restart and rehearsal.
#[path = "journal/history.rs"]
mod history;
#[path = "journal/introduction.rs"]
mod introduction;
#[path = "journal/power_loss.rs"]
mod power_loss;
#[path = "journal/recipient.rs"]
mod recipient;
#[path = "journal/removal.rs"]
mod removal;

use airc_crypto::{Registry, suites::Classic};
use airc_node::{Checkpoint, Node, Stored};
use airc_proto::{ChannelId, Content, MsgId};
use airc_runtime::{
    Journal, JournalContents, Rehearsal, driver,
    fixtures::{envelope, retry_key, seeded_node},
};
use airc_state::{Error, Paths};
use cucumber::{World, given, then, when};
use std::fs;

#[derive(World)]
#[world(init=Self::new)]
struct Disk {
    paths: Paths,
    source: Option<Vec<u8>>,
    report: Option<Rehearsal>,
    lock: Option<fs::File>,
    journal: Option<Journal>,
    contents: Option<JournalContents>,
    records: Vec<Stored>,
    failure: Option<Error>,
    history: Option<Box<history::History>>,
    exchange: Option<Box<recipient::Exchange>>,
    trial: Option<Box<introduction::Trial>>,
    removal: Option<Box<removal::Message>>,
    power: Option<Box<power_loss::Capture>>,
    notice: Option<airc_node::PendingNotice>,
    _temp: tempfile::TempDir,
}

impl std::fmt::Debug for Disk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Journal")
            .field("rehearsal", &self.report)
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}
impl Disk {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths::at(temp.path());
        Self {
            _temp: temp,
            paths,
            source: None,
            report: None,
            lock: None,
            journal: None,
            contents: None,
            records: vec![],
            failure: None,
            history: None,
            exchange: None,
            trial: None,
            removal: None,
            power: None,
            notice: None,
        }
    }
    fn existing(&self) -> Option<Vec<u8>> {
        match fs::read(self.paths.journal()) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("{e}"),
        }
    }
    fn set_version(&mut self, version: u32) {
        let conn = rusqlite::Connection::open(self.paths.journal()).unwrap();
        if version < 32 {
            conn.execute_batch("DROP TABLE private_state").unwrap();
        }
        conn.pragma_update(None, "user_version", version).unwrap();
        drop(conn);
        self.source = self.existing();
    }
    fn restored(&self, seed: &[u8]) -> Node {
        let held = self.contents.as_ref().unwrap();
        let (mut node, _) = seeded_node(seed);
        // As JournalContents::restore: tail records may name rows.
        if let Some(rows) = &held.rows {
            node.read_saved_rows(std::sync::Arc::clone(rows));
        }
        node.restore_journal(held.checkpoint.as_ref(), held.records.clone())
            .unwrap();
        node
    }
}

#[given(regex = r"^the journal is (missing|current|version \d+)$")]
fn existing(w: &mut Disk, kind: String) {
    if kind == "missing" {
        return;
    }
    drop(Journal::open(&w.paths).unwrap());
    if let Some(version) = kind.strip_prefix("version ") {
        w.set_version(version.parse().unwrap());
    }
    w.source = w.existing();
}

#[when("I rehearse the journal upgrade")]
fn rehearse(w: &mut Disk) {
    w.report = Some(Journal::rehearse(&w.paths).unwrap());
}

#[then(regex = r"^rehearsal finds (no journal|the current version|version \d+)$")]
fn found(w: &mut Disk, what: String) {
    let found = match what.as_str() {
        "no journal" => None,
        "the current version" => Some(airc_store::VERSION),
        version => Some(version.strip_prefix("version ").unwrap().parse().unwrap()),
    };
    assert_eq!(w.report.as_ref().unwrap().found, found);
    assert_eq!(w.report.as_ref().unwrap().reads, airc_store::VERSION);
}
#[then(regex = r"^rehearsal predicts (no backup|journal\.db\.v\d+)$")]
fn predicted(w: &mut Disk, name: String) {
    let backup = (name != "no backup").then_some(name);
    assert_eq!(w.report.as_ref().unwrap().backup, backup);
}
#[then("the journal is unchanged with no upgrade copy or scratch directory")]
fn unchanged(w: &mut Disk) {
    assert!(w.source == w.existing());
    for entry in fs::read_dir(&w.paths.dir).unwrap() {
        let name = entry.unwrap().file_name();
        let name = name.to_string_lossy();
        assert!(
            !name.starts_with(".journal-check-") && !name.starts_with("journal.db.v"),
            "{name}"
        );
    }
}

#[given(regex = r"^a rehearsal directory with (a held lock|an unlocked file|no lock file)$")]
fn scratch(w: &mut Disk, kind: String) {
    let dir = w.paths.dir.join(".journal-check-interrupted");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("journal.db"), b"copy").unwrap();
    if kind != "no lock file" {
        let lock = fs::File::create(dir.join("lock")).unwrap();
        if kind == "a held lock" {
            lock.try_lock().unwrap();
            w.lock = Some(lock);
        }
    }
}
#[when("I clean up stale rehearsals")]
fn cleanup(w: &mut Disk) {
    Journal::remove_stale_rehearsals(&w.paths.dir);
}

#[then(regex = r"^the rehearsal directory is (kept|removed)$")]
fn present(w: &mut Disk, what: String) {
    assert!(w.failure.is_none(), "{:?}", w.failure);
    let dir = w.paths.dir.join(".journal-check-interrupted");
    assert_eq!(dir.exists(), what == "kept");
    assert_eq!(dir.join("journal.db").exists(), what == "kept");
}

#[when("I open the journal")]
fn open(w: &mut Disk) {
    drop(w.journal.take());
    match Journal::open(&w.paths) {
        Ok((journal, contents)) => {
            w.journal = Some(journal);
            w.contents = Some(contents);
            w.failure = None;
        }
        Err(error) => {
            w.contents = None;
            w.failure = Some(error);
        }
    }
}
#[then("the journal opens at the current version")]
fn current(w: &mut Disk) {
    assert!(w.journal.is_some(), "{:?}", w.failure);
    assert_eq!(
        airc_store::inspect(&w.paths.journal()).unwrap(),
        Some(airc_store::VERSION)
    );
}
#[then(expr = "the backup keeps journal version {int}")]
fn preserved(w: &mut Disk, version: u32) {
    let path = w.paths.dir.join(format!("journal.db.v{version}"));
    assert_eq!(airc_store::inspect(&path).unwrap(), Some(version));
}

#[given(
    regex = r"^a journal containing (an invalid record|a corrupt suffix|a flat file|a legacy sibling)$"
)]
fn invalid(w: &mut Disk, kind: String) {
    match kind.as_str() {
        "an invalid record" | "a corrupt suffix" => {
            if kind == "a corrupt suffix" {
                let (mut journal, _) = Journal::open(&w.paths).unwrap();
                journal.append(&batch()).unwrap();
            }
            let (mut log, _) = airc_store::Log::open(&w.paths.journal()).unwrap();
            log.append([[0xff; 3].as_slice()]).unwrap();
        }
        "a flat file" => fs::write(w.paths.journal(), b"airc-journal 2\n".repeat(64)).unwrap(),
        "a legacy sibling" => fs::write(w.paths.dir.join("journal"), b"airc-journal 2\n").unwrap(),
        _ => unreachable!(),
    }
}
#[then(regex = r"^opening reports a (malformed journal|store error)$")]
fn rejected(w: &mut Disk, expected: String) {
    let actual = match w.failure.as_ref() {
        Some(Error::Malformed(_)) => "malformed journal",
        Some(Error::Store(_)) => "store error",
        _ => "unexpected result",
    };
    assert_eq!(actual, expected);
}

fn batch() -> [Stored; 3] {
    let held = airc_proto::Envelope::open(&envelope(1), &Registry::default()).unwrap();
    [
        Stored::Envelope(envelope(1)),
        Stored::Fork(envelope(1), envelope(2)),
        Stored::Renewal {
            identity: held.envelope.author,
            channel: held.envelope.channel,
            request: held.id,
            enabled: true,
        },
    ]
}

#[when(
    regex = r"^the driver records (an envelope|a fork|a renewal|all three kinds together|nothing)$"
)]
fn record(w: &mut Disk, kind: String) {
    let records = batch();
    let slice = match kind.as_str() {
        "an envelope" => &records[..1],
        "a fork" => &records[1..2],
        "a renewal" => &records[2..],
        "all three kinds together" => &records[..],
        "nothing" => &[],
        _ => unreachable!(),
    };
    let (mut node, _) = seeded_node(b"records");
    driver::record(w.journal.as_mut().unwrap(), &mut node, slice).unwrap();
    w.records.extend_from_slice(slice);
}
#[when("the journal refuses the second write of the next mixed batch")]
fn interrupted_batch(w: &mut Disk) {
    let db = rusqlite::Connection::open(w.paths.journal()).unwrap();
    let previous: i64 = db
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse_second BEFORE INSERT ON records
         WHEN (SELECT count(*) FROM records) = {}
         BEGIN SELECT RAISE(ABORT, 'second write refused'); END;",
        previous + 1
    ))
    .unwrap();
    let (mut node, _) = seeded_node(b"records");
    w.failure = driver::record(w.journal.as_mut().unwrap(), &mut node, &batch()).err();
}

#[then("the driver reports the refused write")]
fn refused_batch(w: &mut Disk) {
    assert!(
        matches!(&w.failure, Some(Error::Store(error)) if error.to_string().contains("second write refused"))
    );
}

#[then(expr = "the journal tail has {int} record(s)")]
fn count(w: &mut Disk, n: usize) {
    assert_eq!(w.contents.as_ref().unwrap().records.len(), n);
}
#[then("the journal tail matches the driver records in order")]
fn same(w: &mut Disk) {
    assert_eq!(w.contents.as_ref().unwrap().records, w.records);
}

#[test]
fn scenarios() {
    cucumber::Features::<Disk>::new("AIRC_RUNTIME_SCENARIO", FEATURES).run_blocking();
}
const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/journal");
cucumber::step_usage_test!(Disk, FEATURES);
