//! Exclusive creation of state files.

use std::fs;
use std::io;
use std::path::PathBuf;

use airc_state::files::write_new;
use cucumber::{World, given, then, when};

const RECORD: &[u8] = b"contents\0here";

#[derive(Debug, World)]
#[world(init = Self::new)]
struct Creation {
    directory: tempfile::TempDir,
    outcome: Option<io::Result<()>>,
}

impl Creation {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
            outcome: None,
        }
    }

    fn file(&self) -> PathBuf {
        self.directory.path().join("state file")
    }

    #[cfg(unix)]
    fn target(&self) -> PathBuf {
        self.directory.path().join("absent target")
    }
}

#[given("the operator created a state file with a binary record")]
#[when("the operator creates a state file with a binary record")]
fn create_file(s: &mut Creation) {
    write_new(&s.file(), RECORD).unwrap();
}

#[when("the operator tries to create the file with different contents")]
fn try_create(s: &mut Creation) {
    s.outcome = Some(write_new(&s.file(), b"replacement"));
}

#[then("the state file contains the complete record")]
fn complete_record(s: &mut Creation) {
    assert_eq!(fs::read(s.file()).unwrap(), RECORD);
    assert_eq!(fs::read_dir(s.directory.path()).unwrap().count(), 1);
}

#[then("creation is refused because the path is in use")]
fn path_in_use(s: &mut Creation) {
    assert_eq!(
        s.outcome.take().unwrap().unwrap_err().kind(),
        io::ErrorKind::AlreadyExists,
    );
}

#[cfg(unix)]
#[given("the state file path is a symbolic link to an absent file")]
fn dangling_link(s: &mut Creation) {
    assert!(!s.target().exists());
    std::os::unix::fs::symlink(s.target(), s.file()).unwrap();
}

#[cfg(unix)]
#[then("the link remains and its target is still absent")]
fn link_unchanged(s: &mut Creation) {
    assert_eq!(fs::read_link(s.file()).unwrap(), s.target());
    assert!(!s.target().exists());
}

#[test]
fn scenarios() {
    cucumber::Features::<Creation>::new("AIRC_STATE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/files");
cucumber::step_usage_test!(Creation, FEATURES);
