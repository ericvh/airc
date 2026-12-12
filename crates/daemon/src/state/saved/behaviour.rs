//! Executable examples for the daemon's saved state file.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cucumber::{World, gherkin::Step, given, then, when};
use serde_json::{Value, json};

#[path = "../../../tests/common/files.rs"]
mod files;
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

    // These fields are present even when they are empty in the current
    // format. Use the original JSON as data, independently of Saved's decoder.
    fn expected(&self) -> Value {
        if self.original.is_empty() {
            return empty_file();
        }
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

#[given(regex = r"^state.json has (version \d+|a newer version) and an unfamiliar cursor map$")]
fn malformed_cursors(s: &mut Upgrade, header: String) {
    let (version, cursors) = if let Some(number) = header.strip_prefix("version ") {
        let version = number.parse::<u32>().unwrap();
        assert!((1..=VERSION).contains(&version));
        (version, json!([]))
    } else {
        (VERSION + 1, json!(["changed representation"]))
    };
    s.write_original(
        json!({"version":version,"cursors":cursors})
            .to_string()
            .as_bytes(),
    );
}

#[given("the daemon has no state directory")]
#[then("the daemon has no state directory")]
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

#[then(regex = r"^it returns (empty saved state|the original values with empty defaults)$")]
fn loaded(s: &mut Upgrade, values: String) {
    if values == "empty saved state" {
        assert_eq!(s.saved(), &Saved::default());
    } else {
        assert_eq!(serde_json::to_value(s.saved()).unwrap(), s.expected());
    }
}

#[then("the original file stays byte for byte unchanged")]
fn unchanged_original(s: &mut Upgrade) {
    assert_eq!(fs::read(s.paths.saved()).unwrap(), s.original);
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
        files::private(path, false);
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

#[then("the daemon reports the newer file version and the highest supported version")]
fn newer_version(s: &mut Upgrade) {
    let error = s.result.take().unwrap().unwrap_err();
    crate::state::assert_newer(error, s.paths.saved(), VERSION + 1, VERSION);
}

#[then("no upgrade backup exists")]
fn no_backups(s: &mut Upgrade) {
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

#[when(regex = r#"^the daemon records these positions for helper "([^"]+)" in "([^"]+)"$"#)]
fn helper_positions(s: &mut Upgrade, helper: String, channel: String, #[step] step: &Step) {
    let saved = s.result.as_mut().unwrap().as_mut().unwrap();
    let reads = saved.reads_mut(Some(&helper));
    for [kind, token, position] in cucumber::arguments::rows(step, ["stream", "token", "position"])
    {
        let position = position.parse().unwrap();
        let previous = match kind.as_str() {
            "main" if token.is_empty() => reads.cursors.insert(channel.clone(), position),
            "sub-channel" | "notice" if !token.is_empty() => {
                let map = if kind == "notice" {
                    &mut *reads.mention_reads
                } else {
                    &mut *reads.sub_cursors
                };
                map.entry(channel.clone())
                    .or_default()
                    .insert(token.clone(), position)
            }
            _ => panic!("invalid stream {kind} with token {token:?}"),
        };
        assert_eq!(previous, None, "duplicate position for {kind} {token}");
    }
}

#[when(regex = r#"^the daemon records these details for peer "([^"]+)"$"#)]
fn peer_details(s: &mut Upgrade, peer: String, #[step] step: &Step) {
    let saved = s.result.as_mut().unwrap().as_mut().unwrap();
    for [detail, value] in cucumber::arguments::rows(step, ["detail", "value"]) {
        match detail.as_str() {
            "added" | "connected" => {
                let history: &mut PeerHistory = saved.peer_history.entry(peer.clone()).or_default();
                let time = Some(value.parse().unwrap());
                if detail == "added" {
                    history.added_ms = time;
                } else {
                    history.connected_ms = time;
                }
            }
            "authentication pin" if !value.is_empty() => {
                saved.peer_pins.insert(peer.clone(), value.clone());
            }
            _ => panic!("invalid peer detail {detail} = {value:?}"),
        }
    }
}

#[when("the daemon stores the saved state")]
fn store(s: &mut Upgrade) {
    fs::create_dir_all(&s.paths.dir).unwrap();
    s.saved().store(&s.paths).unwrap();
}

#[then(
    regex = r"^the current state file contains (the original values|empty saved state|these values)$"
)]
fn reopened(s: &mut Upgrade, values: String, #[step] step: &Step) {
    let mut expected = s.expected();
    if values == "these values" {
        let changes: Value = serde_json::from_str(step.docstring.as_deref().unwrap()).unwrap();
        for (key, value) in changes.as_object().unwrap() {
            expected[key] = value.clone();
        }
    } else {
        assert_eq!(values == "empty saved state", s.original.is_empty());
    }
    s.assert_reopened(expected);
}

#[test]
fn scenarios() {
    cucumber::Features::<Upgrade>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/saved-state");
cucumber::step_usage_test!(Upgrade, FEATURES);
