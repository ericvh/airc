//! Executable examples for copying a daemon state directory.

#[path = "common/files.rs"]
mod files;

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_daemon::state::{Journal, Keys, Paths};
use airc_daemon::{Backup, BackupError, backup};
use airc_net::PeerId;
use airc_node::{Checkpoint, Node, Stored};
use airc_proto::{ChannelId, Content, IdemKey, TransportKind};
use cucumber::{World, gherkin::Step, given, then, when};
use files::private;

const OCCUPIED: &[u8] = b"existing destination data";

struct JournalAtBackup {
    writer: Journal,
    node: Node,
    identity: PublicKey,
    channel: ChannelId,
    checkpoint: Checkpoint,
    messages: Vec<Vec<Stored>>,
}

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    source: Paths,
    destination: PathBuf,
    occupied_file: Option<PathBuf>,
    journal: Option<JournalAtBackup>,
    result: Option<Result<Backup, BackupError>>,
    directory: tempfile::TempDir,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scenario")
            .field("source", &self.source.dir)
            .field("destination", &self.destination)
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        Self {
            source: Paths::at(directory.path().join("state")),
            destination: directory.path().join("backup"),
            occupied_file: None,
            journal: None,
            result: None,
            directory,
        }
    }
}

#[given(
    regex = r"^the source has (no keys|keys|keys, saved state, settings, and history archives)$"
)]
fn initialized(s: &mut Scenario, files: String) {
    assert!(!s.source.keys().exists());
    if files == "no keys" {
        return;
    }
    Keys::create(&s.source, None).unwrap();
    if files == "keys" {
        return;
    }
    fs::write(s.source.saved(), br#"{"version":5}"#).unwrap();
    fs::write(s.source.settings(), b"version: 2\n").unwrap();
    let history = s.source.history_archives();
    fs::create_dir(&history).unwrap();
    fs::write(history.join("ab.archive"), b"sealed").unwrap();
    fs::write(history.join("cd.part"), b"part").unwrap();
    fs::write(history.join("ignored.tmp"), b"temporary").unwrap();
    fs::write(s.source.dir.join("state.json.v4"), b"original").unwrap();
}

#[given(
    regex = r"^the backup destination is (an absent path|an empty directory|a file|a non-empty directory)$"
)]
fn destination(s: &mut Scenario, kind: String) {
    let file = match kind.as_str() {
        "an absent path" => {
            assert!(!s.destination.exists());
            return;
        }
        "a file" => s.destination.clone(),
        directory => {
            fs::create_dir(&s.destination).unwrap();
            if directory == "an empty directory" {
                #[cfg(unix)]
                fs::set_permissions(&s.destination, fs::Permissions::from_mode(0o755)).unwrap();
                return;
            }
            s.destination.join("existing")
        }
    };
    fs::write(&file, OCCUPIED).unwrap();
    s.occupied_file = Some(file);
}

#[when("the operator backs up the state directory")]
fn make_backup(s: &mut Scenario) {
    s.result = Some(backup(&s.source, &s.destination));
}

#[then(
    "the backup lists these files in order and contains only these files with private Unix permissions"
)]
fn reported_files(s: &mut Scenario, step: &Step) {
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
    let mut expected = Vec::new();
    for [file, contents] in cucumber::arguments::rows(step, ["file", "contents"]) {
        expected.push(file.as_str());
        let copy = s.destination.join(file);
        match contents.as_str() {
            "original bytes" => {
                let source = if file == "daemon.yaml" {
                    s.source.settings()
                } else {
                    s.source.dir.join(file)
                };
                // Keep key bytes out of failure output.
                assert!(
                    fs::read(copy).unwrap() == fs::read(source).unwrap(),
                    "backup changed {file}"
                );
            }
            "journal snapshot" => assert_eq!(file, "journal.db"),
            _ => panic!("unknown contents for {file}: {contents}"),
        }
    }
    assert_eq!(result.dir, s.destination);
    assert_eq!(result.files, expected);
    assert_eq!(
        files_under(&s.destination),
        expected.into_iter().map(PathBuf::from).collect()
    );
}

