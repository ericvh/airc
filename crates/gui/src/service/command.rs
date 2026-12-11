//! Locates, installs, and invokes the CLI used by the settings window.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use airc_api::process::output_within;
use airc_state::Paths;
use airc_state::files::same_bytes;

use super::{Failure, Job, Keys, SERVICE, Suite};

/// File name of the command.
const NAME: &str = if cfg!(windows) { "airc.exe" } else { "airc" };

/// Longest time one command of a job may run before it is killed, unless
/// it may wait for the user (see [`limit`]). Shorter in tests.
const INVOKE_LIMIT: Duration = if cfg!(test) {
    Duration::from_millis(500)
} else {
    Duration::from_secs(120)
};

/// The time limit of the command with `args`. A command that may use the
/// credential store, `init --credential-store`, can wait on an unlock or
/// access prompt of the Secret Service or the Keychain and has none: a kill
/// there could leave a stored credential without its `keys.json`.
fn limit(args: &[&str]) -> Option<Duration> {
    (!args.contains(&"--credential-store")).then_some(INVOKE_LIMIT)
}

/// The command an application bundle holds beside this executable.
fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let in_bundle = dir.ends_with("Contents/MacOS");
    let command = dir.join(NAME);
    (in_bundle && command.is_file()).then_some(command)
}

/// Where the bundled command is installed: `~/.local/bin/airc`.
fn installed() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".local/bin").join(NAME))
}

/// The `airc` command: in a bundle the installed one while it equals the
/// bundled one; else the one beside this executable, the installed one, and
/// the first on the search path and in the
/// places installers use, which a login session's path may lack.
pub(super) fn tool() -> Option<PathBuf> {
    // Tests run no command.
    if cfg!(test) {
        return None;
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(NAME)));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let known = [
        home.as_ref().map(|home| home.join(".cargo/bin")),
        Some(PathBuf::from("/opt/homebrew/bin")),
        Some(PathBuf::from("/usr/local/bin")),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    // In a bundle the installed command counts while it is the bundle's
    // own: another one is replaced at the next start.
    let first = bundled()
        .and_then(|bundled| installed().filter(|installed| same_bytes(&bundled, installed)));
    first
        .into_iter()
        .chain(beside)
        .chain(installed())
        .chain(
            std::env::split_paths(&path)
                .chain(known.into_iter().flatten())
                .map(|dir| dir.join(NAME)),
        )
        .find(|candidate| candidate.is_file())
}

/// Copies `from` to `to` unless `to` already holds the same bytes.
#[cfg(test)]
fn install(from: &Path, to: &Path) -> std::io::Result<()> {
    install_if(from, to, |_, _| true).map(|_| ())
}

/// Name of the lock file beside the installed command.
fn lock_name() -> String {
    format!(".{NAME}.lock")
}

