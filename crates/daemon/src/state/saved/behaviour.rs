//! Executable examples for the daemon's saved state file.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cucumber::{World, gherkin::Step, given, then, when};
use serde_json::{Value, json};

use super::super::scratch;
use super::{Error, Paths, PeerHistory, Saved, VERSION, replace};

const UNVERSIONED: &[u8] = include_bytes!("../../../tests/fixtures/legacy-state.json");
const CONFLICT: &[u8] = b"earlier contents of this backup path";

#[derive(World)]
#[world(init = Self::new)]
struct Upgrade {
    _directory: tempfile::TempDir,
    paths: Paths,
    original: Vec<u8>,
    result: Option<Result<Saved, Error>>,
    backup: Option<SavedFiles>,
    backup_modified: Option<SystemTime>,
}

struct SavedFiles {
    backup: PathBuf,
    backup_bytes: Vec<u8>,
    state_bytes: Vec<u8>,
}

impl fmt::Debug for Upgrade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Upgrade")
            .field("path", &self.paths.saved())
            .field("backup", &self.backup.as_ref().map(|files| &files.backup))
            .finish_non_exhaustive()
    }
}

impl Upgrade {
    fn new() -> Self {
        let (directory, paths) = scratch("saved");
        Self {
            _directory: directory,
            paths,
            original: Vec::new(),
            result: None,
            backup: None,
            backup_modified: None,
        }
    }

    fn write_original(&mut self, bytes: &[u8]) {
        fs::create_dir(&self.paths.dir).unwrap();
        fs::write(self.paths.saved(), bytes).unwrap();
        self.original = bytes.to_vec();
    }

    fn saved(&self) -> &Saved {
        self.result.as_ref().unwrap().as_ref().unwrap()
    }

    fn saved_mut(&mut self) -> &mut Saved {
        self.result.as_mut().unwrap().as_mut().unwrap()
    }

    fn backup_path(&self, version: u32) -> PathBuf {
        self.paths.dir.join(format!("state.json.v{version}"))
    }

    fn remember_files(&mut self, backup: PathBuf, backup_bytes: Vec<u8>) {
        self.backup = Some(SavedFiles {
            backup,
            backup_bytes,
            state_bytes: fs::read(self.paths.saved()).unwrap(),
        });
    }

    fn store_change(&mut self, change: impl FnOnce(&mut Saved)) {
        change(self.saved_mut());
        self.saved().store(&self.paths).unwrap();
    }

    // These fields are present even when they are empty in the current
    // format. Use the original JSON as data, independently of Saved's decoder.
    fn expected(&self) -> Value {
        let mut expected = empty_file();
        let original: Value = serde_json::from_slice(&self.original).unwrap();
        for (key, value) in original.as_object().unwrap() {
            if key != "version" {
                expected[key] = value.clone();
            }
        }
        expected
    }

    fn assert_reopened(&self, mut expected: Value) {
        let reopened = Saved::load(&self.paths).unwrap();
        assert_eq!(serde_json::to_value(reopened).unwrap(), expected);
        let bytes = fs::read(self.paths.saved()).unwrap();
        expected["version"] = json!(VERSION);
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    }
}

fn empty_file() -> Value {
    json!({
        "peers": [],
        "channels": [],
        "cursors": {},
        "sub_cursors": {},
        "invites": [],
        "joins": [],
    })
}

#[given("the unversioned saved state from an earlier daemon")]
fn unversioned(s: &mut Upgrade) {
    s.write_original(UNVERSIONED);
}

#[given("state.json contains")]
fn original(s: &mut Upgrade, step: &Step) {
    s.write_original(
        step.docstring
            .as_ref()
            .expect("include the saved state")
            .as_bytes(),
    );
}

