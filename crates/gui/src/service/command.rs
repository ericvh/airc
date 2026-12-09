//! Locates, installs, and invokes the CLI used by the daemon window.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use airc_state::Paths;

use super::{Failure, Job, Keys, SERVICE, Suite};

/// File name of the command.
const NAME: &str = if cfg!(windows) { "airc.exe" } else { "airc" };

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
    let first =
        bundled().and_then(|bundled| installed().filter(|installed| same(&bundled, installed)));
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

/// Whether two files hold the same bytes.
fn same(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| path.metadata().map(|data| data.len()).ok();
    length(a).is_some() && length(a) == length(b) && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// Copies `from` to `to` unless `to` already holds the same bytes. The copy
/// replaces `to` in one rename and carries no extended attribute, so that a
/// download's quarantine does not follow it.
fn install(from: &Path, to: &Path) -> std::io::Result<()> {
    if same(from, to) {
        return Ok(());
    }
    let bytes = std::fs::read(from)?;
    let dir = to.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!(".{NAME}.{}", std::process::id()));
    let written = std::fs::write(&partial, bytes)
        .and_then(|()| executable(&partial))
        .and_then(|()| std::fs::rename(&partial, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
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
    match install(&from, &to) {
        Ok(()) => Ok(to),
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
    let mut command = Command::new(tool);
    command.args(["--json", "--no-input"]);
    if let Some(dir) = state {
        command.arg("--state-dir").arg(dir);
    }
    let output = command
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{} could not be run: {error}", tool.display()))?;
    answer(&output.stdout).unwrap_or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(stderr.lines().last().map_or_else(
            || format!("airc ended with {}", output.status),
            str::to_owned,
        ))
    })
}

/// The result or the error message of the command's JSON answer.
fn answer(stdout: &[u8]) -> Option<Result<serde_json::Value, String>> {
    let mut answer: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    Some(if answer["ok"] == true {
        Ok(answer["result"].take())
    } else {
        Err(answer["error"]["message"].as_str()?.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::{answer, install};
    use crate::service::Service;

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
            answer(failed).unwrap().unwrap_err(),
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
        // Nothing but the command is left in its directory.
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
        assert!(install(&dir.path().join("absent"), &to).is_err());
    }
}
