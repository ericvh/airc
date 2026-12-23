//! Storage ceiling scenarios on journal files of a given size.

use cucumber::{World, given, then, when};

use super::*;

/// A mailbox state directory and the ceiling that measures it.
#[derive(Debug, World)]
#[world(init = Self::new)]
struct Mailbox {
    _dir: tempfile::TempDir,
    paths: Paths,
    ceiling: Option<Ceiling>,
}

impl Mailbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            paths: Paths::at(dir.path()),
            _dir: dir,
            ceiling: None,
        }
    }

    fn ceiling(&mut self) -> &mut Ceiling {
        self.ceiling.as_mut().expect("set a ceiling first")
    }

    fn measure(&mut self, journal: usize, wal: usize, now_ms: u64) {
        let path = self.paths.journal();
        fs::write(path.with_extension("db-wal"), vec![0; wal]).unwrap();
        fs::write(path, vec![0; journal]).unwrap();
        let paths = self.paths.clone();
        let measured = self.ceiling().check(&paths, now_ms).unwrap();
        assert_eq!(measured, (journal + wal) as u64, "measured bytes");
    }
}

#[given(expr = "a mailbox with a ceiling of {int} bytes")]
fn with_ceiling(m: &mut Mailbox, max: u64) {
    let ceiling = Ceiling::new(&m.paths, max).unwrap();
    assert!(!ceiling.stalled(), "a mailbox starts without a stall");
    m.ceiling = Some(ceiling);
}

#[given(expr = "the mailbox stalled at {int} ms")]
fn stalled_at(m: &mut Mailbox, now_ms: u64) {
    let max = m.ceiling().max;
    m.measure(max.try_into().unwrap(), 0, now_ms);
    assert!(m.ceiling().stalled(), "a journal of {max} bytes stalls");
}

#[when(
    regex = r"^the mailbox measures a journal of ([0-9]+) bytes(?: with a write-ahead log of ([0-9]+) bytes)? at ([0-9]+) ms$"
)]
fn measures(m: &mut Mailbox, journal: usize, wal: String, now_ms: u64) {
    let wal = if wal.is_empty() {
        0
    } else {
        wal.parse().unwrap()
    };
    m.measure(journal, wal, now_ms);
}

#[then(regex = r"^the mailbox (stores|refuses) new entries$")]
fn new_entries(m: &mut Mailbox, expected: String) {
    let actual = if m.ceiling().stalled() {
        "refuses"
    } else {
        "stores"
    };
    assert_eq!(actual, expected, "new entries");
}

#[then(
    regex = r"^the status file records a ceiling of ([0-9]+) bytes and (?:no stall|a stall since ([0-9]+) ms)$"
)]
fn records(m: &mut Mailbox, max_storage_bytes: u64, since: String) {
    let recorded = Recorded::read(&m.paths)
        .unwrap()
        .expect("the mailbox wrote its status file");
    let stalled_since_ms = (!since.is_empty()).then(|| since.parse().unwrap());
    assert_eq!(
        recorded,
        Recorded {
            version: STATUS_VERSION,
            max_storage_bytes,
            stalled_since_ms,
        }
    );
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");

#[test]
fn scenarios() {
    cucumber::Features::<Mailbox>::new("AIRC_MAILBOX_SCENARIO", FEATURES).run_blocking();
}

cucumber::step_usage_test!(Mailbox, FEATURES);