#[given("a newer saved state with an unfamiliar cursor representation")]
fn newer(s: &mut Upgrade) {
    let version = VERSION + 1;
    s.write_original(
        format!(r#"{{"version":{version},"cursors":["changed representation"]}}"#).as_bytes(),
    );
}

#[given(regex = r"^state.json has version (\d+) and a malformed cursor map$")]
fn malformed_cursors(s: &mut Upgrade, version: u32) {
    assert!(
        (1..=VERSION).contains(&version),
        "the header version is supported"
    );
    s.write_original(format!(r#"{{"version":{version},"cursors":[]}}"#).as_bytes());
}

#[given("the daemon has no state directory")]
fn absent(s: &mut Upgrade) {
    assert!(!s.paths.dir.exists());
}

#[when("the daemon reads the saved state")]
fn read(s: &mut Upgrade) {
    s.result = Some(Saved::load(&s.paths));
}

#[when(regex = r"^the daemon upgrades the saved state(?: again)?$")]
fn upgrade(s: &mut Upgrade) {
    s.result = Some(Saved::prepare(&s.paths).and_then(super::PreparedSaved::finish));
}

#[then("it returns the original values with empty defaults")]
fn loaded(s: &mut Upgrade) {
    assert_eq!(serde_json::to_value(s.saved()).unwrap(), s.expected());
}

#[then("the original state file remains without a backup")]
fn unchanged_original(s: &mut Upgrade) {
    assert_eq!(fs::read(s.paths.saved()).unwrap(), s.original);
    no_backups(s);
}

#[then("the upgraded file contains the original values in the current version")]
fn upgraded(s: &mut Upgrade) {
    s.assert_reopened(s.expected());
}

#[then(regex = r"^the version (\d+) backup contains the original bytes$")]
fn backed_up(s: &mut Upgrade, version: u32) {
    let path = s.backup_path(version);
    assert_eq!(fs::read(&path).unwrap(), s.original);
    assert_eq!(backup_paths(s).as_slice(), std::slice::from_ref(&path));
    s.remember_files(path, s.original.clone());
}

#[then("the state file and backup are regular files with private modes on Unix")]
fn private_files(s: &mut Upgrade) {
    for path in [&s.paths.saved(), &s.backup.as_ref().unwrap().backup] {
        let metadata = fs::symlink_metadata(path).unwrap();
        assert!(
            metadata.is_file(),
            "expected a regular file at {}",
            path.display()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                metadata.permissions().mode() & 0o777,
                0o600,
                "{}",
                path.display()
            );
        }
    }
}

#[then("the state file and backup keep their bytes")]
fn files_unchanged(s: &mut Upgrade) {
    let files = s
        .backup
        .as_ref()
        .expect("observe or prepare the backup first");
    assert_eq!(fs::read(s.paths.saved()).unwrap(), files.state_bytes);
    assert_eq!(fs::read(&files.backup).unwrap(), files.backup_bytes);
    assert_eq!(
        backup_paths(s).as_slice(),
        std::slice::from_ref(&files.backup)
    );
}

#[given(
    regex = r"^the version (\d+) backup already holds (a private copy of that state|different data)$"
)]
fn existing_backup(s: &mut Upgrade, version: u32, contents: String) {
    let path = s.backup_path(version);
    let matching = contents == "a private copy of that state";
    let bytes = if matching {
        s.original.as_slice()
    } else {
        CONFLICT
    };
    replace(&path, bytes).unwrap();
    if matching {
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_hours(262_968))
            .unwrap();
        s.backup_modified = Some(file.metadata().unwrap().modified().unwrap());
    }
    s.remember_files(path, bytes.to_vec());
}

#[then("the existing backup keeps its modification time")]
fn backup_preserved(s: &mut Upgrade) {
    let file = fs::metadata(&s.backup.as_ref().unwrap().backup).unwrap();
    assert_eq!(file.modified().unwrap(), s.backup_modified.unwrap());
}

#[then(regex = r"^the upgrade is refused because the version (\d+) backup is in use$")]
fn backup_in_use(s: &mut Upgrade, version: u32) {
    let error = s.result.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, Error::Io { path, source }
            if path == &s.backup_path(version) && source.kind() == ErrorKind::AlreadyExists),
        "{error}"
    );
}