/// Copies `from` to `to` when their bytes differ and `wanted(from, to)`
/// holds. True when it copied. The decision and the copy happen while this
/// process holds the lock file `.airc.lock` beside `to`, so that another
/// install, in this application or another copy of it, cannot replace `to`
/// between them: an older application never puts back its build over a
/// newer one installed meanwhile. The lock file stays: an install that
/// opened it before its removal would lock the removed file while another
/// locks a new one, and earlier builds do not check for that. Partial
/// files that an interrupted install left are removed first. The copy
/// replaces `to` in one rename and carries no extended attribute, so that
/// a download's quarantine does not follow it.
fn install_if(
    from: &Path,
    to: &Path,
    wanted: impl FnOnce(&Path, &Path) -> bool,
) -> std::io::Result<bool> {
    let dir = to.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(lock_name()))?;
    lock.lock()?;
    remove_partials(dir);
    if same_bytes(from, to) || !wanted(from, to) {
        return Ok(false);
    }
    let bytes = std::fs::read(from)?;
    static PARTIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = PARTIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = dir.join(format!(".{NAME}.{}.{serial}", std::process::id()));
    let written = std::fs::write(&partial, bytes)
        .and_then(|()| executable(&partial))
        .and_then(|()| std::fs::rename(&partial, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written.map(|()| true)
}

/// Removes the partial files `.airc.PID.N` in `dir`, where `PID` and `N`
/// are decimal digits; other files are left. Every install writes its
/// partial file while it holds the lock, so a partial file found by the
/// holder of the lock was left by an install that ended before its rename.
fn remove_partials(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(is_partial) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Whether `name` is that of a partial file `.airc.PID.N`.
fn is_partial(name: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    name.strip_prefix(&format!(".{NAME}."))
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(pid, serial)| digits(pid) && digits(serial))
}

#[cfg(unix)]
fn executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// The command that runs the update check: the bundled one in a bundle,
/// else [`tool`].
pub(crate) fn update_command() -> Option<PathBuf> {
    bundled().or_else(tool)
}

/// The version `program --version` reports, if it answers in time with
/// `airc VERSION`.
fn version(program: &Path) -> Option<String> {
    let output = output_within(
        Command::new(program).arg("--version"),
        Some(airc_api::release::VERSION_LIMIT),
    )
    .ok()?;
    let stdout = String::from_utf8(output.stdout).ok()?;
    let version = airc_api::release::reported_version(&stdout)?;
    output.status.success().then(|| version.to_owned())
}

/// Whether the bundled command replaces the installed one: their bytes
/// differ and the bundled build is not older. A bundled command that
/// reports no version replaces nothing; an installed file that reports
/// none, missing or damaged, is replaced. An older application opened
/// from a download thus never puts back a build that refuses the journal
/// a newer one upgraded.
fn replaces(differ: bool, bundled: Option<&str>, installed: Option<&str>) -> bool {
    differ
        && match (bundled, installed) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(bundled), Some(installed)) => airc_api::release::compare(bundled, installed)
                .is_some_and(|order| order != std::cmp::Ordering::Less),
        }
}

/// Whether the service's program is the installed path, the one command a
/// launch install may replace. It replaces it when the bundled command
/// [`replaces`] it.
fn names_installed(program: Option<&str>, installed: &Path) -> bool {
    program.is_some_and(|program| Path::new(program) == installed)
}

/// At launch, from a bundle: installs the bundled command when the login
/// service of `paths` names the installed path and that file holds an
/// older build or other bytes of the same version, as after the
/// application was updated while its daemon ran. The program check of the
/// running daemon then restarts it (ADR 0032). Returns the path installed,
/// if any. Runs commands: call it off the UI thread.
pub(crate) fn install_at_launch(paths: &Paths) -> Result<Option<PathBuf>, String> {
    let (Some(from), Some(to)) = (bundled(), installed()) else {
        return Ok(None);
    };
    if !SERVICE {
        return Ok(None);
    }
    let tool = tool().unwrap_or_else(|| from.clone());
    let info = invoke(&tool, explicit(paths).as_deref(), &["service", "info"])?;
    // The versions are asked for only when the service names the file and
    // the bytes differ, and while the install lock is held.
    if !names_installed(info["program"].as_str(), &to) {
        return Ok(None);
    }
    let wanted =
        |from: &Path, to: &Path| replaces(true, version(from).as_deref(), version(to).as_deref());
    install_if(&from, &to, wanted)
        .map(|installed| installed.then(|| to.clone()))
        .map_err(|error| format!("airc could not be installed at {}: {error}", to.display()))
}

/// The command `job` runs. A job that starts the daemon first installs the
/// bundled command, when this executable is in a bundle, and runs the
/// installed one. On failure: the command as it was, and why.
pub(super) fn prepare(tool: PathBuf, job: Job) -> Result<PathBuf, (PathBuf, String)> {
    let starts = matches!(
        job,
        Job::Setup(..) | Job::Start | Job::Restart | Job::Adopt | Job::Reinstall
    );
    let (Some(from), Some(to)) = (bundled().filter(|_| starts), installed()) else {
        return Ok(tool);
    };
    let wanted =
        |from: &Path, to: &Path| replaces(true, version(from).as_deref(), version(to).as_deref());
    match install_if(&from, &to, wanted) {
        // Installed, or already the same bytes, or the installed build is
        // newer, or the bundled one reports no version: the installed
        // command starts the daemon, as the launch install would leave it.
        Ok(_) => Ok(if to.is_file() { to } else { tool }),
        Err(error) => Err((
            tool,
            format!("airc could not be installed at {}: {error}", to.display()),
        )),
    }
}

