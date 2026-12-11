//! Real executable candidates for the bounded compatibility and replacement checks.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cucumber::{given, then, when};
use tokio::{sync::watch, task::JoinHandle, time};

use super::Replacement;
use crate::api::RestartNeeded;
use crate::program::{
    CHECK_LIMIT, FileIdentity, LIMIT, ProgramCheck, Step, Watch, follow, validate,
};
use crate::state::Paths;

const WAIT: Duration = Duration::from_secs(10);
const SHORT_LIMIT: Duration = Duration::from_millis(700);
const CHECK_STARTED: &str = "compatibility-started";
const VERSION_PROBE_STARTED: &str = "version-probe-started";
const REHEARSAL: &str = ".journal-check-timeout";
const VERSION_STARTED: &str = "second-version-started";
const VERSION_RESUME: &str = "second-version-resume";
const READABLE_JOURNAL: &str = r#"{"ok":true,"result":{"journal_version":3,"reads_version":3}}"#;

const COMPATIBILITY_ARGUMENTS: &str = r#"test "$#" -eq 6
test "$1" = --state-dir
test "$2" = "$(dirname "$0")/state"
test "$3" = --no-input
test "$4" = --json
test "$5" = daemon
test "$6" = check"#;

#[derive(Debug)]
pub(super) struct Programs {
    validation: Option<Result<String, String>>,
    metadata_checks: Option<[Step; 2]>,
    follower: Option<JoinHandle<()>>,
    restart: Option<watch::Receiver<Option<RestartNeeded>>>,
    directory: tempfile::TempDir,
}

impl Programs {
    fn new() -> Self {
        Self {
            validation: None,
            metadata_checks: None,
            follower: None,
            restart: None,
            directory: tempfile::tempdir().unwrap(),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn state(&self) -> Paths {
        Paths::at(self.file("state"))
    }

    async fn validate(&mut self, check: ProgramCheck) {
        self.validation = Some(
            time::timeout(WAIT, validate(&check, &self.state()))
                .await
                .expect("the configured limit bounded the validation"),
        );
    }

    async fn notice(
        &mut self,
        ready: impl Fn(&Option<RestartNeeded>) -> bool,
    ) -> Option<RestartNeeded> {
        time::timeout(WAIT, self.restart.as_mut().unwrap().wait_for(ready))
            .await
            .expect("the restart notice changed")
            .expect("the program follower is running")
            .clone()
    }
}

impl Drop for Programs {
    fn drop(&mut self) {
        if let Some(follower) = self.follower.take() {
            follower.abort();
        }
    }
}

/// Install by rename so each script has its own file identity.
fn executable(path: &Path, script: &str) {
    let staged = path.with_extension("staged");
    std::fs::write(&staged, script).unwrap();
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(staged, path).unwrap();
}

fn candidate(path: &Path, version: &str, version_action: &str, compatibility_action: &str) {
    executable(
        path,
        &format!(
            "#!/bin/sh\nset -e\nif [ \"$1\" = --version ]; then\ntest \"$#\" -eq 1\n{version_action}\n\
             echo 'airc {version}'\nexit 0\nfi\n{COMPATIBILITY_ARGUMENTS}\n{compatibility_action}\n\
             printf '%s\\n' '{READABLE_JOURNAL}'\n"
        ),
    );
}

#[given("a replacement whose compatibility check prints success and exits with status 5")]
fn failed_compatibility_exit(w: &mut Replacement) {
    let p = Programs::new();
    std::fs::create_dir(&p.state().dir).unwrap();
    candidate(
        &p.file("airc"),
        "99.0.0",
        "",
        &format!("printf '%s\\n' '{READABLE_JOURNAL}'\nexit 5"),
    );
    w.programs = Some(p);
}

#[when("the daemon validates the replacement")]
async fn validate_replacement(w: &mut Replacement) {
    let p = w.programs.as_mut().unwrap();
    p.validate(ProgramCheck::new(p.file("airc"), false)).await;
}

#[then("the replacement is refused because the compatibility check exited unsuccessfully")]
fn refused_compatibility_exit(w: &mut Replacement) {
    let result = w.programs.as_mut().unwrap().validation.take().unwrap();
    assert_eq!(
        result,
        Err("daemon check exited with exit status: 5".into())
    );
}

#[given("a replacement that opens a journal rehearsal and waits during its compatibility check")]
fn rehearsal(w: &mut Replacement) {
    let programs = Programs::new();
    std::fs::create_dir(&programs.state().dir).unwrap();
    drop(crate::state::Journal::open(&programs.state()).unwrap());
    candidate(
        &programs.file("airc"),
        "99.0.0",
        "",
        &format!(
            "mkdir \"$2/{REHEARSAL}\"\ncp \"$2/journal.db\" \"$2/{REHEARSAL}/journal.db\"\n\
             printf '%s\\n' \"$$\" > \"$2/{CHECK_STARTED}\"\nexec sleep 30",
        ),
    );
    w.programs = Some(programs);
}

#[given("a replacement that waits during its version check")]
fn stalled_version(w: &mut Replacement) {
    let p = Programs::new();
    std::fs::create_dir(&p.state().dir).unwrap();
    candidate(
        &p.file("airc"),
        "99.0.0",
        &format!(": > \"$(dirname \"$0\")/{VERSION_PROBE_STARTED}\"\nexec sleep 30"),
        &format!(": > \"$2/{CHECK_STARTED}\""),
    );
    w.programs = Some(p);
}

#[when(
    regex = r"^the daemon validates the replacement with a short (compatibility|version) limit$"
)]
async fn validate_with_limit(w: &mut Replacement, phase: String) {
    let p = w.programs.as_mut().unwrap();
    let mut check = ProgramCheck::new(p.file("airc"), false);
    if phase == "version" {
        check.limit = SHORT_LIMIT;
        assert_eq!(check.check_limit, CHECK_LIMIT);
    } else {
        check.check_limit = SHORT_LIMIT;
        assert_eq!(check.limit, LIMIT);
    }
    p.validate(check).await;
}

