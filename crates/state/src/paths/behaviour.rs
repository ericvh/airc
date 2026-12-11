//! Relocation of the actual state files and the daemon's platform marker.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use cucumber::{World, given, then, when};

use super::{Paths, relocate};
use crate::Error;

#[cfg(unix)]
type RunningDaemon = std::os::unix::net::UnixListener;
#[cfg(not(unix))]
type RunningDaemon = fs::File;

#[derive(Debug, PartialEq, Eq)]
struct IdentityFiles {
    keys: Vec<u8>,
    saved: Vec<u8>,
}

impl IdentityFiles {
    fn install(dir: &Path, owner: &str) -> Self {
        let paths = Paths::at(dir);
        let keys = format!("keys for {owner}").into_bytes();
        let saved = format!("{{\"owner\": \"{owner}\"}}").into_bytes();
        crate::create_state_dir(dir).unwrap();
        fs::write(paths.keys(), &keys).unwrap();
        fs::write(paths.saved(), &saved).unwrap();
        Self { keys, saved }
    }

    fn expect_at(&self, dir: &Path) {
        let paths = Paths::at(dir);
        assert_eq!(fs::read(paths.keys()).unwrap(), self.keys);
        assert_eq!(fs::read(paths.saved()).unwrap(), self.saved);
    }
}

#[derive(Debug)]
enum Earlier {
    Absent,
    Empty,
    Identity(IdentityFiles),
}

#[derive(Debug, World)]
#[world(init = Self::new)]
struct Relocation {
    from: PathBuf,
    to: PathBuf,
    earlier: Earlier,
    destination_identity: Option<IdentityFiles>,
    daemon: Option<RunningDaemon>,
    outcome: Option<Result<(), Error>>,
    _base: tempfile::TempDir,
}

impl Relocation {
    fn new() -> Self {
        let base = tempfile::tempdir().unwrap();
        Self {
            from: base.path().join("old/airc"),
            to: base.path().join("new/Application Support/airc"),
            earlier: Earlier::Absent,
            destination_identity: None,
            daemon: None,
            outcome: None,
            _base: base,
        }
    }

    fn succeeded(&self) {
        self.outcome.as_ref().unwrap().as_ref().unwrap();
    }

    fn earlier_identity(&self) -> &IdentityFiles {
        match &self.earlier {
            Earlier::Identity(files) => files,
            _ => panic!("the earlier directory holds keys and saved state"),
        }
    }
}

fn vacancy(dir: &Path, condition: &str) {
    assert!(!dir.exists());
    if condition == "empty" {
        fs::create_dir_all(dir).unwrap();
    }
}

#[given("the earlier state directory holds an identity")]
fn earlier_identity(s: &mut Relocation) {
    s.earlier = Earlier::Identity(IdentityFiles::install(&s.from, "earlier"));
}

#[given(regex = r"^the earlier location is (absent|empty)$")]
fn earlier_vacancy(s: &mut Relocation, condition: String) {
    vacancy(&s.from, &condition);
    s.earlier = if condition == "empty" {
        Earlier::Empty
    } else {
        Earlier::Absent
    };
}

#[given(regex = r"^the new location is (absent|empty)$")]
fn destination_vacancy(s: &mut Relocation, condition: String) {
    vacancy(&s.to, &condition);
}

#[given("the new location holds a different identity")]
fn different_identity(s: &mut Relocation) {
    s.destination_identity = Some(IdentityFiles::install(&s.to, "other"));
}

const UNRELATED_CONTENTS: &[u8] = b"data already at the new location";

#[given("the new location contains an unrelated file")]
fn unrelated_file(s: &mut Relocation) {
    fs::create_dir_all(&s.to).unwrap();
    fs::write(s.to.join("unrelated"), UNRELATED_CONTENTS).unwrap();
}

#[given("a daemon serves the earlier state directory")]
fn daemon_serves(s: &mut Relocation) {
    #[cfg(unix)]
    let daemon = RunningDaemon::bind(Paths::at(&s.from).socket()).unwrap();
    #[cfg(not(unix))]
    let daemon = crate::upgrade::lock(&s.from.join("daemon.lock")).unwrap();
    s.daemon = Some(daemon);
}

#[when("the operator relocates the state directory")]
fn relocate_directory(s: &mut Relocation) {
    s.outcome = Some(relocate(&s.from, &s.to));
}

#[when("the operator uses that directory as the new location")]
fn relocate_in_place(s: &mut Relocation) {
    s.outcome = Some(relocate(&s.from, &s.from));
}

#[when("the daemon stops")]
fn daemon_stops(s: &mut Relocation) {
    drop(s.daemon.take().unwrap());
}

#[then("the new location holds the identity and its saved state")]
fn identity_moved(s: &mut Relocation) {
    s.succeeded();
    s.earlier_identity().expect_at(&s.to);
}

#[then("the earlier directory is gone")]
fn earlier_gone(s: &mut Relocation) {
    assert!(!s.from.exists());
}

#[then("both locations keep their own identities and saved state")]
fn identities_preserved(s: &mut Relocation) {
    s.succeeded();
    s.earlier_identity().expect_at(&s.from);
    s.destination_identity.as_ref().unwrap().expect_at(&s.to);
}

#[then("the relocation succeeds")]
fn relocation_succeeds(s: &mut Relocation) {
    s.succeeded();
}

#[then("the new location keeps the unrelated file")]
fn unrelated_preserved(s: &mut Relocation) {
    assert_eq!(
        fs::read(s.to.join("unrelated")).unwrap(),
        UNRELATED_CONTENTS
    );
    assert_eq!(fs::read_dir(&s.to).unwrap().count(), 1);
}

#[then("the earlier location stays unchanged")]
fn earlier_preserved(s: &mut Relocation) {
    match &s.earlier {
        Earlier::Absent => assert!(!s.from.exists()),
        Earlier::Empty => assert!(fs::read_dir(&s.from).unwrap().next().is_none()),
        Earlier::Identity(files) => files.expect_at(&s.from),
    }
}

#[then("the new location stays absent")]
fn destination_absent(s: &mut Relocation) {
    assert!(!s.to.exists());
}

#[then("relocation is refused while the daemon is running")]
fn relocation_refused(s: &mut Relocation) {
    let error = s.outcome.as_ref().unwrap().as_ref().unwrap_err();
    assert!(
        matches!(error, Error::RelocationBlocked { from, to } if from == &s.from && to == &s.to),
        "{error}"
    );
}

#[test]
fn scenarios() {
    cucumber::Features::<Relocation>::new("AIRC_STATE_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/directory");
cucumber::step_usage_test!(Relocation, FEATURES);
