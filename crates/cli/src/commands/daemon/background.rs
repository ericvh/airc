//! Re-exec before starting Tokio. Only the launching process formats CLI output.

use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use super::{CommandOutput, Failure, Output, api, failure, json};

const CHILD: &str = "AIRC_INTERNAL_DAEMON_CHILD";
type Reply = Result<(), (u8, api::Error)>;

pub(super) fn run(
    start: impl FnOnce(&dyn Fn()) -> Result<CommandOutput, Failure>,
) -> Result<CommandOutput, Failure> {
    if std::env::var_os(CHILD).is_none() {
        return launch().map_err(io_failure)?;
    }

    // The child's stdout is a private socket, never the caller's terminal.
    let ready = Cell::new(false);
    let result = rustix::process::setsid()
        .map_err(|err| failure("daemon_failed", err.to_string()))
        .and_then(|_| {
            start(&|| {
                reply(Ok(()));
                ready.set(true);
            })
        });
    match result {
        Err(err) => {
            if !ready.get() {
                reply(Err((err.exit, err.error)));
            }
            Ok(CommandOutput::Streamed(ExitCode::from(err.exit)))
        }
        Ok(CommandOutput::Buffered(_)) => Ok(CommandOutput::Streamed(ExitCode::SUCCESS)),
        other => other,
    }
}

fn reply(result: Reply) {
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &result).is_err()
        || out.write_all(b"\n").and_then(|()| out.flush()).is_err()
    {
        // The launcher is gone. Do not leave an unreported daemon behind.
        std::process::exit(1);
    }
}

fn io_failure(err: io::Error) -> Failure {
    failure("daemon_failed", format!("daemon startup: {err}"))
}

fn launch() -> io::Result<Result<CommandOutput, Failure>> {
    let (parent, child) = UnixStream::pair()?;
    parent.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut process = Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .env(CHILD, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(child)))
        .stderr(Stdio::null())
        .spawn()?;
    let mut line = String::new();
    let response = BufReader::new(parent)
        .read_line(&mut line)
        .and_then(|_| serde_json::from_str::<Reply>(&line).map_err(io::Error::other));
    match response {
        Ok(Ok(())) => Ok(Ok(CommandOutput::Buffered(Output {
            plain: None,
            value: json!({}),
            text: "Daemon started".to_owned(),
        }))),
        Ok(Err((exit, error))) => {
            process.wait()?;
            Ok(Err(Failure { exit, error }))
        }
        Err(err) => {
            let _ = process.kill();
            process.wait()?;
            if matches!(
                err.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no readiness after 30 seconds",
                ));
            }
            Err(err)
        }
    }
}
