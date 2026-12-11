//! Executable examples for copying a daemon state directory.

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

const OCCUPIED: &[u8] = b"existing destination data";

struct JournalAtBackup {
    writer: Journal,
    node: Node,
    identity: PublicKey,
    channel: ChannelId,
    checkpoint: Checkpoint,
    before_backup: Vec<Stored>,
    after_backup: Vec<Stored>,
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

    fn files(&self) -> &[String] {
        &self.result.as_ref().unwrap().as_ref().unwrap().files
    }
}

#[given("an initialized daemon")]
fn initialized(s: &mut Scenario) {
    Keys::create(&s.source, None).unwrap();
}

#[given("an initialized daemon with saved state, settings, and history archives")]
fn state_and_archives(s: &mut Scenario) {
    Keys::create(&s.source, None).unwrap();
    fs::write(s.source.saved(), br#"{"version":5}"#).unwrap();
    fs::write(s.source.settings(), b"version: 2\n").unwrap();
    let history = s.source.history_archives();
    fs::create_dir(&history).unwrap();
    fs::write(history.join("ab.archive"), b"sealed").unwrap();
    fs::write(history.join("cd.part"), b"part").unwrap();
    fs::write(history.join("ignored.tmp"), b"temporary").unwrap();
    fs::write(s.source.dir.join("state.json.v4"), b"original").unwrap();
}

#[given("the source has no keys")]
fn no_keys(s: &mut Scenario) {
    assert!(!s.source.keys().exists());
}

#[given("the backup destination is an absent path")]
#[then("the backup destination is absent")]
fn absent_destination(s: &mut Scenario) {
    assert!(!s.destination.exists());
}

#[given("the backup destination is an empty directory")]
fn empty_directory(s: &mut Scenario) {
    fs::create_dir(&s.destination).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&s.destination, fs::Permissions::from_mode(0o755)).unwrap();
}

#[given("the backup destination is a file")]
fn destination_file(s: &mut Scenario) {
    fs::write(&s.destination, OCCUPIED).unwrap();
    s.occupied_file = Some(s.destination.clone());
}

#[given("the backup destination is a non-empty directory")]
fn occupied_directory(s: &mut Scenario) {
    fs::create_dir(&s.destination).unwrap();
    let file = s.destination.join("existing");
    fs::write(&file, OCCUPIED).unwrap();
    s.occupied_file = Some(file);
}

#[when("the operator backs up the state directory")]
fn make_backup(s: &mut Scenario) {
    s.result = Some(backup(&s.source, &s.destination));
}

#[then("the backup reports and contains exactly these files in the reported order")]
fn reported_files(s: &mut Scenario, step: &Step) {
    let expected: Vec<_> = cucumber::arguments::rows(step, ["file"])
        .map(|[file]| file.as_str())
        .collect();
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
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
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                directories.push(path);
            } else {
                assert!(
                    kind.is_file(),
                    "expected a regular file at {}",
                    path.display()
                );
                files.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files
}

#[then("those files match their originals")]
fn matching_files(s: &mut Scenario) {
    for file in s.files() {
        let source = if file == "daemon.yaml" {
            s.source.settings()
        } else {
            s.source.dir.join(file)
        };
        // The original key bytes must match, but must not appear in a failure.
        assert!(
            fs::read(s.destination.join(file)).unwrap() == fs::read(source).unwrap(),
            "backup changed {file}"
        );
    }
}

#[then("the backup reports no journal version")]
fn no_journal_version(s: &mut Scenario) {
    assert_eq!(
        s.result.as_ref().unwrap().as_ref().unwrap().journal_version,
        None
    );
}

#[then("the backup directories and files are private on Unix")]
fn private_files(s: &mut Scenario) {
    private(&s.destination, true);
    if s.files().iter().any(|file| file.starts_with("history/")) {
        private(&s.destination.join("history"), true);
    }
    for file in s.files() {
        private(&s.destination.join(file), false);
    }
}

fn private(path: &Path, directory: bool) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(
        if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        },
        "unexpected file type at {}",
        path.display()
    );
    #[cfg(unix)]
    {
        let mode = if directory { 0o700 } else { 0o600 };
        assert_eq!(
            metadata.permissions().mode() & 0o777,
            mode,
            "{}",
            path.display()
        );
    }
}

#[then("the backup is refused as an invalid destination")]
fn invalid_destination(s: &mut Scenario) {
    let error = s.result.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, BackupError::Destination(path) if path == &s.destination),
        "{error}"
    );
    assert_eq!(error.code(), "invalid_argument");
}

#[then("the destination still holds only its original data")]
fn destination_unchanged(s: &mut Scenario) {
    let file = s.occupied_file.as_ref().unwrap();
    assert_eq!(fs::read(file).unwrap(), OCCUPIED);
    if file != &s.destination {
        assert_eq!(fs::read_dir(&s.destination).unwrap().count(), 1);
    }
}

#[then("the backup is refused because the source is not initialized")]
fn uninitialized(s: &mut Scenario) {
    let error = s.result.take().unwrap().unwrap_err();
    assert_eq!(error.code(), "not_initialized", "{error}");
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
    node.send(
        &identity,
        &channel,
        Content::text("Before backup"),
        None,
        IdemKey([2; 16]),
        2,
    )
    .unwrap();
    let before_backup = node.take_stored();
    assert!(!before_backup.is_empty());
    writer.append(&before_backup).unwrap();
    assert!(fs::metadata(wal).unwrap().len() > 0);

    // Non-empty WAL frames can already have been applied to the main file.
    // Keep the writer open and verify that omitting the WAL loses the tail.
    let without_wal = Paths::at(s.directory.path().join("without-wal"));
    fs::create_dir(&without_wal.dir).unwrap();
    fs::copy(s.source.journal(), without_wal.journal()).unwrap();
    let (_, main_file) = Journal::open(&without_wal).unwrap();
    assert_eq!(main_file.checkpoint.as_ref(), Some(&checkpoint));
    assert!(main_file.records.is_empty());
    s.journal = Some(JournalAtBackup {
        writer,
        node,
        identity,
        channel,
        checkpoint,
        before_backup,
        after_backup: Vec::new(),
    });
}

#[then("the backup reports the version of the copied journal")]
fn journal_version(s: &mut Scenario) {
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(result.journal_version, Some(airc_store::VERSION));
    assert_eq!(
        airc_store::inspect(&s.destination.join("journal.db")).unwrap(),
        result.journal_version
    );
}

#[when("the source journal commits another message")]
fn later_message(s: &mut Scenario) {
    let live = s.journal.as_mut().unwrap();
    live.node
        .send(
            &live.identity,
            &live.channel,
            Content::text("After backup"),
            None,
            IdemKey([3; 16]),
            3,
        )
        .unwrap();
    live.after_backup = live.node.take_stored();
    live.writer.append(&live.after_backup).unwrap();
}

#[then("the backed-up journal holds the checkpoint and the first message")]
fn journal_snapshot(s: &mut Scenario) {
    let expected = s.journal.as_ref().unwrap();
    assert!(
        !expected.after_backup.is_empty(),
        "the source commits a message after backup"
    );
    let (_, source) = Journal::open(&s.source).unwrap();
    let written = [&expected.before_backup[..], &expected.after_backup[..]].concat();
    assert_eq!(source.records, written);
    let (_, copy) = Journal::open(&Paths::at(s.destination.clone())).unwrap();
    assert_eq!(copy.checkpoint.as_ref(), Some(&expected.checkpoint));
    assert_eq!(copy.records, expected.before_backup);
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/backup");
cucumber::step_usage_test!(Scenario, FEATURES);
