//! Parties whose daemons run as processes on the loopback interface
//! without a relay.
#![allow(dead_code, missing_docs)]

use std::cell::RefCell;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use airc_api::{
    api::{self, Request},
    client,
};
use airc_crypto::{SuiteId, suites::Classic};
use airc_daemon::state::Keys;
use airc_state::Paths;
use assert_cmd::assert::OutputAssertExt;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::process::Child;

pub mod process;
pub use process::command_output;

pub const WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// Pause between the attempts of [`eventually`].
const RETRY: Duration = Duration::from_millis(50);

/// Polls `done` until it holds. Fails after [`WAIT`] with `what` and
/// `report()`, which can describe the last attempt.
/// Whether a message object is a chat message: API version 2 leaves the
/// kind of one out.
pub fn is_chat(message: &Value) -> bool {
    message.get("kind").is_none_or(|kind| kind == "chat")
}

pub fn eventually(what: &str, mut done: impl FnMut() -> bool, report: impl Fn() -> String) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "{what}: {}", report());
        std::thread::sleep(RETRY);
    }
}

/// The `peer list` entry of `endpoint` at `party` once `done` accepts it.
pub fn peer_entry(party: &Party, endpoint: &str, done: impl Fn(&Value) -> bool) -> Value {
    let list = party.until(&["peer", "list"], |value| {
        value["peers"].as_array().is_some_and(|peers| {
            peers
                .iter()
                .any(|peer| peer["peer"] == endpoint && done(peer))
        })
    });
    items(&list, "peers")
        .into_iter()
        .find(|peer| peer["peer"] == endpoint)
        .unwrap()
}

/// Whether this is a build with debug assertions, which reads the test
/// variables `AIRC_TEST_*`. A release build ignores them, so a test that
/// needs one prints `skipped: {why}` and returns.
pub fn test_build(why: &str) -> bool {
    if !cfg!(debug_assertions) {
        eprintln!("skipped: {why}");
    }
    cfg!(debug_assertions)
}

/// The answer of a command run with `--json`, and its exit status. Stdout
/// must hold one JSON object on one line and stderr must be empty.
pub fn parse_answer(output: &Output) -> (Value, i32) {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "one JSON object: {output:?}");
    assert!(
        output.stderr.is_empty(),
        "stderr is empty in JSON mode: {output:?}"
    );
    (
        serde_json::from_str(stdout).unwrap(),
        output.status.code().unwrap(),
    )
}

/// The result in `answer`, which must report success with exit status 0.
/// `context` names the command in a failure.
pub fn succeeded((value, exit): (Value, i32), context: impl std::fmt::Debug) -> Value {
    assert_eq!(
        (exit, &value["ok"]),
        (0, &Value::Bool(true)),
        "{context:?}: {value}"
    );
    value["result"].clone()
}

/// Creates a temporary root with room for a local API socket under `state_subdir`.
pub fn daemon_tempdir(prefix: &str, state_subdir: &str) -> tempfile::TempDir {
    daemon_tempdir_in(&std::env::temp_dir(), prefix, state_subdir)
}

/// Creates a daemon fixture directory using an explicit temporary root.
pub fn daemon_tempdir_in(root: &Path, prefix: &str, state_subdir: &str) -> tempfile::TempDir {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    let temporary = builder.tempdir_in(root).unwrap();
    #[cfg(unix)]
    {
        let root = temporary.path().canonicalize().unwrap();
        let socket = Paths::at(root.join(state_subdir)).socket();
        if std::os::unix::net::SocketAddr::from_pathname(socket).is_err() {
            return builder.tempdir_in("/tmp").unwrap();
        }
    }
    #[cfg(not(unix))]
    let _ = state_subdir;
    temporary
}

/// A state directory and, while running, its daemon.
pub struct Party {
    pub dir: PathBuf,
    daemon: Option<Child>,
    /// The build of the daemon last started, whose client sends this
    /// party's commands: an older daemon may refuse a newer client.
    build: Option<PathBuf>,
    /// Removes the directory when the party is dropped.
    temporary: tempfile::TempDir,
}

impl Party {
    pub fn new(name: &str) -> Self {
        Self::new_with_suite(name, Classic::ID)
    }

