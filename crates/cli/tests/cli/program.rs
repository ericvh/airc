//! A daemon follows its program file (ADR 0032). The daemon runs from a
//! copy of the built binary in a temporary directory; a wrapper script that
//! reports a higher version and runs the built binary replaces the copy by
//! rename. Test builds take the check interval from
//! `AIRC_TEST_PROGRAM_CHECK_MS`.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::common::{Party, WAIT, text};

const INTERVAL_MS: &str = "100";

/// Test builds only: a release build checks every 10 s.
fn test_build() -> bool {
    if !cfg!(debug_assertions) {
        eprintln!("skipped: the check interval is fixed in release builds");
    }
    cfg!(debug_assertions)
}

/// A directory holding the program file `airc`, a copy of the built binary.
struct Program {
    directory: tempfile::TempDir,
}

impl Program {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        fs::copy(
            assert_cmd::cargo::cargo_bin("airc"),
            directory.path().join("airc"),
        )
        .unwrap();
        Self { directory }
    }

    fn path(&self) -> PathBuf {
        self.directory.path().canonicalize().unwrap().join("airc")
    }

    /// Replaces the program file by rename with a script that reports
    /// `version` and runs the built binary for everything else.
    fn replace(&self, version: &str) {
        let staged = self.directory.path().join("airc.new");
        let built = assert_cmd::cargo::cargo_bin("airc");
        fs::write(
            &staged,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'airc {version}'; exit 0; fi\nexec {} \"$@\"\n",
                quoted(built.to_str().unwrap())
            ),
        )
        .unwrap();
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(&staged, self.path()).unwrap();
    }
}

/// `text` as one word of a POSIX shell command.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn until(what: &str, party: &Party, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "{what}: {}", party.daemon_log());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_foreground_daemon_reports_that_a_restart_is_needed() {
    if !test_build() {
        return;
    }
    let program = Program::new();
    let mut party = Party::new("program-foreground");
    party.start_daemon_with(
        &program.path(),
        &["--no-relay", "--loopback"],
        &[("AIRC_TEST_PROGRAM_CHECK_MS", INTERVAL_MS)],
    );
    assert!(party.json(&["daemon", "status"])["restart_needed"].is_null());
    let before = party.json(&["daemon", "changes"])["generation"].clone();
    program.replace("99.0.0");
    let status = party.until(&["daemon", "status"], |status| {
        !status["restart_needed"].is_null()
    });
    assert_eq!(
        status["restart_needed"],
        json!({"version": "99.0.0", "program": program.path().to_str().unwrap()})
    );
    assert_ne!(party.json(&["daemon", "changes"])["generation"], before);
    let (stdout, _, exit) = party.plain(&["daemon", "status"], None);
    assert_eq!(exit, 0);
    assert!(
        stdout.contains(&format!(
            "\nRestart:   needed to run 99.0.0 from {}\n",
            program.path().display()
        )),
        "{stdout}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(party.daemon_running());
    let log = party.daemon_log();
    assert_eq!(
        log.matches("the program file was replaced; restart the daemon to run it")
            .count(),
        1,
        "{log}"
    );
    party.stop();
}

#[test]
fn an_earlier_version_is_refused_once() {
    if !test_build() {
        return;
    }
    let program = Program::new();
    let mut party = Party::new("program-earlier");
    party.start_daemon_with(
        &program.path(),
        &["--no-relay", "--loopback"],
        &[("AIRC_TEST_PROGRAM_CHECK_MS", INTERVAL_MS)],
    );
    program.replace("0.0.1");
    until("the refusal is logged", &party, || {
        party
            .daemon_log()
            .contains("the replaced program file is not used")
    });
    std::thread::sleep(Duration::from_millis(500));
    let log = party.daemon_log();
    assert_eq!(
        log.matches("the replaced program file is not used").count(),
        1,
        "{log}"
    );
    assert!(log.contains("earlier than the running"), "{log}");
    assert!(party.json(&["daemon", "status"])["restart_needed"].is_null());
    party.stop();
}

/// A request line on a connection of its own, whose answer is read later.
fn send(socket: &Path, request: &Value) -> UnixStream {
    let mut stream = UnixStream::connect(socket).unwrap();
    let mut line = serde_json::to_vec(request).unwrap();
    line.push(b'\n');
    stream.write_all(&line).unwrap();
    stream
}

