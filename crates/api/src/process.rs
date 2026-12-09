//! Running a child process within a time limit: the OpenSSH discovery of
//! [`crate::ssh`] and the desktop's calls of the `airc` command.

use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Pause between checks of whether the child ended.
const POLL: Duration = Duration::from_millis(20);

/// Waits for `child`, whose standard output and error are piped, and
/// collects at most `max_bytes` of each. The pipes are read beside the
/// wait, so a full pipe cannot stall it. Kills the child once `limit` has
/// passed: `None` then.
pub fn collect_within(
    mut child: Child,
    limit: Duration,
    max_bytes: u64,
) -> io::Result<Option<Output>> {
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(max_bytes).read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(POLL);
    };
    Ok(Some(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    }))
}

/// Runs `command` without input, with its output collected, and kills it
/// after `limit`. The error is a phrase that follows the program's name.
pub fn output_within(command: &mut Command, limit: Duration) -> Result<Output, String> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not be run: {error}"))?;
    collect_within(child, limit, u64::MAX)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("did not finish within {} s", limit.as_secs()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_does_not_finish_is_killed_at_the_limit() {
        let started = Instant::now();
        let mut sleep = Command::new("/bin/sleep");
        sleep.arg("30");
        assert!(output_within(&mut sleep, Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        let mut echo = Command::new("/bin/echo");
        echo.arg("airc 0.2.0");
        let output = output_within(&mut echo, Duration::from_secs(5)).unwrap();
        assert_eq!(output.stdout, b"airc 0.2.0\n");
    }
}