    pub fn new_with_suite(name: &str, suite: SuiteId) -> Self {
        let party = Self::uninitialized(name);
        Keys::create_with_suite(&Paths::at(&party.dir), suite, None).unwrap();
        party
    }

    /// An empty directory fixture for tests of the CLI's initialization.
    pub fn uninitialized(name: &str) -> Self {
        let temporary = daemon_tempdir(&format!("airc-{name}-"), "state");
        let dir = temporary.path().join("state");
        Self::at(temporary, dir)
    }

    /// Owns temporary storage for a daemon that uses an explicit state path.
    pub fn at(temporary: tempfile::TempDir, dir: PathBuf) -> Self {
        Self {
            dir,
            daemon: None,
            build: None,
            temporary,
        }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let current = assert_cmd::cargo::cargo_bin("airc");
        self.command_using(self.build.as_deref().unwrap_or(&current), args)
    }

    fn command_using(&self, executable: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(executable);
        command
            .env_remove("AIRC_PASSPHRASE_FILE")
            .arg("--state-dir")
            .arg(&self.dir)
            .args(args);
        command
    }

    pub fn run(&self, args: &[&str]) -> Output {
        command_output(self.command(args), None).unwrap()
    }

    /// Runs with `--json` and returns the parsed stdout and the exit status.
    pub fn raw(&self, args: &[&str]) -> (Value, i32) {
        let mut all = vec!["--json"];
        all.extend(args);
        parse_answer(&self.run(&all))
    }

    /// The result of a command that must succeed.
    pub fn json(&self, args: &[&str]) -> Value {
        succeeded(self.raw(args), args)
    }

    /// The error of a command that must fail.
    pub fn error(&self, args: &[&str]) -> (String, i32) {
        let (value, exit) = self.raw(args);
        assert_eq!(value["ok"], false, "{args:?}: {value}");
        assert!(value["error"]["message"].is_string() && value["error"]["retryable"].is_boolean());
        (value["error"]["code"].as_str().unwrap().to_owned(), exit)
    }

    pub fn start(&mut self) {
        self.start_with(&[]);
    }

    pub fn start_with(&mut self, options: &[&str]) {
        let mut args = vec!["--no-relay", "--loopback"];
        args.extend_from_slice(options);
        self.start_daemon(&args);
    }

    /// Starts the real executable with exactly the given daemon options.
    pub fn start_daemon(&mut self, options: &[&str]) {
        self.start_daemon_using(&assert_cmd::cargo::cargo_bin("airc"), options);
    }

    /// Starts a supplied daemon build while retaining this party's state directory.
    pub fn start_daemon_using(&mut self, executable: &Path, options: &[&str]) {
        self.start_daemon_with(executable, options, &[]);
    }

    /// As [`Self::start_daemon_using`], with the environment variables in
    /// `environment` added.
    pub fn start_daemon_with(
        &mut self,
        executable: &Path,
        options: &[&str],
        environment: &[(&str, &str)],
    ) {
        let mut args = vec!["daemon", "run"];
        args.extend_from_slice(options);
        let mut command = self.command_using(executable, &args);
        command.envs(environment.iter().copied());
        self.start_daemon_command(command);
        self.build = Some(executable.to_owned());
    }

