//! Running a child process within a time limit: the OpenSSH discovery of
//! [`crate::ssh`] and the desktop's calls of the `airc` command.

use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Pause between checks of whether the child ended.
const POLL: Duration = Duration::from_millis(20);

/// How long the pipes are still read after the child ended, when its limit
/// has passed or is about to: the child's last output may still be in them.
const DRAIN: Duration = Duration::from_millis(100);

/// The bytes read from one pipe, shared with the thread that reads it.
/// `None` once taken: a thread still reading then discards what it reads.
type Collected = Arc<Mutex<Option<Vec<u8>>>>;

/// Reads at most `max_bytes` of `pipe` on a new thread into the returned
/// buffer, and sends on `done` once the pipe ends or fails.
fn spawn_reader(
    pipe: Option<impl Read + Send + 'static>,
    max_bytes: u64,
    done: mpsc::Sender<()>,
) -> Collected {
    let bytes = Collected::new(Mutex::new(Some(Vec::new())));
    let filled = Arc::clone(&bytes);
    std::thread::spawn(move || {
        if let Some(pipe) = pipe {
            let mut pipe = pipe.take(max_bytes);
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        // Read on after the result was taken, so that a
                        // process holding the pipe does not block on it.
                        if let Some(bytes) = filled
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .as_mut()
                        {
                            bytes.extend_from_slice(&chunk[..read]);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = done.send(());
    });
    bytes
}

/// The bytes read so far. Later reads are discarded.
fn take(bytes: &Collected) -> Vec<u8> {
    bytes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default()
}

/// Waits for `child`, whose standard output and error are piped, and
/// collects at most `max_bytes` of each. The pipes are read beside the
/// wait, so a full pipe cannot stall it. With a `limit`, kills the child
/// once it has passed: `None` then. A limit too long to add to the current
/// time counts as none.
///
/// A process the child started may keep the pipes open after the child
/// ended. The reading then stops at the limit, or 100 ms after the child
/// ended if that is later, and the output is what was read by then. Without
/// a limit it waits until the pipes close, which can be never.
pub fn collect_within(
    child: Child,
    limit: Option<Duration>,
    max_bytes: u64,
) -> io::Result<Option<Output>> {
    collect_cancellable(child, limit, max_bytes, || false)
}

/// Like [`collect_within`], also stopping and reaping the child when
/// `cancelled` returns true during the wait. Cancellation returns `None`
/// even while waiting for pipes held open after the child exits.
pub fn collect_cancellable(
    mut child: Child,
    limit: Option<Duration>,
    max_bytes: u64,
    cancelled: impl Fn() -> bool,
) -> io::Result<Option<Output>> {
    let (done, finished) = mpsc::channel::<()>();
    let stdout = spawn_reader(child.stdout.take(), max_bytes, done.clone());
    let stderr = spawn_reader(child.stderr.take(), max_bytes, done);
    wait_for_output(child, limit, cancelled, &finished, &stdout, &stderr)
}

fn wait_for_output(
    mut child: Child,
    limit: Option<Duration>,
    cancelled: impl Fn() -> bool,
    finished: &mpsc::Receiver<()>,
    stdout: &Collected,
    stderr: &Collected,
) -> io::Result<Option<Output>> {
    // Descendants can keep either pipe open. Stop retaining bytes even
    // though the readers must keep draining the pipes.
    let cancel = || {
        take(stdout);
        take(stderr);
        Ok(None)
    };
    let deadline = limit.and_then(|limit| Instant::now().checked_add(limit));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if cancelled() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = child.kill();
            let _ = child.wait();
            return cancel();
        }
        std::thread::sleep(POLL);
    };
    // Both readers end, or the deadline passes. The readers have at least
    // `DRAIN` after the child ended to read what it wrote last.
    let deadline = deadline.map(|deadline| {
        let drained = Instant::now().checked_add(DRAIN).unwrap_or(deadline);
        deadline.max(drained)
    });
    let mut readers = 2;
    while readers > 0 {
        if cancelled() {
            return cancel();
        }
        let wait = deadline.map_or(POLL, |end| {
            end.saturating_duration_since(Instant::now()).min(POLL)
        });
        if wait.is_zero() {
            break;
        }
        match finished.recv_timeout(wait) {
            Ok(()) => readers -= 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(Some(Output {
        status,
        stdout: take(stdout),
        stderr: take(stderr),
    }))
}

/// Runs `command` without input, with its output collected, and kills it
/// after `limit` if one is given. The error is a phrase that follows the
/// program's name.
///
/// Without a limit the call returns only once the pipes close. A process
/// the command started and left running with the pipes, such as a helper
/// of a credential store, then holds it for as long as that process runs,
/// possibly forever. That is the cost of not killing a command that waits
/// on a credential prompt.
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

    #[test]
    fn cancellation_interrupts_the_pipe_wait_after_child_exit() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 3 &"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(child.wait().unwrap().success());

        let started = Instant::now();
        let output = collect_cancellable(child, None, u64::MAX, || {
            started.elapsed() >= Duration::from_millis(100)
        })
        .unwrap();
        assert!(output.is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn output_of_a_child_that_ended_after_the_limit_is_read_in_full() {
        // The output fits in the pipe, so the child ends before it is read.
        let child = Command::new("/bin/sh")
            .args(["-c", "head -c 60000 /dev/zero"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let output = collect_within(child, Some(Duration::ZERO), u64::MAX)
            .unwrap()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 60000);
    }

    /// A pipe that yields a byte every millisecond until `stop` is set.
    struct Endless {
        stop: Arc<std::sync::atomic::AtomicBool>,
        reads: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            use std::sync::atomic::Ordering;
            if self.stop.load(Ordering::SeqCst) {
                return Ok(0);
            }
            std::thread::sleep(Duration::from_millis(1));
            self.reads.fetch_add(1, Ordering::SeqCst);
            buf[0] = b'y';
            Ok(1)
        }
    }

    #[test]
    fn a_reader_left_running_discards_what_it_reads_after_the_result_is_taken() {
        use std::sync::atomic::Ordering;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (done, finished) = mpsc::channel();
        let pipe = Endless {
            stop: Arc::clone(&stop),
            reads: Arc::clone(&reads),
        };
        let bytes = spawn_reader(Some(pipe), u64::MAX, done);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!take(&bytes).is_empty());
        let before = reads.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        assert!(reads.load(Ordering::SeqCst) > before, "the reader reads on");
        assert!(bytes.lock().unwrap().is_none(), "and keeps nothing");
        stop.store(true, Ordering::SeqCst);
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn cancellation_discards_both_buffers_while_the_readers_drain() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        for exited in [true, false] {
            let mut child = Command::new("/bin/sleep")
                .arg(if exited { "0" } else { "30" })
                .spawn()
                .unwrap();
            if exited {
                assert!(child.wait().unwrap().success());
            }
            let stop = Arc::new(AtomicBool::new(false));
            let reads = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
            let (done, finished) = mpsc::channel();
            let buffers = reads.each_ref().map(|reads| {
                let pipe = Endless {
                    stop: Arc::clone(&stop),
                    reads: Arc::clone(reads),
                };
                spawn_reader(Some(pipe), u64::MAX, done.clone())
            });
            let output = wait_for_output(
                child,
                Some(Duration::from_secs(5)),
                || reads.iter().all(|count| count.load(Ordering::SeqCst) >= 2),
                &finished,
                &buffers[0],
                &buffers[1],
            )
            .unwrap();
            let before = reads.each_ref().map(|count| count.load(Ordering::SeqCst));
            let started = Instant::now();
            while (0..2).any(|i| reads[i].load(Ordering::SeqCst) <= before[i])
                && started.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            stop.store(true, Ordering::SeqCst);
            for _ in 0..2 {
                finished.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            assert!(output.is_none());
            for i in 0..2 {
                assert!(
                    reads[i].load(Ordering::SeqCst) > before[i],
                    "reader stopped"
                );
                assert!(
                    buffers[i].lock().unwrap().is_none(),
                    "retained pipe {i}, exited={exited}"
                );
            }
        }
    }
}
