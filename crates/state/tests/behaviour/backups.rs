//! Upgrade requests and the files they leave behind.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use airc_state::{Error, replace, upgrade};
use cucumber::{World, given, then, when};

fn state_bytes(version: u32) -> Vec<u8> {
    format!("{{\"version\": {version}}}\n").into_bytes()
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    File {
        bytes: Vec<u8>,
        modified: SystemTime,
        #[cfg(unix)]
        mode: u32,
    },
    Link {
        target: PathBuf,
        target_bytes: Vec<u8>,
    },
    Directory {
        contents: Vec<(OsString, Vec<u8>)>,
    },
}

#[cfg(unix)]
fn mode(metadata: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    metadata.permissions().mode() & 0o777
}

fn entry(path: &Path) -> Entry {
    let metadata = fs::symlink_metadata(path).unwrap();
    if metadata.is_symlink() {
        let target = fs::read_link(path).unwrap();
        let target_bytes = fs::read(path).unwrap();
        Entry::Link {
            target,
            target_bytes,
        }
    } else if metadata.is_dir() {
        let mut contents: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect();
        contents.sort();
        Entry::Directory { contents }
    } else {
        assert!(metadata.is_file());
        Entry::File {
            bytes: fs::read(path).unwrap(),
            modified: metadata.modified().unwrap(),
            #[cfg(unix)]
            mode: mode(&metadata),
        }
    }
}

#[derive(Debug, World)]
#[world(init = Self::new)]
struct Backups {
    directory: tempfile::TempDir,
    version: u32,
    backup_before: Option<Entry>,
    upgrade: Option<Result<(), Error>>,
}

impl Backups {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
            version: 0,
            backup_before: None,
            upgrade: None,
        }
    }

    fn state_file(&self) -> PathBuf {
        self.directory.path().join("state.json")
    }

    fn backup_file(&self, version: u32) -> PathBuf {
        self.directory.path().join(format!("state.json.v{version}"))
    }
}

#[given(expr = "a state file of version {int}")]
fn versioned_state(s: &mut Backups, version: u32) {
    s.version = version;
    replace(&s.state_file(), &state_bytes(version)).unwrap();
    assert!(!s.backup_file(version).exists());
}

#[given(regex = r"^the backup path holds (.+)$")]
fn occupy_backup(s: &mut Backups, occupant: String) {
    let backup = s.backup_file(s.version);
    let original = fs::read(s.state_file()).unwrap();
    match occupant.as_str() {
        "a private copy of the original" => replace(&backup, &original).unwrap(),
        "a private copy with different bytes" => {
            replace(&backup, &state_bytes(s.version + 1)).unwrap()
        }
        "a directory" => {
            fs::create_dir(&backup).unwrap();
            fs::write(backup.join("kept"), b"directory contents").unwrap();
        }
        #[cfg(unix)]
        "a copy of the original that the group can read" => {
            use std::os::unix::fs::PermissionsExt as _;
            replace(&backup, &original).unwrap();
            fs::set_permissions(&backup, fs::Permissions::from_mode(0o640)).unwrap();
            assert_eq!(mode(&fs::metadata(&backup).unwrap()), 0o640);
        }
        #[cfg(unix)]
        "a symbolic link to a private copy of the original" => {
            let target = s.directory.path().join("original copy");
            replace(&target, &original).unwrap();
            std::os::unix::fs::symlink(target, &backup).unwrap();
        }
        _ => panic!("unknown backup entry: {occupant}"),
    }
    if fs::symlink_metadata(&backup).unwrap().is_file() {
        // A rewrite of identical bytes would otherwise look like reuse.
        File::options()
            .write(true)
            .open(&backup)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
    }
    s.backup_before = Some(entry(&backup));
}

#[when("the operator upgrades the state file")]
fn upgrade_file(s: &mut Backups) {
    let file = s.state_file();
    // Keep the caller's writer lock from reading the original through replacement.
    let writer_lock = s.directory.path().join("state.lock");
    let _lock = upgrade::lock(&writer_lock).unwrap();
    let original = fs::read(&file).unwrap();
    s.upgrade = Some(upgrade::replace_upgraded(
        &file,
        s.version,
        &original,
        &state_bytes(s.version + 1),
    ));
}

#[then("the state file contains the upgraded bytes")]
fn upgraded_bytes(s: &mut Backups) {
    s.upgrade.take().unwrap().unwrap();
    assert_eq!(
        fs::read(s.state_file()).unwrap(),
        state_bytes(s.version + 1)
    );
}

#[then(expr = "a private backup of version {int} contains the original bytes")]
fn private_original(s: &mut Backups, version: u32) {
    let backup = s.backup_file(version);
    let snapshot = entry(&backup);
    let Entry::File { ref bytes, .. } = snapshot else {
        panic!("expected a regular backup file at {}", backup.display());
    };
    #[cfg(unix)]
    assert!(matches!(snapshot, Entry::File { mode: 0o600, .. }));
    assert_eq!(bytes, &state_bytes(version));
}

#[then("the upgrade is refused because the backup path is in use")]
fn backup_in_use(s: &mut Backups) {
    let error = s.upgrade.take().unwrap().unwrap_err();
    let Error::Io { path, source } = error else {
        panic!("expected a backup file error, got {error:?}");
    };
    assert_eq!(path, s.backup_file(s.version));
    assert_eq!(source.kind(), io::ErrorKind::AlreadyExists);
    assert!(source.to_string().contains("private copy of the original"));
}

#[then("the state file still contains the original bytes")]
fn original_bytes(s: &mut Backups) {
    assert_eq!(fs::read(s.state_file()).unwrap(), state_bytes(s.version));
}

#[then("the existing backup stays unchanged")]
fn backup_unchanged(s: &mut Backups) {
    assert_eq!(
        entry(&s.backup_file(s.version)),
        *s.backup_before.as_ref().unwrap()
    );
}

#[test]
fn scenarios() {
    cucumber::Features::<Backups>::new("AIRC_STATE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/upgrade");
cucumber::step_usage_test!(Backups, FEATURES);
