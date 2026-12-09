//! The program check: the daemon follows its program file and, when a
//! usable build of a version not earlier than its own replaces it, restarts
//! through launchd or reports that a restart is needed. See ADR 0032.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, SystemTime};

use airc_api::release;
use tokio::sync::watch;

use crate::api;
use crate::state::Paths;

/// Time between two checks of the program file.
pub const INTERVAL: Duration = Duration::from_secs(10);
/// Longest run of `--version` on a replaced program file.
pub const LIMIT: Duration = release::VERSION_LIMIT;
/// Longest run of `daemon check` on a replaced program file. It copies and
/// upgrades the journal when the new build writes a later format, which
/// takes longer than `--version` for a long history.
pub const CHECK_LIMIT: Duration = Duration::from_secs(120);
/// Longest wait for requests in progress before a service daemon exits.
pub const DRAIN: Duration = Duration::from_secs(10);

/// How a daemon follows its program file.
#[derive(Clone, Debug)]
pub struct ProgramCheck {
    /// The program file: the absolute path the daemon was started from.
    /// On macOS this is the path it was invoked by, symbolic links not
    /// resolved; on Linux `current_exe` resolves them.
    pub program: PathBuf,
    /// Whether the daemon runs as the launchd service of its state
    /// directory. A service daemon exits with status 75 for an accepted
    /// program file, and launchd starts the new file. A foreground daemon
    /// reports `restart_needed` instead.
    pub service: bool,
    /// Time between two checks: [`INTERVAL`].
    pub interval: Duration,
    /// Longest run of `--version`: [`LIMIT`].
    pub limit: Duration,
    /// Longest run of `daemon check`: [`CHECK_LIMIT`].
    pub check_limit: Duration,
    /// Longest wait for requests in progress before a service daemon
    /// exits: [`DRAIN`].
    pub drain: Duration,
    /// The identity of the program file when the check was made, before
    /// the daemon loaded its keys or reached the network.
    started: Option<FileIdentity>,
}

impl ProgramCheck {
    /// The check of `program` with the intervals and limits of ADR 0032.
    /// Reads the identity of the program file now: make the check as early
    /// in the process as possible.
    #[must_use]
    pub fn new(program: PathBuf, service: bool) -> Self {
        Self {
            started: FileIdentity::of(&program).ok(),
            program,
            service,
            interval: INTERVAL,
            limit: LIMIT,
            check_limit: CHECK_LIMIT,
            drain: DRAIN,
        }
    }
}

/// What identifies the content of a file without reading it: device,
/// inode, size, and modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    device: u64,
    inode: u64,
    size: u64,
    modified: Option<SystemTime>,
}

impl FileIdentity {
    /// The identity of the file at `path`, following symbolic links. A
    /// path that names something other than a file is an error.
    pub(crate) fn of(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
        }
        #[cfg(unix)]
        let (device, inode) = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        #[cfg(not(unix))]
        let (device, inode) = (0, 0);
        Ok(Self {
            device,
            inode,
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// What one check of the program file found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The file is the one the daemon started from, or one already judged,
    /// or a candidate was just recorded and waits for the next check.
    Unchanged,
    /// A new identity: a candidate, judged at the next check if unchanged.
    Candidate,
    /// The file is absent. Reported once until it is present again.
    Missing,
    /// The candidate kept its identity since the last check: validate it.
    Validate(FileIdentity),
    /// The file is again the one the daemon started from, after a
    /// replacement was accepted: no restart is needed any more.
    Reverted,
}

/// The candidate rules of ADR 0032 between checks.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    /// The identity when the daemon started, if the file was present.
    started: Option<FileIdentity>,
    candidate: Option<FileIdentity>,
    rejected: Option<FileIdentity>,
    accepted: Option<FileIdentity>,
    missing: bool,
}

impl Watch {
    pub(crate) fn new(started: Option<FileIdentity>) -> Self {
        Self {
            started,
            ..Self::default()
        }
    }