#[then(regex = r"^validation reports that the (compatibility|version) check timed out$")]
fn check_timed_out(w: &mut Replacement, phase: String) {
    let p = w.programs.as_mut().unwrap();
    let command = if phase == "version" {
        "--version"
    } else {
        "daemon check"
    };
    assert_eq!(
        p.validation.take().unwrap(),
        Err(format!(
            "{command} did not finish within {} ms",
            SHORT_LIMIT.as_millis()
        )),
    );
}

#[then("the compatibility check never started")]
fn compatibility_never_started(w: &mut Replacement) {
    let p = w.programs.as_ref().unwrap();
    assert!(p.file(VERSION_PROBE_STARTED).is_file());
    assert!(!p.state().dir.join(CHECK_STARTED).exists());
}

#[then("the rehearsal copy has been removed")]
fn rehearsal_removed(w: &mut Replacement) {
    let state = w.programs.as_ref().unwrap().state();
    assert!(
        state.dir.join(CHECK_STARTED).is_file(),
        "the check created a rehearsal"
    );
    assert!(!state.dir.join(REHEARSAL).exists());
}

#[then("the compatibility process has exited")]
fn compatibility_exited(w: &mut Replacement) {
    let state = w.programs.as_ref().unwrap().state();
    let pid: u32 = std::fs::read_to_string(state.dir.join(CHECK_STARTED))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let probe = std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .output()
        .unwrap();
    assert!(
        !probe.status.success(),
        "compatibility process {pid} still exists"
    );
}

#[given("the daemon follows its original executable")]
fn follow_program(w: &mut Replacement) {
    let mut p = Programs::new();
    std::fs::create_dir(&p.state().dir).unwrap();
    let program = p.file("airc");
    candidate(&program, "0.0.1", "", "");
    let mut check = ProgramCheck::new(program.clone(), false);
    check.interval = Duration::from_millis(50);
    std::fs::hard_link(program, p.file("airc.saved")).unwrap();
    let (sender, receiver) = watch::channel(None);
    p.restart = Some(receiver);
    p.follower = Some(tokio::spawn(follow(check, p.state(), sender)));
    w.programs = Some(p);
}