#[then("the daemon reports a malformed state file")]
fn malformed(s: &mut Upgrade) {
    let error = s.result.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, Error::Malformed(path) if path == &s.paths.saved()),
        "{error}"
    );
}

#[then("the daemon reports the newer version and its supported version")]
fn newer_version(s: &mut Upgrade) {
    let error = s.result.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, Error::NewerVersion { path, found, supported }
            if path == &s.paths.saved() && *found == VERSION + 1 && *supported == VERSION),
        "{error}"
    );
}

#[then("it returns empty saved state and leaves the directory absent")]
fn empty_without_directory(s: &mut Upgrade) {
    assert_eq!(s.saved(), &Saved::default());
    assert!(!s.paths.dir.exists());
}

#[when("the directory is created and the daemon stores that empty state")]
fn first_store(s: &mut Upgrade) {
    fs::create_dir(&s.paths.dir).unwrap();
    s.saved().store(&s.paths).unwrap();
}

#[then("the state file contains empty saved state in the current version")]
fn empty_current(s: &mut Upgrade) {
    s.assert_reopened(empty_file());
}

#[then("no upgrade backup exists")]
fn no_upgrade_backup(s: &mut Upgrade) {
    no_backups(s);
}

fn no_backups(s: &Upgrade) {
    let backups = backup_paths(s);
    assert!(backups.is_empty(), "unexpected backups: {backups:?}");
}

fn backup_paths(s: &Upgrade) -> Vec<PathBuf> {
    fs::read_dir(&s.paths.dir)
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("state.json.v")
        })
        .map(|entry| entry.path())
        .collect()
}

#[when(
    regex = r#"^the daemon records helper "([^"]+)" at position (\d+) in "([^"]+)" and position (\d+) in sub-channel "([^"]+)"$"#
)]
fn helper_positions(
    s: &mut Upgrade,
    helper: String,
    main: u64,
    channel: String,
    sub: u64,
    stream: String,
) {
    let reads = s.saved_mut().reads_mut(Some(&helper));
    reads.cursors.insert(channel.clone(), main);
    reads
        .sub_cursors
        .entry(channel)
        .or_default()
        .insert(stream, sub);
}

#[when(
    regex = r#"^records seen notice "([^"]+)" at position (\d+) in "([^"]+)" for helper "([^"]+)"$"#
)]
fn helper_notice(s: &mut Upgrade, notice: String, position: u64, channel: String, helper: String) {
    s.saved_mut()
        .reads_mut(Some(&helper))
        .mention_reads
        .entry(channel)
        .or_default()
        .insert(notice, position);
}

#[when("stores the saved state")]
fn store(s: &mut Upgrade) {
    s.saved().store(&s.paths).unwrap();
}

#[when(
    regex = r#"^the daemon stores that peer "([^"]+)" was added at (\d+) and last connected at (\d+)$"#
)]
fn peer_history(s: &mut Upgrade, peer: String, added_ms: u64, connected_ms: u64) {
    s.store_change(|saved| {
        saved.peer_history.insert(
            peer,
            PeerHistory {
                added_ms: Some(added_ms),
                connected_ms: Some(connected_ms),
            },
        );
    });
}

#[when(regex = r#"^the daemon stores authentication pin "([^"]+)" for peer "([^"]+)"$"#)]
fn peer_pin(s: &mut Upgrade, pin: String, peer: String) {
    s.store_change(|saved| {
        saved.peer_pins.insert(peer, pin);
    });
}

#[then("reopening the current state shows these values")]
fn reopened(s: &mut Upgrade, step: &Step) {
    let changes: Value = serde_json::from_str(step.docstring.as_deref().unwrap()).unwrap();
    let mut expected = s.expected();
    for (key, value) in changes.as_object().unwrap() {
        expected[key] = value.clone();
    }
    s.assert_reopened(expected);
}

#[test]
fn scenarios() {
    cucumber::Features::<Upgrade>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/saved-state");
cucumber::step_usage_test!(Upgrade, FEATURES);
