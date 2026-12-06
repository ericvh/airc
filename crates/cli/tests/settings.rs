//! Default directories, the move from the earlier default, and
//! `daemon.yaml`.

mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::{Party, WAIT};
use serde_json::Value;

/// `airc --json` with `home` as the home directory and nothing else that
/// selects a directory.
fn at_home(home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
    command
        .arg("--json")
        .args(args)
        .env("HOME", home)
        .stdin(Stdio::null());
    for name in [
        "AIRC_STATE_DIR",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
    ] {
        command.env_remove(name);
    }
    command.output().unwrap()
}

fn answer(output: &Output) -> (Value, i32) {
    assert!(output.stderr.is_empty(), "{output:?}");
    (
        serde_json::from_slice(&output.stdout).unwrap(),
        output.status.code().unwrap(),
    )
}

fn result(output: &Output) -> Value {
    let (value, exit) = answer(output);
    assert_eq!((exit, &value["ok"]), (0, &true.into()), "{value}");
    value["result"].clone()
}

#[cfg(unix)]
#[test]
fn state_goes_to_the_platforms_directory() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let dir = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/airc")
    } else {
        home.join(".local/state/airc")
    };
    let created = result(&at_home(&home, &["init"]));
    assert!(dir.join("keys.json").is_file());
    assert_eq!(
        result(&at_home(&home, &["identity", "show"]))["identity"],
        created["identity"]
    );
    // An explicit directory is used as given.
    let (value, exit) = answer(&at_home(
        &home,
        &[
            "--state-dir",
            home.join("other").to_str().unwrap(),
            "identity",
            "show",
        ],
    ));
    assert_eq!(
        (value["error"]["code"].as_str(), exit),
        (Some("not_initialized"), 1)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn state_at_the_earlier_default_moves_once_its_daemon_stops() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let earlier = home.join(".local/state/airc");
    let dir = home.join("Library/Application Support/airc");
    let explicit = ["--state-dir", earlier.to_str().unwrap()];
    let with = |args: &[&str]| at_home(&home, &[&explicit[..], args].concat());

    let created = result(&with(&["init"]));
    let mut daemon = Command::new(assert_cmd::cargo::cargo_bin("airc"))
        .args(explicit)
        .args(["daemon", "run", "--no-relay"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + WAIT;
    while answer(&with(&["daemon", "status"])).1 != 0 {
        assert!(Instant::now() < deadline, "daemon did not start");
        std::thread::sleep(Duration::from_millis(50));
    }

    // A directory in use stays, and the command says how to free it.
    let (value, exit) = answer(&at_home(&home, &["identity", "show"]));
    assert_eq!(
        (value["error"]["code"].as_str(), exit),
        (Some("state_directory"), 1)
    );
    let message = value["error"]["message"].as_str().unwrap();
    assert!(
        message.contains(earlier.to_str().unwrap())
            && message.contains(dir.to_str().unwrap())
            && message.contains("daemon stop"),
        "{message}"
    );
    assert!(earlier.join("keys.json").is_file() && !dir.exists());

    result(&with(&["daemon", "stop"]));
    assert!(daemon.wait().unwrap().success());
    assert_eq!(
        result(&at_home(&home, &["identity", "show"]))["identity"],
        created["identity"]
    );
    assert!(!earlier.exists());
    assert!(dir.join("keys.json").is_file() && dir.join("journal.db").is_file());
    // The settings of the default directory are beside the state.
    std::fs::write(dir.join("daemon.yaml"), "version: 0\n").unwrap();
    let (value, exit) = answer(&at_home(&home, &["daemon", "run"]));
    assert_eq!(
        (value["error"]["code"].as_str(), exit),
        (Some("invalid_settings"), 1)
    );
}

/// Runs the daemon with `options` until it answers, and returns its status.
fn status_of(party: &mut Party, options: &[&str]) -> Value {
    let mut args = vec!["daemon", "run"];
    args.extend_from_slice(options);
    party.daemon = Some(
        party
            .command(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    let status = loop {
        let (value, exit) = party.raw(&["daemon", "status"]);
        if exit == 0 {
            break value["result"].clone();
        }
        assert!(Instant::now() < deadline, "daemon did not start");
        std::thread::sleep(Duration::from_millis(50));
    };
    party.stop();
    status
}

#[test]
fn the_daemon_runs_with_its_settings_unless_an_option_replaces_them() {
    let mut party = Party::new("settings");
    let file = party.dir.join("daemon.yaml");

    // The file alone keeps the daemon off the public relays.
    std::fs::write(&file, "version: 1\nrelays: none\n").unwrap();
    assert_eq!(status_of(&mut party, &[])["relays"], serde_json::json!([]));

    // An option takes the place of its setting.
    std::fs::write(
        &file,
        "version: 1\nrelays:\n  - https://relay.invalid\ndirect: false\n",
    )
    .unwrap();
    assert_eq!(
        status_of(&mut party, &["--no-relay"])["relays"],
        serde_json::json!([])
    );

    // What cannot be read or combined stops the daemon before it starts.
    for (text, options, reason) in [
        ("version: 2\n", &[][..], "version 2 is not supported"),
        ("relays: none\n", &[], "'version: 1' is missing"),
        ("version: 1\nrelay: none\n", &[], "unknown field"),
        (
            "version: 1\nrelays: none\n",
            &["--relay-only"],
            "do not combine",
        ),
        (
            "version: 1\ndirect: false\n",
            &["--discover-lan"],
            "do not combine",
        ),
    ] {
        std::fs::write(&file, text).unwrap();
        let mut args = vec!["daemon", "run"];
        args.extend_from_slice(options);
        let (value, exit) = party.raw(&args);
        assert_eq!(
            (value["error"]["code"].as_str(), exit),
            (Some("invalid_settings"), 1),
            "{text}"
        );
        let message = value["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(reason) && message.contains(file.to_str().unwrap()),
            "{message}"
        );
        assert_eq!(value["error"]["retryable"], false);
    }
    // Other commands do not read the file.
    assert!(party.json(&["identity", "show"])["identity"].is_string());
    std::fs::write(&file, "version: 1\nrelays: none\n").unwrap();
    let output = party.run(&["daemon", "run", "--relay-only"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .starts_with(&format!("airc: the options and {}", file.display()))
    );
}