/// The state directory to name to the command: none when it is the one the
/// command chooses by itself.
pub(super) fn explicit(paths: &Paths) -> Option<PathBuf> {
    let default = Paths::resolve(None).ok().map(|paths| paths.dir);
    (default.as_deref() != Some(paths.dir.as_path())).then(|| paths.dir.clone())
}

pub(super) fn perform(
    tool: &Path,
    state: Option<&Path>,
    job: Job,
) -> Result<&'static str, Failure> {
    let run = |title: &str, args: &[&str]| {
        invoke(tool, state, args)
            .map(|_| ())
            .map_err(|reason| Failure::new(title, &reason))
    };
    const START: &str = "The daemon did not start";
    const STOP: &str = "The daemon was not stopped";
    // Asked before a running daemon is stopped: whether this command can
    // start one for the state directory as it is.
    let check = |title: &str| run(title, &["daemon", "check"]);
    const KEPT: &str = "The daemon was left running: this airc cannot start it again";
    match job {
        Job::Inspect => Ok(""),
        Job::Setup(suite, keys) => {
            let mut args = vec!["init", "--suite"];
            args.push(match suite {
                Suite::Classic => "classic",
                Suite::PostQuantum => "post-quantum",
                Suite::Hybrid => "hybrid",
            });
            if keys == Keys::CredentialStore {
                args.push("--credential-store");
            }
            run("The identity was not created", &args)?;
            if SERVICE {
                run(
                    "The identity was created, and the daemon did not start",
                    &["service", "start"],
                )?;
                Ok("The identity was created and the daemon runs.")
            } else {
                Ok("The identity was created. Start the daemon with 'airc daemon run'.")
            }
        }
        Job::Start => {
            check(START)?;
            run(START, &["service", "start"]).map(|()| "The daemon runs.")
        }
        Job::Reinstall => {
            check(START)?;
            run(START, &["service", "stop"])?;
            run(START, &["service", "start"]).map(|()| "The daemon runs.")
        }
        Job::Restart => {
            check(KEPT)?;
            run("The daemon was not restarted", &["service", "restart"])
                .map(|()| "The daemon was restarted.")
        }
        Job::Adopt => {
            check(KEPT)?;
            run(STOP, &["daemon", "stop"])?;
            // The stopped daemon may hold its socket for a moment longer.
            let start = || {
                run(
                    "The daemon was stopped and did not start again",
                    &["service", "start"],
                )
            };
            let mut started = start();
            for _ in 0..20 {
                if started.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
                started = start();
            }
            started.map(|()| "The daemon was restarted and now runs as a service.")
        }
        Job::Stop => run(STOP, &["service", "stop"]).map(|()| "The daemon was stopped."),
        Job::StopDaemon => run(STOP, &["daemon", "stop"]).map(|()| "The daemon was stopped."),
    }
}

/// Runs the command and returns its JSON result, or its error message.
pub(super) fn invoke(
    tool: &Path,
    state: Option<&Path>,
    args: &[&str],
) -> Result<serde_json::Value, String> {
    invoke_os(tool, state, args.iter().map(OsStr::new), limit(args))
}

pub(super) fn backup(tool: &Path, state: Option<&Path>, to: &Path) -> Result<(), String> {
    invoke_os(
        tool,
        state,
        [
            OsStr::new("daemon"),
            OsStr::new("backup"),
            OsStr::new("--to"),
            to.as_os_str(),
        ],
        None,
    )
    .map(drop)
}

fn invoke_os<'a>(
    tool: &Path,
    state: Option<&Path>,
    args: impl IntoIterator<Item = &'a OsStr>,
    duration: Option<Duration>,
) -> Result<serde_json::Value, String> {
    let mut command = Command::new(tool);
    command.args(["--json", "--no-input"]);
    if let Some(dir) = state {
        command.arg("--state-dir").arg(dir);
    }
    let output = output_within(command.args(args), duration)
        .map_err(|error| format!("{} {error}", tool.display()))?;
    match answer(&output.stdout) {
        Some(Ok(result)) => Ok(result),
        Some(Err(Some(message))) => Err(message),
        Some(Err(None)) | None => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(stderr.lines().last().map_or_else(
                || format!("airc ended with {}", output.status),
                str::to_owned,
            ))
        }
    }
}

