//! Running a child process within a time limit: the OpenSSH discovery of
//! [`crate::ssh`] and the desktop's calls of the `airc` command.

use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Pause between checks of whether the child ended.
const POLL: Duration = Duration::from_millis(20);

/// The bytes read from one pipe, shared with the thread that reads it.
type Collected = Arc<Mutex<Vec<u8>>>;

/// Reads at most `max_bytes` of `pipe` on a new thread into the returned
/// buffer, and sends on `done` once the pipe ends or fails.
fn spawn_reader(
    pipe: Option<impl Read + Send + 'static>,
    max_bytes: u64,
    done: mpsc::Sender<()>,
) -> Collected {
    let bytes = Collected::default();
    let filled = Arc::clone(&bytes);
    std::thread::spawn(move || {
        if let Some(pipe) = pipe {
            let mut pipe = pipe.take(max_bytes);
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => filled
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend_from_slice(&chunk[..read]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = done.send(());
    });
    bytes
}

/// Waits for `child`, whose standard output and error are piped, and
/// collects at most `max_bytes` of each. The pipes are read beside the
/// wait, so a full pipe cannot stall it. With a `limit`, kills the child
/// once it has passed: `None` then. A limit too long to add to the current
/// time counts as none.
///
/// A process the child started may keep the pipes open after the child
/// ended. The reading then stops at the limit, and the output is what was
/// read by then.
pub fn collect_within(
    mut child: Child,
    limit: Option<Duration>,
    max_bytes: u64,
) -> io::Result<Option<Output>> {
    let (done, finished) = mpsc::channel::<()>();
    let stdout = spawn_reader(child.stdout.take(), max_bytes, done.clone());
    let stderr = spawn_reader(child.stderr.take(), max_bytes, done);
    let deadline = limit.and_then(|limit| Instant::now().checked_add(limit));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(POLL);
    };
    // Both readers end, or the deadline passes.
    for _ in 0..2 {
        let received = match deadline {
            Some(deadline) => {
                finished.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            }
            None => finished.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        if received.is_err() {
            break;
        }
    }
    let take = |bytes: Collected| {
        std::mem::take(&mut *bytes.lock().unwrap_or_else(PoisonError::into_inner))
    };
    Ok(Some(Output {
        status,
        stdout: take(stdout),
        stderr: take(stderr),
    }))
}

/// Runs `command` without input, with its output collected, and kills it
/// after `limit` if one is given. The error is a phrase that follows the
/// program's name.
pub fn output_within(command: &mut Command, limit: Option<Duration>) -> Result<Output, String> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not be run: {error}"))?;
    collect_within(child, limit, u64::MAX)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| {
            let seconds = limit.unwrap_or_default().as_secs();
            format!("did not finish within {seconds} s")
        })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_does_not_finish_is_killed_at_the_limit() {
        let started = Instant::now();
        let mut sleep = Command::new("/bin/sleep");
        sleep.arg("30");
        assert!(output_within(&mut sleep, Some(Duration::from_millis(200))).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        let mut echo = Command::new("/bin/echo");
        echo.arg("airc 0.2.0");
        let output = output_within(&mut echo, Some(Duration::from_secs(5))).unwrap();
        assert_eq!(output.stdout, b"airc 0.2.0\n");
    }

    #[test]
    fn a_process_left_holding_the_pipes_does_not_hold_the_caller() {
        let started = Instant::now();
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "sleep 30 & echo x"]);
        let output = output_within(&mut shell, Some(Duration::from_secs(1))).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(output.status.success());
        assert_eq!(output.stdout, b"x\n");
    }
}