/// A daemon run as if launchd started it as the service of its state
/// directory, with an `attachment_get` request in progress whose 1 MiB
/// attachment (2 MiB of hexadecimal in the answer) fills the socket
/// buffers until the client reads it, and a pending `changes` wait. Its
/// program file has been replaced and the restart has begun.
#[cfg(target_os = "macos")]
struct Restarting {
    party: Party,
    _program: Program,
    answer: UnixStream,
    waiting: UnixStream,
}

#[cfg(target_os = "macos")]
impl Restarting {
    fn new(name: &str, drain_ms: &str) -> Self {
        let program = Program::new();
        let mut party = Party::new(name);
        // launchd names the job in XPC_SERVICE_NAME; the label is the one
        // 'airc service' gives this state directory.
        let label = text(&party.json(&["service", "info"]), "label");
        party.start_daemon_with(
            &program.path(),
            &["--no-relay", "--loopback"],
            &[
                ("AIRC_TEST_PROGRAM_CHECK_MS", INTERVAL_MS),
                ("AIRC_TEST_PROGRAM_DRAIN_MS", drain_ms),
                ("XPC_SERVICE_NAME", &label),
            ],
        );
        let channel = text(&party.json(&["channel", "create", "work"]), "channel");
        let bytes: Vec<u8> = (0..1_048_576).map(|index| (index % 251) as u8).collect();
        let file = party.dir.join("large.bin");
        fs::write(&file, &bytes).unwrap();
        let message = text(
            &party.json(&["message", "attach", &channel, file.to_str().unwrap()]),
            "id",
        );
        let read = party.json(&["message", "read", &channel, "--after", "0"]);
        let item = read["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == message.as_str())
            .unwrap()
            .clone();
        let blob = text(&item["attachments"][0], "blob");
        let answer = send(
            &party.dir.join("daemon.sock"),
            &json!({"op": "attachment_get", "channel": channel, "message": message, "blob": blob, "wait_ms": 0}),
        );
        let generation = party.json(&["daemon", "changes"])["generation"].clone();
        let waiting = send(
            &party.dir.join("daemon.sock"),
            &json!({"op": "changes", "after": generation, "wait_ms": 60_000}),
        );
        std::thread::sleep(Duration::from_millis(300));
        program.replace("99.0.0");
        until("the restart is logged", &party, || {
            party
                .daemon_log()
                .contains("the program file was replaced; the service daemon restarts")
        });
        Self {
            party,
            _program: program,
            answer,
            waiting,
        }
    }

    /// Asserts that the pending wait ended without an answer and that the
    /// daemon logged its restart.
    fn ended(mut self) {
        let mut rest = String::new();
        assert_eq!(
            std::io::Read::read_to_string(&mut self.waiting, &mut rest).unwrap(),
            0
        );
        assert!(
            self.party
                .daemon_log()
                .contains("airc: daemon restarting to run 99.0.0 from"),
            "{}",
            self.party.daemon_log()
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_service_daemon_exits_for_launchd_after_its_requests() {
    if !test_build() {
        return;
    }
    // A limit far above the test's patience: only the end of the request
    // lets the daemon exit in time.
    let mut restarting = Restarting::new("program-service", "30000");
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        restarting.party.daemon_running(),
        "{}",
        restarting.party.daemon_log()
    );
    assert_eq!(
        restarting.party.error(&["daemon", "status"]),
        ("daemon_not_running".to_owned(), 3)
    );
    let mut answer = String::new();
    BufReader::new(&restarting.answer)
        .read_line(&mut answer)
        .unwrap();
    let read = Instant::now();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["ok"], true, "{}", restarting.party.daemon_log());
    let status = restarting.party.daemon_exit();
    assert!(
        read.elapsed() < Duration::from_secs(2),
        "exited {:?} after the answer was read",
        read.elapsed()
    );
    assert_eq!(status.code(), Some(75), "{}", restarting.party.daemon_log());
    restarting.ended();
}

#[cfg(target_os = "macos")]
#[test]
fn a_service_daemon_exits_at_the_limit_when_a_request_does_not_finish() {
    if !test_build() {
        return;
    }
    let mut restarting = Restarting::new("program-limit", "1000");
    let logged = Instant::now();
    // The answer is never read.
    let status = restarting.party.daemon_exit();
    let waited = logged.elapsed();
    assert!(
        waited >= Duration::from_millis(700) && waited < Duration::from_secs(10),
        "exited {waited:?} after the restart began"
    );
    assert_eq!(status.code(), Some(75), "{}", restarting.party.daemon_log());
    assert!(
        restarting
            .party
            .daemon_log()
            .contains("requests still in progress end with the daemon"),
        "{}",
        restarting.party.daemon_log()
    );
    restarting.ended();
}