/// The command's JSON answer: its result, or its error message if it gives
/// one. `None` when the output is not JSON.
pub(crate) fn answer(stdout: &[u8]) -> Option<Result<serde_json::Value, Option<String>>> {
    let mut answer: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    Some(if answer["ok"] == true {
        Ok(answer["result"].take())
    } else {
        Err(answer["error"]["message"].as_str().map(str::to_owned))
    })
}

#[cfg(test)]
mod tests {
    use super::{answer, install, install_if, invoke, names_installed, replaces};

    /// The files in `dir` other than the install lock.
    fn listed(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| *name != super::lock_name())
            .collect()
    }
    use crate::service::Service;

    #[cfg(unix)]
    #[test]
    fn backup_keeps_default_state_resolution_and_names_explicit_profiles() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("airc");
        let destination = dir.path().join("backup with spaces");
        let profile = dir.path().join("other state");
        std::fs::write(
            &tool,
            concat!(
                "#!/bin/sh\n",
                "set -eu\n",
                "for destination do :; done\n",
                "printf '%s\\n' \"$@\" > \"$destination\"\n",
                "printf '%s\\n' '{\"ok\":true,\"result\":null}'\n",
            ),
        )
        .unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();

        let fixed = ["daemon", "backup", "--to", destination.to_str().unwrap()];
        for state in [None, Some(profile.as_path())] {
            super::backup(&tool, state, &destination).unwrap();
            let mut expected = vec!["--json", "--no-input"];
            if let Some(state) = state {
                expected.extend(["--state-dir", state.to_str().unwrap()]);
            }
            expected.extend(fixed);
            let invocation = std::fs::read_to_string(&destination).unwrap();
            assert!(invocation.lines().eq(expected), "{invocation:?}");
        }
    }

    #[test]
    fn answers_give_the_result_or_the_message() {
        let ok = br#"{"ok":true,"result":{"registered":true,"running":false,"loaded":true,"pid":null,"last_exit":78,"plist":"/a b/x.plist","log":"/l","label":"airc.daemon.0"}}"#;
        let service: Service = serde_json::from_value(answer(ok).unwrap().unwrap()).unwrap();
        assert_eq!(
            service,
            Service {
                registered: true,
                running: false,
                last_exit: Some(78),
                plist: Some("/a b/x.plist".into()),
                log: Some("/l".into()),
                program: None,
                run_options: None,
            }
        );
        let failed = br#"{"error":{"code":"keys_locked","message":"the keys are protected","retryable":false},"ok":false}"#;
        assert_eq!(
            answer(failed).unwrap().unwrap_err().unwrap(),
            "the keys are protected"
        );
        assert!(answer(b"panicked").is_none());
    }

    #[test]
    fn installing_copies_the_command_and_leaves_an_equal_one_alone() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("bundle-airc");
        let to = dir.path().join("home/.local/bin/airc");
        std::fs::write(&from, b"first").unwrap();
        install(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o755);
        }
        let before = to.metadata().unwrap().modified().unwrap();
        install(&from, &to).unwrap();
        assert_eq!(to.metadata().unwrap().modified().unwrap(), before);
        std::fs::write(&from, b"second").unwrap();
        install(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"second");
        // Nothing but the command and the lock is left in its directory.
        assert_eq!(listed(to.parent().unwrap()), ["airc"]);
        assert!(install(&dir.path().join("absent"), &to).is_err());
    }

    #[test]
    fn partial_files_of_an_interrupted_install_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("bundle-airc");
        let to = dir.path().join("bin/airc");
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(&from, b"whole").unwrap();
        std::fs::write(to.with_file_name(".airc.4242.0"), b"part").unwrap();
        std::fs::write(to.with_file_name("other"), b"kept").unwrap();
        // Files that only begin like a partial file are kept.
        let kept = [".airc.backup", ".airc.4242.0.old", ".airc.x.1", ".airc.1."];
        for name in kept {
            std::fs::write(to.with_file_name(name), b"kept").unwrap();
        }
        install(&from, &to).unwrap();
        let mut left = listed(to.parent().unwrap());
        left.sort();
        let mut expected = vec!["airc", "other"];
        expected.extend(kept);
        expected.sort();
        assert_eq!(left, expected);
    }

    #[test]
    fn an_older_install_decided_before_a_newer_one_does_not_win() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("bin/airc");
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(&to, b"0.1.0").unwrap();
        let older = dir.path().join("older");
        let newer = dir.path().join("newer");
        std::fs::write(&older, b"0.2.0").unwrap();
        std::fs::write(&newer, b"0.3.0").unwrap();
        // A stub's bytes are its version.
        let read = |path: &std::path::Path| std::fs::read_to_string(path).ok();
        let wanted = |from: &std::path::Path, to: &std::path::Path| {
            replaces(true, read(from).as_deref(), read(to).as_deref())
        };
        let decided = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                install_if(&older, &to, |from, to| {
                    let wanted = wanted(from, to);
                    // The newer install starts after this decision and
                    // before the rename.
                    decided.wait();
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    wanted
                })
                .unwrap();
            });
            scope.spawn(|| {
                decided.wait();
                install_if(&newer, &to, wanted).unwrap();
            });
        });
        assert_eq!(std::fs::read(&to).unwrap(), b"0.3.0");
    }

    #[test]
    fn a_launch_installs_only_a_build_not_older_for_a_service_that_names_it() {
        let installed = std::path::Path::new("/home/me/.local/bin/airc");
        let named = Some("/home/me/.local/bin/airc");
        let decide = |program, differ, bundled, held| {
            names_installed(program, installed) && replaces(differ, bundled, held)
        };
        assert!(decide(named, true, Some("0.3.0"), Some("0.2.0")));
        // Another build of the same version.
        assert!(decide(named, true, Some("0.2.0+gaa"), Some("0.2.0+gbb")));
        // An older application never puts back an older build.
        assert!(!decide(named, true, Some("0.2.0"), Some("0.3.0")));
        // The same bytes, another program, or none: nothing to do.
        assert!(!decide(named, false, Some("0.3.0"), Some("0.2.0")));
        assert!(!decide(
            Some("/opt/homebrew/bin/airc"),
            true,
            Some("0.3.0"),
            Some("0.2.0")
        ));
        assert!(!decide(None, true, Some("0.3.0"), Some("0.2.0")));
        // A bundled command that reports no version replaces nothing; an
        // installed file that reports none is replaced.
        assert!(!decide(named, true, None, Some("0.2.0")));
        assert!(decide(named, true, Some("0.3.0"), None));
        // The settings window's install follows the same rule.
        assert!(!replaces(true, Some("0.1.0"), Some("0.2.0")));
        assert!(replaces(true, Some("0.2.0"), Some("0.2.0")));
    }

    #[test]
    fn concurrent_installs_leave_one_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("bin/airc");
        let sources: Vec<_> = (0..4u8)
            .map(|index| {
                let from = dir.path().join(format!("source-{index}"));
                std::fs::write(&from, vec![index; 1 << 20]).unwrap();
                from
            })
            .collect();
        std::thread::scope(|scope| {
            for from in &sources {
                let to = &to;
                scope.spawn(move || install(from, to).unwrap());
            }
        });
        let written = std::fs::read(&to).unwrap();
        assert_eq!(written.len(), 1 << 20);
        assert!(written.iter().all(|byte| *byte == written[0]));
        assert_eq!(listed(to.parent().unwrap()), ["airc"]);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_command_that_may_prompt_outlasts_the_limit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("airc");
        // Answers after twice the shortened limit, as after a prompt.
        std::fs::write(
            &tool,
            "#!/bin/sh\nsleep 1\necho '{\"ok\":true,\"result\":null}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let init = ["init", "--suite", "hybrid", "--credential-store"];
        assert!(invoke(&tool, None, &init).is_ok());
        let error = invoke(&tool, None, &["service", "start"]).unwrap_err();
        assert!(error.contains("did not finish"), "{error}");
    }
}