    /// Records what a check found and says what to do.
    pub(crate) fn observe(&mut self, seen: io::Result<FileIdentity>) -> Step {
        let Ok(identity) = seen else {
            self.candidate = None;
            if self.missing {
                return Step::Unchanged;
            }
            self.missing = true;
            return Step::Missing;
        };
        self.missing = false;
        if Some(identity) == self.started && self.accepted.take().is_some() {
            self.candidate = None;
            return Step::Reverted;
        }
        let judged = [self.started, self.rejected, self.accepted].contains(&Some(identity));
        if judged {
            self.candidate = None;
            return Step::Unchanged;
        }
        if self.candidate.take() == Some(identity) {
            return Step::Validate(identity);
        }
        self.candidate = Some(identity);
        Step::Candidate
    }

    /// Records that `identity` failed validation: it is not validated again
    /// until the file changes.
    pub(crate) fn reject(&mut self, identity: FileIdentity) {
        self.rejected = Some(identity);
    }

    /// Records that `identity` passed validation.
    pub(crate) fn accept(&mut self, identity: FileIdentity) {
        self.accepted = Some(identity);
    }
}

/// The version that `airc --version` printed in `stdout`, if it is not
/// earlier than `running`; else why the file is refused.
pub(crate) fn judge_version(stdout: &str, running: &str) -> Result<String, String> {
    let version = release::reported_version(stdout)
        .ok_or_else(|| format!("--version printed {:?}, not a version", stdout.trim()))?;
    match release::compare(version, running) {
        None => Err(format!("the running version {running:?} is not a version")),
        Some(Ordering::Less) => Err(format!(
            "its version {version} is earlier than the running {running}"
        )),
        Some(_) => Ok(version.to_owned()),
    }
}

/// Whether the result `airc daemon check --json` printed in `stdout`
/// reports that the build reads the journal; else why the file is refused.
pub(crate) fn judge_check(stdout: &str) -> Result<(), String> {
    let answer: serde_json::Value = serde_json::from_str(stdout.trim())
        .map_err(|_| "daemon check printed no JSON result".to_owned())?;
    if answer["ok"] != true {
        let error = &answer["error"];
        return Err(format!(
            "daemon check failed with {:?}: {:?}",
            error["code"].as_str().unwrap_or("no code"),
            error["message"].as_str().unwrap_or_default()
        ));
    }
    let result = &answer["result"];
    let reads = result["reads_version"]
        .as_u64()
        .ok_or_else(|| "daemon check reported no journal version it reads".to_owned())?;
    match &result["journal_version"] {
        serde_json::Value::Null => Ok(()),
        found => match found.as_u64() {
            Some(found) if found <= reads => Ok(()),
            _ => Err(format!(
                "daemon check reports journal version {found}, which version {reads} cannot read"
            )),
        },
    }
}

/// Runs `program` with `args` for at most `limit`. Returns its exit status
/// and standard output. A program still running at the limit is killed,
/// and has ended when this returns.
async fn run(
    program: &Path,
    args: &[&OsStr],
    limit: Duration,
) -> Result<(ExitStatus, String), String> {
    use tokio::io::AsyncReadExt;
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("cannot be run: {error}"))?;
    let mut stdout = child.stdout.take().expect("piped");
    let finished = tokio::time::timeout(limit, async {
        let mut output = Vec::new();
        let read = stdout.read_to_end(&mut output).await;
        let status = child.wait().await;
        read.and(status).map(|status| (status, output))
    })
    .await;
    match finished {
        Ok(Ok((status, output))) => Ok((status, String::from_utf8_lossy(&output).into_owned())),
        Ok(Err(error)) => Err(format!("cannot be run: {error}")),
        Err(_) => {
            // Killed and waited for, so that what it left can be removed.
            let _ = child.kill().await;
            Err(format!("did not finish within {} ms", limit.as_millis()))
        }
    }
}