fn files_under(root: &Path) -> BTreeSet<PathBuf> {
    let mut directories = vec![root.to_owned()];
    let mut files = BTreeSet::new();
    while let Some(dir) = directories.pop() {
        private(&dir, true);
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                directories.push(path);
            } else {
                private(&path, false);
                files.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files
}

#[then(
    regex = r"^the backup is refused because (the destination is invalid|the source is not initialized)$"
)]
fn refused(s: &mut Scenario, reason: String) {
    let error = s.result.take().unwrap().unwrap_err();
    if reason == "the destination is invalid" {
        assert!(
            matches!(&error, BackupError::Destination(path) if path == &s.destination),
            "{error}"
        );
        assert_eq!(error.code(), "invalid_argument");
    } else {
        assert_eq!(error.code(), "not_initialized", "{error}");
    }
}

#[then("the backup destination stays unchanged")]
fn destination_unchanged(s: &mut Scenario) {
    let Some(file) = &s.occupied_file else {
        assert!(!s.destination.exists());
        return;
    };
    assert_eq!(fs::read(file).unwrap(), OCCUPIED);
    if file != &s.destination {
        assert_eq!(fs::read_dir(&s.destination).unwrap().count(), 1);
    }
}

#[given("the source journal holds a checkpoint and a committed message in its write-ahead log")]
fn live_journal(s: &mut Scenario) {
    let keys = Keys::load(&s.source, None).unwrap();
    let (mut writer, _) = Journal::open(&s.source).unwrap();
    let mut node = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    let identity = node.add_identity(keys.identity, keys.kem, &[], 1).unwrap();
    let channel = node
        .create_channel(&identity, "Backup", &[], IdemKey([1; 16]), 1)
        .unwrap();
    writer.append(&node.take_stored()).unwrap();
    writer.checkpoint(&mut node).unwrap();
    writer.compact().unwrap();
    let wal = s.source.dir.join("journal.db-wal");
    assert_eq!(fs::metadata(&wal).unwrap().len(), 0);
    let (_, before) = Journal::open(&s.source).unwrap();
    assert!(before.records.is_empty());
    let checkpoint = before.checkpoint.unwrap();
    let mut live = JournalAtBackup {
        writer,
        node,
        identity,
        channel,
        checkpoint,
        messages: Vec::new(),
    };
    live.commit("Before backup", 2);
    assert!(fs::metadata(wal).unwrap().len() > 0);

    // Non-empty WAL frames can already have been applied to the main file.
    // Keep the writer open and verify that omitting the WAL loses the tail.
    let without_wal = Paths::at(s.directory.path().join("without-wal"));
    fs::create_dir(&without_wal.dir).unwrap();
    fs::copy(s.source.journal(), without_wal.journal()).unwrap();
    let (_, main_file) = Journal::open(&without_wal).unwrap();
    assert_eq!(main_file.checkpoint.as_ref(), Some(&live.checkpoint));
    assert!(main_file.records.is_empty());
    s.journal = Some(live);
}

impl JournalAtBackup {
    fn commit(&mut self, text: &str, sequence: u8) {
        self.node
            .send(
                &self.identity,
                &self.channel,
                Content::text(text),
                None,
                IdemKey([sequence; 16]),
                sequence.into(),
            )
            .unwrap();
        let records = self.node.take_stored();
        assert!(!records.is_empty(), "no records for {text}");
        self.writer.append(&records).unwrap();
        self.messages.push(records);
    }
}

#[then(regex = r"^the backup reports (no journal version|the version of the copied journal)$")]
fn journal_version(s: &mut Scenario, expected: String) {
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
    let copied = expected == "the version of the copied journal";
    assert_eq!(
        result.journal_version,
        copied.then_some(airc_store::VERSION)
    );
    if !copied {
        return;
    }
    assert_eq!(
        airc_store::inspect(&s.destination.join("journal.db")).unwrap(),
        result.journal_version
    );
}

#[when("the source journal commits another message")]
fn later_message(s: &mut Scenario) {
    s.journal.as_mut().unwrap().commit("After backup", 3);
}

#[then("the backed-up journal holds the checkpoint and the first message")]
fn journal_snapshot(s: &mut Scenario) {
    let expected = s.journal.as_ref().unwrap();
    assert_eq!(expected.messages.len(), 2);
    let (_, source) = Journal::open(&s.source).unwrap();
    assert_eq!(source.records, expected.messages.concat());
    let (_, copy) = Journal::open(&Paths::at(s.destination.clone())).unwrap();
    assert_eq!(copy.checkpoint.as_ref(), Some(&expected.checkpoint));
    assert_eq!(copy.records, expected.messages[0]);
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/backup");
cucumber::step_usage_test!(Scenario, FEATURES);
