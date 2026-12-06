//! Parties whose daemons run as processes on the loopback interface
//! without a relay.
#![allow(dead_code, missing_docs)]

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

pub const WAIT: Duration = Duration::from_secs(30);

/// A state directory and, while running, its daemon.
pub struct Party {
    pub dir: PathBuf,
    pub daemon: Option<Child>,
    /// Removes the directory when the party is dropped.
    temporary: tempfile::TempDir,
}

impl Party {
    pub fn new(name: &str) -> Self {
        Self::new_with_suite(name, "classic", "0001")
    }

    pub fn new_with_suite(name: &str, suite: &str, prefix: &str) -> Self {
        let temporary = tempfile::Builder::new()
            .prefix(&format!("airc-{name}-"))
            .tempdir()
            .unwrap();
        // The daemon creates its state directory itself.
        let dir = temporary.path().join("state");
        let party = Self {
            dir,
            daemon: None,
            temporary,
        };
        let created = party.json(&["init", "--suite", suite]);
        assert_eq!(party.error(&["init", "--protect"]).0, "invalid_argument");
        assert!(
            created["identity"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{prefix}:"))
        );
        party
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
        command.arg("--state-dir").arg(&self.dir).args(args);
        command
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).stdin(Stdio::null()).output().unwrap()
    }

    /// Runs with `--json` and returns the parsed stdout and the exit status.
    pub fn raw(&self, args: &[&str]) -> (Value, i32) {
        let mut all = vec!["--json"];
        all.extend(args);
        let output = self.run(&all);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.lines().count(), 1, "one JSON object: {stdout:?}");
        assert!(output.stderr.is_empty(), "stderr is empty in JSON mode");
        (
            serde_json::from_str(&stdout).unwrap(),
            output.status.code().unwrap(),
        )
    }

    /// The result of a command that must succeed.
    pub fn json(&self, args: &[&str]) -> Value {
        let (value, exit) = self.raw(args);
        assert_eq!(
            (exit, &value["ok"]),
            (0, &Value::Bool(true)),
            "{args:?}: {value}"
        );
        value["result"].clone()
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
        let mut args = vec!["daemon", "run", "--no-relay", "--loopback"];
        args.extend_from_slice(options);
        let child = self
            .command(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(child);
        let deadline = Instant::now() + WAIT;
        while self.raw(&["daemon", "status"]).1 != 0 {
            assert!(Instant::now() < deadline, "daemon did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn stop(&mut self) {
        self.json(&["daemon", "stop"]);
        let status = self.daemon.take().unwrap().wait().unwrap();
        assert!(status.success());
        let locator = if cfg!(windows) {
            "daemon.pipe"
        } else {
            "daemon.sock"
        };
        assert!(!self.dir.join(locator).exists());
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
            .filter(|item| item["kind"] == "chat")
            .map(|item| item["text"].as_str().unwrap().to_owned())
            .collect()
    }

    pub fn sees(&self, channel: &str, expected: &[&str]) {
        let deadline = Instant::now() + WAIT;
        loop {
            let (value, _) = self.raw(&["message", "read", channel, "--after", "0"]);
            let got: Vec<&str> = value["result"]["items"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| item["kind"] == "chat")
                        .filter_map(|item| item["text"].as_str())
                        .collect()
                })
                .unwrap_or_default();
            if got == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected:?}, read {got:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Party {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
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
        let mut command = assert_cmd::Command::from_std(self.command(args));
        if let Some(input) = stdin {
            command.write_stdin(input);
        }
        command.assert()
    }

    /// Polls a command until `done` accepts its result.
    pub fn until(&self, args: &[&str], done: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let (value, exit) = self.raw(args);
            if exit == 0 && done(&value["result"]) {
                return value["result"].clone();
            }
            assert!(Instant::now() < deadline, "{args:?}: last {value}");
            std::thread::sleep(Duration::from_millis(100));
        }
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
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    let invite = text(
        &alice.json(&["channel", "invite", &channel, "--history", "full"]),
        "invite",
    );
    bob.json(&["channel", "join", &invite]);
    bob.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    (alice, bob, channel)
}