    /// Starts a fixture process that serves this party's local daemon API.
    pub fn start_daemon_command(&mut self, mut command: Command) {
        assert!(self.daemon.is_none(), "fixture daemon already started");
        let log = File::create(self.daemon_log_path()).unwrap();
        // Discovery uses the platform home even with --state-dir. Keep
        // registrations inside the fixture, including for older binaries
        // and crash tests which never run the daemon's destructors.
        let home = self.temporary.path().join("daemon-home");
        fs::create_dir_all(&home).unwrap();
        command
            .env("HOME", &home)
            .env("XDG_STATE_HOME", &home)
            .env("APPDATA", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        self.daemon = Some(process::spawn_child(command).unwrap());
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.daemon.as_mut().unwrap().try_wait().unwrap() {
                panic!(
                    "daemon exited during startup ({status}): {}",
                    self.daemon_log()
                );
            }
            if self
                .daemon_log()
                .lines()
                .any(|line| line.starts_with("airc: daemon running for "))
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "daemon did not start: {}",
                self.daemon_log()
            );
            std::thread::sleep(POLL);
        }
    }

    /// Kill the fixture process without requesting a graceful shutdown.
    pub fn crash(&mut self) {
        let mut daemon = self.daemon.take().expect("a daemon was started");
        daemon.start_kill().unwrap();
        assert!(
            !process::wait_for_child(&mut daemon, WAIT)
                .unwrap()
                .success()
        );
    }

    /// Restart the loopback daemon with the same state directory.
    pub fn restart(&mut self) {
        self.stop();
        self.start();
    }

    pub fn stop(&mut self) {
        self.json(&["daemon", "stop"]);
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.daemon.as_mut().unwrap().try_wait().unwrap() {
                self.daemon.take();
                assert!(
                    status.success(),
                    "daemon exited with {status}: {}",
                    self.daemon_log()
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "daemon did not stop: {}",
                self.daemon_log()
            );
            std::thread::sleep(POLL);
        }
        let locator = if cfg!(windows) {
            "daemon.pipe"
        } else {
            "daemon.sock"
        };
        assert!(!self.dir.join(locator).exists());
    }

    /// Whether the daemon started by this party still runs.
    pub fn daemon_running(&mut self) -> bool {
        self.daemon
            .as_mut()
            .is_some_and(|daemon| daemon.try_wait().unwrap().is_none())
    }

    /// Waits for the daemon to exit by itself and returns its status.
    pub fn daemon_exit(&mut self) -> std::process::ExitStatus {
        let mut daemon = self.daemon.take().expect("a daemon was started");
        process::wait_for_child(&mut daemon, WAIT).unwrap()
    }

    fn daemon_log_path(&self) -> PathBuf {
        self.temporary.path().join("daemon.stderr")
    }

    /// What the daemon wrote to stderr so far.
    pub fn daemon_log(&self) -> String {
        fs::read_to_string(self.daemon_log_path()).unwrap_or_default()
    }

    fn call_before(&self, request: &Request, deadline: Instant) -> Result<Value, client::Error> {
        let paths = Paths::at(&self.dir);
        process::runtime()
            .block_on(async {
                tokio::time::timeout_at(deadline.into(), client::call(&paths, request)).await
            })
            .unwrap_or_else(|_| panic!("timed out waiting for local request {request:?}"))
    }

    /// The result or error of one local API request.
    pub fn call_result(&self, request: &Request) -> Result<Value, client::Error> {
        self.call_before(request, Instant::now() + WAIT)
    }

    pub fn call<T: DeserializeOwned>(&self, request: &Request) -> T {
        let value = self.call_before(request, Instant::now() + WAIT).unwrap();
        serde_json::from_value(value).unwrap()
    }

    /// Waits on the local API during setup, without spawning a CLI process for each probe.
    pub fn until_rpc(&self, request: &Request, ready: impl Fn(&Value) -> bool) {
        let last = RefCell::new(None);
        eventually(
            &format!("waiting for {request:?}"),
            || {
                // Each call has its own deadline, so a condition that never
                // holds fails here with the last answer, not as a stalled
                // request.
                let value = self.call_before(request, Instant::now() + WAIT);
                let ready = value.as_ref().is_ok_and(&ready);
                *last.borrow_mut() = Some(value);
                ready
            },
            || format!("{:?}", last.borrow()),
        );
    }

    /// Texts of the chat entries of a channel, read from the start.
    pub fn chats(&self, channel: &str) -> Vec<String> {
        let read = self.json(&[
            "message", "read", channel, "--after", "0", "--limit", "1000",
        ]);
        read["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| is_chat(item))
            .map(|item| item["text"].as_str().unwrap().to_owned())
            .collect()
    }

    pub fn sees(&self, channel: &str, expected: &[&str]) {
        let request = Request::MessageRead(api::op::MessageRead {
            include_ignored: false,
            channel: channel.to_owned(),
            sub: None,
            after: Some(0),
            limit: Some(1000),
            wait_ms: 0,
            ack: false,
            max_bytes: None,
        });
        self.until_rpc(&request, |value| {
            value["items"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .filter(|item| is_chat(item))
                    .filter_map(|item| item["text"].as_str())
                    .eq(expected.iter().copied())
            })
        });
        assert_eq!(self.chats(channel), expected);
    }
}

impl Drop for Party {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            process::kill_child(&mut daemon);
        }
    }
}

