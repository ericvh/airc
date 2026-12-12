//! The daemon as a launchd service. On macOS the tests load real jobs in
//! the login session, with definitions under a temporary home directory.

mod common;

use common::Party;

#[cfg(not(target_os = "macos"))]
#[test]
fn is_refused_where_there_is_no_launchd() {
    let party = Party::new("service");
    for args in [
        &["service", "start"][..],
        &["service", "run"],
        &["service", "restart"],
        &["service", "stop"],
        &["service", "kill"],
        &["service", "info"],
    ] {
        assert_eq!(party.error(args), ("service_unsupported".to_owned(), 1));
    }
}

#[cfg(target_os = "macos")]
mod launchd {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Output, Stdio};
    use std::time::Duration;

    use serde_json::Value;

    use super::Party;
    use crate::common::{
        WAIT, command_output, eventually, parse_answer,
        process::{spawn_child, wait_for_child},
        succeeded,
    };

    /// A party whose service definitions go to a temporary home directory.
    /// Its job is removed from launchd when the test ends.
    struct Serviced {
        party: Party,
        home: tempfile::TempDir,
        domain: String,
        label: String,
    }

    impl Drop for Serviced {
        fn drop(&mut self) {
            if !self.label.is_empty() {
                let _ = launchctl_status(&["bootout", &format!("{}/{}", self.domain, self.label)]);
            }
        }
    }

    fn domain() -> String {
        let mut command = Command::new("/usr/bin/id");
        command.arg("-u");
        let uid = command_output(command, None).unwrap();
        assert!(uid.status.success(), "{uid:?}");
        let uid: u32 = String::from_utf8(uid.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        format!("gui/{uid}")
    }

    /// Whether the process has a login session whose launchd accepts jobs.
    fn session(domain: &str) -> bool {
        launchctl_status(&["print", domain]).is_ok_and(|status| status.success())
    }

    fn launchctl_status(args: &[&str]) -> io::Result<ExitStatus> {
        let mut command = Command::new("/bin/launchctl");
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        wait_for_child(&mut spawn_child(command)?, WAIT)
    }

    impl Serviced {
        /// Needs a login session and a build that forwards the isolated home.
        fn new(name: &str) -> Option<Self> {
            if !crate::common::test_build("isolated launchd service home") {
                return None;
            }
            let domain = domain();
            if !session(&domain) {
                eprintln!("skipped: no login session");
                return None;
            }
            let mut serviced = Self {
                party: Party::new(name),
                home: tempfile::tempdir().unwrap(),
                domain,
                label: String::new(),
            };
            let info = serviced.json(&["service", "info"]);
            let label = info["label"].as_str().unwrap();
            let suffix = label.strip_prefix("airc.daemon.").unwrap();
            assert!(suffix.len() == 16 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit()));
            label.clone_into(&mut serviced.label);
            Some(serviced)
        }

        fn command(&self, args: &[&str]) -> Command {
            let mut command = self.party.command(args);
            command
                .env("HOME", self.home.path())
                .env("AIRC_TEST_SERVICE_HOME", self.home.path())
                .env_remove("AIRC_LOG");
            command
        }

        fn run(&self, args: &[&str]) -> Output {
            command_output(self.command(args), None).unwrap()
        }

        fn raw(&self, args: &[&str]) -> (Value, i32) {
            let mut all = vec!["--json"];
            all.extend(args);
            parse_answer(&self.run(&all))
        }

        fn json(&self, args: &[&str]) -> Value {
            succeeded(self.raw(args), args)
        }

        fn error(&self, args: &[&str]) -> (String, String) {
            let (value, exit) = self.raw(args);
            assert_eq!((exit, &value["ok"]), (1, &Value::Bool(false)), "{value}");
            assert_eq!(value["error"]["retryable"], false);
            (
                value["error"]["code"].as_str().unwrap().to_owned(),
                value["error"]["message"].as_str().unwrap().to_owned(),
            )
        }

        /// Stdout of a command that succeeds and writes nothing to stderr.
        fn text(&self, args: &[&str]) -> String {
            let output = self.run(args);
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap()
        }

        fn agent(&self) -> PathBuf {
            self.home
                .path()
                .canonicalize()
                .unwrap()
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", self.label))
        }

        fn session_definition(&self) -> PathBuf {
            self.party.dir.canonicalize().unwrap().join("service.plist")
        }

        fn daemon_pid(&self) -> Value {
            self.json(&["daemon", "status"])["pid"].clone()
        }
    }

    fn path(value: &Value) -> &Path {
        Path::new(value.as_str().unwrap())
    }

    #[test]
    fn runs_the_daemon_through_its_lifecycle() {
        let Some(service) = Serviced::new("service") else {
            return;
        };
        let label = &service.label;
        let dir = service.party.dir.canonicalize().unwrap();
        let log = dir.join("daemon.log");
        assert!(label.starts_with("airc.daemon."));

        let info = service.json(&["service", "info"]);
        assert_eq!(
            info,
            serde_json::json!({
                "label": label,
                "state_dir": dir,
                "registered": false,
                "loaded": false,
                "running": false,
                "pid": null,
                "last_exit": null,
                "plist": null,
                "log": log,
                "program": null,
                "run_options": null,
                "network": null,
            })
        );
        assert_eq!(
            service.text(&["service", "info"]),
            format!(
                "Service:    {label}\nState:      not loaded\nAt login:   no\nDefinition: none\nLog:        {}\n",
                log.display()
            )
        );
        assert_eq!(
            service.text(&["--plain", "service", "info"]),
            format!("{label}\tno\tno\tno\t-\t-\t-\t{}\n", log.display())
        );
        // Nothing to stop is a success.
        assert_eq!(
            service.text(&["service", "stop"]),
            format!("Service {label}: not started\n")
        );
        assert_eq!(service.json(&["service", "kill"])["changed"], false);

        let started = service.json(&["service", "start", "--no-relay"]);
        let pid = started["pid"].clone();
        assert!(pid.is_u64());
        assert_eq!(started["changed"], true);
        assert_eq!(started["registered"], true);
        assert_eq!(started["running"], true);
        assert_eq!(path(&started["plist"]), service.agent());
        assert_eq!(service.daemon_pid(), pid);
        let registry = service
            .home
            .path()
            .join("Library/Application Support")
            .join(airc_state::DIRECTORY)
            .join(airc_api::discovery::DIRECTORY);
        assert_eq!(std::fs::read_dir(registry).unwrap().count(), 1);
        let definition = std::fs::read_to_string(service.agent()).unwrap();
        for argument in [
            "--state-dir",
            dir.to_str().unwrap(),
            "--no-input",
            "daemon",
            "run",
            "--no-relay",
        ] {
            assert!(definition.contains(&format!("<string>{argument}</string>")));
        }
        assert!(!definition.contains("--passphrase-file"));
        let info = service.json(&["service", "info"]);
        let program = info["program"].as_str().unwrap();
        assert!(std::path::Path::new(program).is_file(), "{program}");
        assert_eq!(
            info["run_options"],
            serde_json::json!({
                "relay": [],
                "no_relay": true,
                "relay_only": false,
                "require_hybrid": false,
                "require_peer_auth": false,
                "share_known_peers": false,
                "discover_lan": false,
                "dns_discovery": null,
                "loopback": false,
                "advertise_name": false,
            })
        );
        assert_eq!(
            info["network"],
            serde_json::json!({
                "relays": "none",
                "peer_retry_max_secs": 60,
                "direct": true,
                "share_known_peers": false,
                "discover_lan": false,
                "dns_discovery": null,
                "require_hybrid": false,
                "require_peer_auth": false,
                "loopback": false,
                "advertise_name": false,
            })
        );

        // The same request again changes nothing.
        assert_eq!(
            service.text(&["service", "start", "--no-relay"]),
            format!("Service {label}: already started (PID {pid}), loaded at login\n")
        );
        assert_eq!(
            service.json(&["service", "start", "--no-relay"])["changed"],
            false
        );
        assert_eq!(service.daemon_pid(), pid);
        assert_eq!(
            service.text(&["--plain", "service", "info"]),
            format!(
                "{label}\tyes\tyes\tyes\t{pid}\t-\t{}\t{}\n",
                service.agent().display(),
                log.display()
            )
        );
        // Other options need a stop first.
        for args in [&["service", "start"][..], &["service", "run", "--no-relay"]] {
            assert_eq!(service.error(args).0, "service_loaded");
        }
        assert_eq!(service.daemon_pid(), pid);

        // launchd leaves a daemon that was asked to stop alone.
        service.json(&["daemon", "stop"]);
        let mut stopped = Value::Null;
        eventually(
            "daemon did not stop",
            || {
                stopped = service.json(&["service", "info"]);
                stopped["running"] == false
            },
            String::new,
        );
        assert_eq!(
            (&stopped["loaded"], &stopped["last_exit"]),
            (&true.into(), &0.into())
        );
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(service.json(&["service", "info"])["running"], false);
        let again = service.json(&["service", "start", "--no-relay"]);
        assert_eq!(again["changed"], true);
        assert_ne!(again["pid"], pid);

        // A restart keeps the recorded options.
        let pid = again["pid"].clone();
        let restarted = service.json(&["service", "restart"]);
        assert_eq!(restarted["changed"], true);
        assert_eq!(restarted["registered"], true);
        assert_ne!(restarted["pid"], pid);
        assert_eq!(service.daemon_pid(), restarted["pid"]);
        assert_eq!(
            std::fs::read_to_string(service.agent()).unwrap(),
            definition
        );

        // Kill keeps the registration, and restart loads it again.
        assert_eq!(
            service.text(&["service", "kill"]),
            format!("Service {label}: stopped; it stays registered for the next login\n")
        );
        assert_eq!(service.party.raw(&["daemon", "status"]).1, 3);
        let killed = service.json(&["service", "info"]);
        assert_eq!(
            (&killed["registered"], &killed["loaded"]),
            (&true.into(), &false.into())
        );
        let restarted = service.json(&["service", "restart"]);
        assert_eq!(restarted["running"], true);
        assert_eq!(
            std::fs::read_to_string(service.agent()).unwrap(),
            definition
        );

        assert_eq!(
            service.text(&["service", "stop"]),
            format!("Service {label}: stopped\n")
        );
        assert!(!service.agent().exists());
        assert_eq!(service.party.raw(&["daemon", "status"]).1, 3);
        assert_eq!(service.json(&["service", "stop"])["changed"], false);
        assert_eq!(service.text(&["--quiet", "service", "stop"]), "");

        // A service that is run is not registered.
        let run = service.json(&["service", "run", "--no-relay"]);
        assert_eq!(
            (&run["changed"], &run["registered"], &run["running"]),
            (&true.into(), &false.into(), &true.into())
        );
        assert_eq!(path(&run["plist"]), service.session_definition());
        assert!(!service.agent().exists());
        assert_eq!(
            service.text(&["service", "run", "--no-relay"]),
            format!(
                "Service {label}: already started (PID {}), not loaded at login\n",
                run["pid"]
            )
        );
        assert_eq!(
            service.error(&["service", "start", "--no-relay"]).0,
            "service_loaded"
        );
        let restarted = service.json(&["service", "restart"]);
        assert_eq!(
            (&restarted["registered"], &restarted["running"]),
            (&false.into(), &true.into())
        );
        assert_eq!(service.json(&["service", "stop"])["changed"], true);
        assert!(!service.session_definition().exists());

        // Without a recorded definition, restart starts with the defaults.
        // The public relays are not contacted before the daemon answers.
        let restarted = service.json(&["service", "restart"]);
        assert_eq!(
            (&restarted["registered"], &restarted["running"]),
            (&true.into(), &true.into())
        );
        assert!(
            !std::fs::read_to_string(service.agent())
                .unwrap()
                .contains("--no-relay")
        );
        service.json(&["service", "stop"]);
    }

    #[test]
    fn refuses_to_start_beside_a_daemon_or_without_keys() {
        let Some(mut service) = Serviced::new("beside") else {
            return;
        };
        service.party.start();
        for verb in ["start", "run", "restart"] {
            assert_eq!(
                service.error(&["service", verb]).0,
                "daemon_already_running"
            );
        }
        assert!(!service.agent().exists());
        assert!(!service.session_definition().exists());
        assert_eq!(service.json(&["service", "info"])["loaded"], false);
        service.party.stop();

        let empty = tempfile::tempdir().unwrap();
        let state = empty.path().join("state");
        let mut command = service.command(&["--json", "service", "start"]);
        command.arg("--state-dir").arg(&state);
        let output = command_output(command, None).unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["error"]["code"], "not_initialized");
        assert_eq!(output.status.code(), Some(1));
        assert!(!state.exists());
    }

    #[test]
    fn protected_keys_need_a_passphrase_file() {
        let Some(service) = Serviced::new("locked") else {
            return;
        };
        let right = service.home.path().join("right");
        let wrong = service.home.path().join("wrong");
        std::fs::write(&right, "correct horse\n").unwrap();
        std::fs::write(&wrong, "battery staple\n").unwrap();
        service.json(&[
            "identity",
            "protect",
            "--new-passphrase-file",
            right.to_str().unwrap(),
        ]);

        // The service cannot prompt.
        for verb in ["start", "run", "restart"] {
            assert_eq!(service.error(&["service", verb]).0, "keys_locked");
        }
        assert_eq!(
            service
                .error(&["--passphrase-file", "/nonexistent", "service", "start"])
                .0,
            "invalid_argument"
        );
        assert!(!service.agent().exists());

        // A daemon that fails to start leaves nothing loaded or recorded.
        let (code, message) = service.error(&[
            "--passphrase-file",
            wrong.to_str().unwrap(),
            "service",
            "start",
            "--no-relay",
        ]);
        assert_eq!(code, "service_failed");
        assert!(
            message.starts_with("the daemon did not start: airc: ") && message.contains("; see "),
            "{message}"
        );
        let info = service.json(&["service", "info"]);
        assert_eq!(
            (&info["loaded"], &info["registered"], &info["plist"]),
            (&false.into(), &false.into(), &Value::Null)
        );

        let mut command = service.command(&["--json", "service", "start", "--no-relay"]);
        command.env("AIRC_PASSPHRASE_FILE", &right);
        let started = command_output(command, None).unwrap();
        assert!(started.status.success(), "{started:?}");
        let definition = std::fs::read_to_string(service.agent()).unwrap();
        assert!(definition.contains(&format!(
            "<string>--passphrase-file</string>\n\t\t<string>{}</string>",
            right.display()
        )));
        assert!(service.daemon_pid().is_u64());
        // The recorded file serves a restart.
        assert_eq!(service.json(&["service", "restart"])["running"], true);
        service.json(&["service", "stop"]);
    }
}
