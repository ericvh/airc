//! Run test subprocesses without blocking on a full pipe or inherited handles.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout};
use tokio::runtime::Runtime;
use tokio::time::{error::Elapsed, timeout, timeout_at};

use super::WAIT;

pub(super) fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    })
}

/// Starts an owned test process using the command's configured streams.
pub fn spawn_child(command: Command) -> io::Result<Child> {
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    runtime().block_on(async { command.spawn() })
}

pub(super) fn kill_child(child: &mut Child) {
    let _ = child.start_kill();
    let _ = runtime().block_on(async { timeout(WAIT, child.wait()).await });
}

/// Waits for exit and reaps the child on failure.
pub fn wait_for_child(child: &mut Child, limit: Duration) -> io::Result<ExitStatus> {
    let waited = runtime().block_on(async { timeout(limit, child.wait()).await });
    if !matches!(&waited, Ok(Ok(_))) {
        kill_child(child);
    }
    waited.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, format!("exceeded {limit:?}")))?
}

/// A subprocess that speaks a line protocol over standard output and optional input.
pub struct LineProcess {
    child: Child,
    stdout: Lines<BufReader<ChildStdout>>,
    stderr: tempfile::NamedTempFile,
}

impl LineProcess {
    /// Starts the command with captured diagnostics. The caller chooses its stdin.
    pub fn spawn(mut command: Command) -> Self {
        let stderr = tempfile::NamedTempFile::new().unwrap();
        command
            .stdout(Stdio::piped())
            .stderr(stderr.reopen().unwrap());
        let mut child = spawn_child(command).unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            child,
            stdout,
            stderr,
        }
    }

    /// Reads one line within the caller's overall deadline.
    pub fn read_before(&mut self, deadline: Instant) -> io::Result<String> {
        if Instant::now() >= deadline {
            return Err(self.error(io::ErrorKind::TimedOut, "reading stdout timed out"));
        }
        let result = runtime()
            .block_on(async { timeout_at(deadline.into(), self.stdout.next_line()).await });
        self.checked("reading stdout", result)?
            .ok_or_else(|| self.error(io::ErrorKind::UnexpectedEof, "subprocess closed stdout"))
    }

    /// Writes input within the caller's deadline, including when the pipe is full.
    pub fn write_before(&mut self, bytes: &[u8], deadline: Instant) -> io::Result<()> {
        let result = runtime().block_on(async {
            let stdin = self.child.stdin.as_mut().expect("subprocess stdin is open");
            timeout_at(deadline.into(), stdin.write_all(bytes)).await
        });
        self.checked("writing stdin", result)
    }

    /// Waits for exit, sending EOF on any open stdin.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        wait_for_child(&mut self.child, WAIT)
            .map_err(|error| self.error(error.kind(), &format!("waiting for exit: {error}")))
    }

    /// Returns diagnostics written so far.
    pub fn stderr(&self) -> io::Result<String> {
        let bytes = self.stderr.reopen().and_then(read_output)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    #[cfg(unix)]
    pub fn id(&self) -> u32 {
        self.child.id().expect("subprocess is running")
    }

    #[cfg(not(unix))]
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.start_kill()?;
        self.wait().map(|_| ())
    }

    fn checked<T>(&self, action: &str, result: Result<io::Result<T>, Elapsed>) -> io::Result<T> {
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(self.error(error.kind(), &format!("{action}: {error}"))),
            Err(_) => Err(self.error(io::ErrorKind::TimedOut, &format!("{action} timed out"))),
        }
    }

    fn error(&self, kind: io::ErrorKind, message: &str) -> io::Error {
        let stderr = self.stderr().unwrap_or_default();
        io::Error::new(kind, format!("{message}\n{stderr}"))
    }
}

impl Drop for LineProcess {
    fn drop(&mut self) {
        kill_child(&mut self.child);
    }
}

/// Runs a short-lived command with the fixture's usual deadline.
pub fn command_output(command: Command, input: Option<&[u8]>) -> io::Result<Output> {
    command_output_within(command, input, WAIT)
}

/// Captures output and kills and reaps the child on timeout.
pub fn command_output_within(
    mut command: Command,
    input: Option<&[u8]>,
    limit: Duration,
) -> io::Result<Output> {
    // Files let us wait for the child without any thread blocked on pipe I/O.
    let stdin = match input {
        Some(input) => {
            let mut file = tempfile::tempfile()?;
            file.write_all(input)?;
            file.rewind()?;
            Stdio::from(file)
        }
        None => Stdio::null(),
    };
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .stdin(stdin)
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    let description = format!("{command:?}");
    let mut child = spawn_child(command)?;
    let status = wait_for_child(&mut child, limit)
        .map_err(|error| io::Error::new(error.kind(), format!("{description}: {error}")))?;

    Ok(Output {
        status,
        stdout: read_output(stdout)?,
        stderr: read_output(stderr)?,
    })
}

fn read_output(mut file: File) -> io::Result<Vec<u8>> {
    let length = file.metadata()?.len();
    file.rewind()?;
    let mut output = Vec::new();
    file.take(length).read_to_end(&mut output)?;
    Ok(output)
}