/// Runs the program file with `--version` and then with `daemon check`.
/// Returns the version it reports, or why it is refused.
async fn validate(check: &ProgramCheck, paths: &Paths) -> Result<String, String> {
    let (status, stdout) = run(&check.program, &[OsStr::new("--version")], check.limit)
        .await
        .map_err(|reason| format!("--version {reason}"))?;
    if !status.success() {
        return Err(format!("--version exited with {status}"));
    }
    let version = judge_version(&stdout, airc_proto::BUILD_VERSION)?;
    let args = [
        OsStr::new("--state-dir"),
        paths.dir.as_os_str(),
        OsStr::new("--no-input"),
        OsStr::new("--json"),
        OsStr::new("daemon"),
        OsStr::new("check"),
    ];
    let checked = run(&check.program, &args, check.check_limit).await;
    // A check killed at its limit leaves its copy of the journal.
    airc_runtime::Journal::remove_stale_rehearsals(&paths.dir);
    let (_, stdout) = checked.map_err(|reason| format!("daemon check {reason}"))?;
    judge_check(&stdout)?;
    Ok(version)
}

/// Checks the program file every `check.interval` and publishes each
/// accepted replacement in `accepted`. Runs until the daemon drops the
/// receivers.
pub(crate) async fn follow(
    check: ProgramCheck,
    paths: Paths,
    accepted: watch::Sender<Option<api::RestartNeeded>>,
) {
    let program = check.program.display().to_string();
    let mut watch = Watch::new(check.started);
    let mut timer =
        tokio::time::interval_at(tokio::time::Instant::now() + check.interval, check.interval);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    while !accepted.is_closed() {
        timer.tick().await;
        match watch.observe(FileIdentity::of(&check.program)) {
            Step::Unchanged | Step::Candidate => {}
            Step::Reverted => {
                tracing::warn!(%program, "the program file is again the running build");
                accepted.send_replace(None);
            }
            Step::Missing => {
                tracing::warn!(%program, "the program file is missing; the daemon keeps running");
            }
            Step::Validate(identity) => match validate(&check, &paths).await {
                // A file replaced during validation is a new candidate.
                Ok(_) if FileIdentity::of(&check.program).ok() != Some(identity) => {}
                Ok(version) => {
                    watch.accept(identity);
                    if !check.service {
                        tracing::warn!(
                            %program,
                            running = airc_proto::BUILD_VERSION,
                            replaced_by = %version,
                            "the program file was replaced; restart the daemon to run it"
                        );
                    }
                    accepted.send_replace(Some(api::RestartNeeded {
                        version,
                        program: program.clone(),
                    }));
                }
                Err(reason) => {
                    watch.reject(identity);
                    tracing::warn!(
                        %program,
                        %reason,
                        "the replaced program file is not used; the daemon keeps running"
                    );
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(inode: u64, size: u64) -> FileIdentity {
        FileIdentity {
            device: 1,
            inode,
            size,
            modified: None,
        }
    }

    fn missing() -> io::Result<FileIdentity> {
        Err(io::ErrorKind::NotFound.into())
    }

    #[test]
    fn an_unchanged_identity_is_left_alone() {
        let started = identity(1, 100);
        let mut watch = Watch::new(Some(started));
        for _ in 0..3 {
            assert_eq!(watch.observe(Ok(started)), Step::Unchanged);
        }
    }

    #[test]
    fn a_change_is_validated_once_it_holds_for_a_check() {
        let mut watch = Watch::new(Some(identity(1, 100)));
        // Still being written: each check sees another size.
        assert_eq!(watch.observe(Ok(identity(2, 10))), Step::Candidate);
        assert_eq!(watch.observe(Ok(identity(2, 50))), Step::Candidate);
        assert_eq!(watch.observe(Ok(identity(2, 90))), Step::Candidate);
        // Unchanged at the next check: validated.
        let written = identity(2, 90);
        assert_eq!(watch.observe(Ok(written)), Step::Validate(written));
        watch.accept(written);
        assert_eq!(watch.observe(Ok(written)), Step::Unchanged);
    }

    #[test]
    fn a_rejected_file_is_validated_again_only_after_it_changes() {
        let mut watch = Watch::new(Some(identity(1, 100)));
        let broken = identity(2, 100);
        assert_eq!(watch.observe(Ok(broken)), Step::Candidate);
        assert_eq!(watch.observe(Ok(broken)), Step::Validate(broken));
        watch.reject(broken);
        for _ in 0..3 {
            assert_eq!(watch.observe(Ok(broken)), Step::Unchanged);
        }
        let fixed = identity(3, 100);
        assert_eq!(watch.observe(Ok(fixed)), Step::Candidate);
        assert_eq!(watch.observe(Ok(fixed)), Step::Validate(fixed));
    }

    #[test]
    fn a_missing_file_is_reported_once_and_never_validated() {
        let started = identity(1, 100);
        let mut watch = Watch::new(Some(started));
        assert_eq!(watch.observe(Ok(identity(2, 100))), Step::Candidate);
        assert_eq!(watch.observe(missing()), Step::Missing);
        for _ in 0..3 {
            assert_eq!(watch.observe(missing()), Step::Unchanged);
        }
        // The candidate before the gap does not carry over.
        assert_eq!(watch.observe(Ok(identity(2, 100))), Step::Candidate);
        assert_eq!(watch.observe(missing()), Step::Missing);
        assert_eq!(watch.observe(Ok(started)), Step::Unchanged);
        // A daemon whose file was missing at start validates a new one.
        let mut watch = Watch::new(None);
        assert_eq!(watch.observe(missing()), Step::Missing);
        let new = identity(4, 100);
        assert_eq!(watch.observe(Ok(new)), Step::Candidate);
        assert_eq!(watch.observe(Ok(new)), Step::Validate(new));
    }

    #[test]
    fn a_file_is_refused_for_an_earlier_version() {
        assert_eq!(
            judge_version("airc 0.2.0+g0123456789ab\n", "0.1.0+gfedcba987654.dirty"),
            Ok("0.2.0+g0123456789ab".to_owned())
        );
        // A rebuild of the same version is not earlier.
        assert_eq!(
            judge_version("airc 0.1.0\n", "0.1.0+gfedcba987654"),
            Ok("0.1.0".to_owned())
        );
        assert!(judge_version("airc 0.1.0\n", "0.2.0").is_err());
        assert!(judge_version("airc 1.0.0-rc.1\n", "1.0.0").is_err());
        assert!(judge_version("airc\n", "0.1.0").is_err());
        assert!(judge_version("other 0.3.0\n", "0.1.0").is_err());
        assert!(judge_version("airc next\n", "0.1.0").is_err());
    }

    #[test]
    fn a_file_is_refused_when_daemon_check_fails() {
        let reads = r#"{"ok":true,"result":{"journal_version":3,"reads_version":3,"upgrade":false,"backup":null}}"#;
        assert_eq!(judge_check(reads), Ok(()));
        let upgrades = r#"{"ok":true,"result":{"journal_version":2,"reads_version":3,"upgrade":true,"backup":"journal.db.v2"}}"#;
        assert_eq!(judge_check(upgrades), Ok(()));
        let fresh = r#"{"ok":true,"result":{"journal_version":null,"reads_version":3,"upgrade":false,"backup":null}}"#;
        assert_eq!(judge_check(fresh), Ok(()));
        let failed = r#"{"ok":false,"error":{"code":"state_directory","message":"journal.db: newer version","retryable":false}}"#;
        assert!(
            judge_check(failed).is_err_and(|reason| reason.contains("state_directory")),
            "{:?}",
            judge_check(failed)
        );
        let newer = r#"{"ok":true,"result":{"journal_version":4,"reads_version":3}}"#;
        assert!(judge_check(newer).is_err());
        assert!(judge_check(r#"{"ok":true,"result":{}}"#).is_err());
        assert!(judge_check("Local file formats checked").is_err());
        assert!(judge_check("").is_err());
    }

    #[test]
    fn a_return_to_the_starting_build_clears_an_accepted_file() {
        let started = identity(1, 100);
        let mut watch = Watch::new(Some(started));
        let newer = identity(2, 100);
        assert_eq!(watch.observe(Ok(newer)), Step::Candidate);
        assert_eq!(watch.observe(Ok(newer)), Step::Validate(newer));
        watch.accept(newer);
        assert_eq!(watch.observe(Ok(started)), Step::Reverted);
        assert_eq!(watch.observe(Ok(started)), Step::Unchanged);
        // The same newer file is a candidate again.
        assert_eq!(watch.observe(Ok(newer)), Step::Candidate);
    }

    /// Writes, by rename, a script that answers `--version` with `version`
    /// after running `before`, and `daemon check` with a journal it reads.
    #[cfg(unix)]
    fn script(path: &Path, version: &str, before: &str) {
        use std::os::unix::fs::PermissionsExt;
        let staged = path.with_extension("staged");
        std::fs::write(
            &staged,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then {before} echo 'airc {version}'; exit 0; fi\n\
                 echo '{{\"ok\":true,\"result\":{{\"journal_version\":3,\"reads_version\":3}}}}'\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&staged, path).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_daemon_check_killed_at_its_limit_leaves_no_journal_copy() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let program = directory.path().join("airc");
        // `daemon check` starts a rehearsal and outlives its limit.
        std::fs::write(
            &program,
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'airc 99.0.0'; exit 0; fi\n\
             mkdir \"$2/.journal-check-killed\"\nexec sleep 30\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut check = ProgramCheck::new(program, false);
        check.check_limit = Duration::from_millis(500);
        // `--version` keeps its own limit.
        assert_eq!(check.limit, LIMIT);
        let paths = Paths::at(&state);
        let started = std::time::Instant::now();
        let refused = validate(&check, &paths).await.unwrap_err();
        assert!(refused.contains("did not finish"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!state.join(".journal-check-killed").exists());
    }

    #[cfg(unix)]
    async fn until(
        restart: &mut watch::Receiver<Option<api::RestartNeeded>>,
        done: impl Fn(&Option<api::RestartNeeded>) -> bool,
    ) -> Option<api::RestartNeeded> {
        tokio::time::timeout(Duration::from_secs(20), restart.wait_for(done))
            .await
            .expect("in time")
            .expect("the check runs")
            .clone()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_replaced_during_validation_is_validated_anew_and_a_revert_clears_it() {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("airc");
        script(&program, "0.0.1", "");
        let mut check = ProgramCheck::new(program.clone(), false);
        check.interval = Duration::from_millis(50);
        // The starting build, kept by a second link to restore its identity.
        let saved = directory.path().join("airc.saved");
        std::fs::hard_link(&program, &saved).unwrap();
        let (sender, mut restart) = watch::channel(None);
        let follower = tokio::spawn(follow(check, Paths::at(directory.path()), sender));

        // The first replacement is replaced while its --version runs.
        let next = directory.path().join("next");
        script(&next, "98.0.0", "");
        let moved = format!("mv '{}' '{}';", next.display(), program.display());
        script(&program, "99.0.0", &moved);
        let accepted = until(&mut restart, Option::is_some).await;
        assert_eq!(
            accepted.map(|restart| restart.version).as_deref(),
            Some("98.0.0")
        );

        // Back to the starting build: no restart is needed.
        std::fs::rename(&saved, &program).unwrap();
        assert_eq!(until(&mut restart, Option::is_none).await, None);
        follower.abort();
    }
}