#[when(
    regex = r"^a replacement puts another executable in its place during its (version|compatibility) check$"
)]
async fn replace_during_check(w: &mut Replacement, phase: String) {
    let p = w.programs.as_ref().unwrap();
    let gate = format!(
        "root=$(dirname \"$0\")\n: > \"$root/{VERSION_STARTED}\"\n\
         while [ ! -f \"$root/{VERSION_RESUME}\" ]; do sleep 0.02; done",
    );
    candidate(&p.file("next"), "98.0.0", &gate, "");
    let replace = r#"mv "$(dirname "$0")/next" "$0""#;
    let (version, compatibility) = if phase == "version" {
        (replace, "")
    } else {
        ("", replace)
    };
    candidate(&p.file("airc"), "99.0.0", version, compatibility);

    time::timeout(WAIT, async {
        while !p.file(VERSION_STARTED).is_file() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the second executable began its own validation");
}

#[then("no restart notice has been published")]
fn no_notice(w: &mut Replacement) {
    let receiver = w.programs.as_ref().unwrap().restart.as_ref().unwrap();
    assert!(
        !receiver.has_changed().unwrap(),
        "unexpected restart notice {:?}",
        *receiver.borrow(),
    );
    assert!(receiver.borrow().is_none());
}

#[when("the new executable completes its version check")]
fn resume_check(w: &mut Replacement) {
    std::fs::write(w.programs.as_ref().unwrap().file(VERSION_RESUME), []).unwrap();
}

#[then(regex = r#"^the daemon reports a restart for version "([^"]+)"$"#)]
async fn restart_needed(w: &mut Replacement, version: String) {
    let p = w.programs.as_mut().unwrap();
    assert_eq!(
        p.notice(Option::is_some).await,
        Some(RestartNeeded {
            version,
            program: p.file("airc").display().to_string(),
        }),
    );
}

#[when("the operator restores the original executable")]
fn restore_program(w: &mut Replacement) {
    let p = w.programs.as_ref().unwrap();
    std::fs::rename(p.file("airc.saved"), p.file("airc")).unwrap();
}

#[then("the restart notice clears")]
async fn notice_cleared(w: &mut Replacement) {
    let p = w.programs.as_mut().unwrap();
    assert_eq!(p.notice(Option::is_none).await, None);
    drop(p.restart.take());
    time::timeout(WAIT, p.follower.take().unwrap())
        .await
        .expect("the follower stopped after dropping its receiver")
        .unwrap();
}

#[given("the executable path is a symbolic link to the running file")]
fn linked_executable(w: &mut Replacement) {
    let p = Programs::new();
    candidate(&p.file("original"), "99.0.0", "", "");
    std::os::unix::fs::symlink(p.file("original"), p.file("airc")).unwrap();
    w.programs = Some(p);
}

#[when("only the executable target's modification time changes")]
fn change_target_timestamp(w: &mut Replacement) {
    let p = w.programs.as_mut().unwrap();
    let original = p.file("original");
    let link = p.file("airc");
    let identity = FileIdentity::of(&original).unwrap();
    let mut watch = Watch::new(Some(identity));
    let before = watch.observe(FileIdentity::of(&link));
    let original_metadata = std::fs::metadata(&original).unwrap();
    let time_before = original_metadata.modified().unwrap();
    let earlier = time_before - Duration::from_secs(120);
    std::fs::File::options()
        .write(true)
        .open(&original)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(earlier))
        .unwrap();
    let changed = std::fs::metadata(&original).unwrap();
    assert_ne!(changed.modified().unwrap(), time_before);
    assert_eq!(changed.dev(), original_metadata.dev());
    assert_eq!(changed.ino(), original_metadata.ino());
    assert_eq!(changed.len(), original_metadata.len());
    let after = watch.observe(FileIdentity::of(&link));
    p.metadata_checks = Some([before, after]);
}

#[then("the linked executable goes from unchanged to a new candidate")]
fn linked_candidate(w: &mut Replacement) {
    let p = w.programs.as_mut().unwrap();
    assert_eq!(
        p.metadata_checks.take().unwrap(),
        [Step::Unchanged, Step::Candidate]
    );
}