impl Party {
    /// Runs without `--json` and returns stdout, stderr, and the exit
    /// status.
    pub fn plain(&self, args: &[&str], stdin: Option<&str>) -> (String, String, i32) {
        let output = self.assert(args, stdin).get_output().clone();
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
            output.status.code().unwrap(),
        )
    }

    /// Runs the command, with `stdin` if given, for assertions on its
    /// output and exit status.
    pub fn assert(&self, args: &[&str], stdin: Option<&str>) -> assert_cmd::assert::Assert {
        let command = self.command(args);
        let description = format!("{command:?}");
        command_output(command, stdin.map(str::as_bytes))
            .unwrap()
            .assert()
            .append_context("command", description)
    }

    /// Polls a command until `done` accepts its result.
    pub fn until(&self, args: &[&str], done: impl Fn(&Value) -> bool) -> Value {
        let last = RefCell::new(Value::Null);
        eventually(
            &format!("{args:?}"),
            || {
                let (value, exit) = self.raw(args);
                if exit == 0 {
                    assert_eq!(value["ok"], true, "{args:?}: {value}");
                }
                let ready = exit == 0 && done(&value["result"]);
                *last.borrow_mut() = value;
                ready
            },
            || format!("last {}", last.borrow()),
        );
        last.into_inner()["result"].take()
    }
}

pub fn items(value: &Value, field: &str) -> Vec<Value> {
    value[field].as_array().unwrap().clone()
}

pub fn text(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap().to_owned()
}

/// Two parties in one channel: the creator and a writer admitted with full
/// history.
pub fn pair(names: (&str, &str)) -> (Party, Party, String) {
    let mut alice = Party::new(names.0);
    let mut bob = Party::new(names.1);
    alice.start();
    bob.start();
    let channel: api::Channel = alice.call(&Request::ChannelCreate(api::op::ChannelCreate {
        name: "work".to_owned(),
        observers: Vec::new(),
        max_hops: None,
        sub_ttl_ms: None,
        max_subs: None,
        idem: None,
    }));
    let channel = channel.channel;
    invite_writer(&alice, &bob, &channel);
    (alice, bob, channel)
}

pub fn invite_writer(owner: &Party, guest: &Party, channel: &str) {
    let invite: api::Invite = owner.call(&Request::ChannelInvite(api::op::ChannelInvite {
        channel: channel.to_owned(),
        role: api::Role::Writer,
        history: api::History::Full,
        ttl_ms: 86_400_000,
        uses: 1,
        name: true,
    }));
    let _: Value = guest.call(&Request::ChannelJoin(api::op::ChannelJoin {
        channel: invite.invite,
    }));
    guest.until_rpc(&Request::ChannelList, |r| {
        r["channels"].as_array().is_some_and(|channels| {
            channels
                .iter()
                .any(|row| row["channel"] == channel && row["member"] == true)
        })
    });
}

/// Approve a deletion offline, restart the specified daemon and return the selected proof digest.
pub fn delete_group_using(
    owner: &mut Party,
    group: &str,
    owner_build: &Path,
    options: &[&str],
) -> String {
    let proof = approve_deletion(owner, group);
    owner.start_daemon_using(owner_build, options);
    submit_deletion(owner, group, &proof)
}

/// Prepare a deletion and leave the owner stopped with the approved proof.
pub fn approve_deletion(owner: &mut Party, group: &str) -> PathBuf {
    let draft = owner.dir.join("delete.json");
    let proof = owner.dir.join("delete.proof");
    let draft = draft.to_str().unwrap();
    owner.json(&["channel", "delete", group, "--out", draft]);
    owner.stop();
    owner.json(&[
        "channel",
        "lifecycle-approve",
        "delete",
        "--draft",
        draft,
        "--confirm",
        group,
        "--complete",
        "--to",
        proof.to_str().unwrap(),
    ]);
    proof
}

/// Submit the offline approval and return the selected proof digest.
pub fn submit_deletion(owner: &Party, group: &str, proof: &Path) -> String {
    let applied = owner.json(&[
        "channel",
        "delete",
        group,
        "--proof",
        proof.to_str().unwrap(),
        "--confirm",
        group,
    ]);
    text(&applied["status"], "proof")
}
