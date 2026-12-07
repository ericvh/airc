//! Tests of the CLI process fixture against adverse runner conditions.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use airc_daemon::state::Paths;

use crate::common::{
    Party, daemon_tempdir_in,
    process::{LineProcess, command_output_within},
};

#[test]
fn a_long_temp_path_and_ambient_passphrase_do_not_break_the_fixture() {
    let root = tempfile::tempdir().unwrap();
    let deep = root.path().join("x".repeat(120));
    fs::create_dir(&deep).unwrap();

    let temporary = daemon_tempdir_in(&deep, "airc-environment-", "state");
    let state = temporary.path().join("state");
    let party = Party::at(temporary, state);
    fs::create_dir(&party.dir).unwrap();
    let _listener = UnixListener::bind(Paths::at(&party.dir).socket()).unwrap();
    assert_eq!(fs::read_dir(deep).unwrap().count(), 0);

    let command = party.command(&["daemon", "run"]);
    assert!(
        command
            .get_envs()
            .any(|(key, value)| { key == "AIRC_PASSPHRASE_FILE" && value.is_none() })
    );
}

#[test]
fn a_command_is_killed_when_the_local_api_stops_responding() {
    let party = Party::new("stalled");
    let listener = UnixListener::bind(Paths::at(&party.dir).socket()).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::scope(|scope| {
        let command = scope.spawn(|| {
            // The command is not reading stdin, so also exercise input larger than a pipe.
            let input = vec![b'x'; 1024 * 1024];
            command_output_within(
                party.command(&["--json", "daemon", "status"]),
                Some(&input),
                Duration::from_secs(2),
            )
        });
        // Hold the live connection open without sending a reply.
        let _stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == ErrorKind::WouldBlock && !command.is_finished() => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("the command did not reach the local API: {error}"),
            }
        };
        let error = command.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut, "{error}");
    });
}

#[test]
fn streaming_deadlines_cover_silent_stdout_and_full_stdin() {
    let mut echo = Command::new("/bin/cat");
    echo.stdin(Stdio::piped());
    let mut echo = LineProcess::spawn(echo);
    let error = echo
        .read_before(Instant::now() + Duration::from_millis(100))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    let deadline = Instant::now() + Duration::from_secs(5);
    echo.write_before(b"recovered\n", deadline).unwrap();
    assert_eq!(echo.read_before(deadline).unwrap(), "recovered");
    assert!(echo.wait().unwrap().success());

    let mut stalled = Command::new("/bin/sleep");
    stalled.arg("5").stdin(Stdio::piped());
    let mut stalled = LineProcess::spawn(stalled);
    let error = stalled
        .write_before(
            &vec![b'x'; 1024 * 1024],
            Instant::now() + Duration::from_millis(100),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
}
