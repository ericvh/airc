//! launchd jobs of the login session, driven through `launchctl`.
//!
//! Each state directory has one job. Its label is derived from the
//! directory's path, so daemons of several identities do not collide.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_state::Paths;
use airc_state::settings::SettingsFile;
use serde::Serialize;
use serde_json::{Value, json};

use crate::args::{DaemonRunArgs, RunArgs, ServiceCommand};
use crate::output::{Failure, Output, failure, field, label, optional, printable, records, yes};

const LAUNCHCTL: &str = "/bin/launchctl";

/// `launchctl print` exits with this status for a job that is not loaded.
const NOT_LOADED: i32 = 113;

/// Longest wait for the daemon to answer after its job is loaded. Unlocking
/// the keys and replaying the journal precede the first answer.
const START_WAIT: Duration = Duration::from_secs(60);

/// Longest wait for a job to leave launchd. Exceeds the job's `ExitTimeOut`,
/// after which launchd kills the process.
const STOP_WAIT: Duration = Duration::from_secs(30);

const POLL: Duration = Duration::from_millis(100);

/// Seconds launchd waits after SIGTERM before it kills the daemon.
const EXIT_TIMEOUT: u32 = 20;

/// The job of one state directory.
struct Service {
    paths: Paths,
    label: String,
    /// `gui/UID`: the domain of the user's login session.
    domain: String,
    /// Definition that launchd loads at login.
    agent: PathBuf,
    /// Definition of a job that is not loaded at login.
    session: PathBuf,
    log: PathBuf,
}

/// A job as launchd reports it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Job {
    /// The definition the job was loaded from.
    path: Option<PathBuf>,
    pid: Option<u32>,
    /// Exit status of the last run, once a run has ended.
    last_exit: Option<i32>,
}

/// The property list launchd loads for a job. Field names are the keys of
/// `launchd.plist(5)` in PascalCase.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Definition {
    label: String,
    program_arguments: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    environment_variables: BTreeMap<String, String>,
    run_at_load: bool,
    keep_alive: KeepAlive,
    exit_time_out: u32,
    standard_out_path: String,
    standard_error_path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct KeepAlive {
    successful_exit: bool,
}

impl Definition {
    /// The job `label` that runs `arguments`, the program first, with
    /// `AIRC_LOG` set to `level` when given, writing its output to `log`.
    /// Refuses text that an XML property list cannot hold unchanged.
    fn new(
        label: String,
        arguments: Vec<String>,
        level: Option<String>,
        log: String,
    ) -> Result<Self, Failure> {
        let mut environment_variables = BTreeMap::new();
        if let Some(level) = level {
            environment_variables.insert("AIRC_LOG".to_owned(), level);
        }
        // launchd starts a separate process outside the test command's
        // environment. Keep its registry under the same temporary home.
        #[cfg(debug_assertions)]
        if let Ok(home) = std::env::var("AIRC_TEST_SERVICE_HOME") {
            environment_variables.insert("HOME".to_owned(), home);
        }
        let definition = Self {
            label,
            program_arguments: arguments,
            environment_variables,
            // The daemon is started again after a failure and stays stopped
            // after 'airc daemon stop', which ends it with status 0.
            run_at_load: true,
            keep_alive: KeepAlive {
                successful_exit: false,
            },
            exit_time_out: EXIT_TIMEOUT,
            standard_out_path: log.clone(),
            standard_error_path: log,
        };
        let texts = [&definition.label, &definition.standard_out_path]
            .into_iter()
            .chain(&definition.program_arguments)
            .chain(definition.environment_variables.values());
        for text in texts {
            if text.chars().any(char::is_control) {
                return Err(failure(
                    "invalid_argument",
                    format!(
                        "{} contains a control character, which a launchd definition cannot hold",
                        printable(text)
                    ),
                ));
            }
        }
        Ok(definition)
    }

    /// The definition as an XML property list.
    fn xml(&self) -> Result<Vec<u8>, Failure> {
        let mut bytes = Vec::new();
        plist::to_writer_xml(&mut bytes, self).map_err(|e| {
            failure(
                "service_failed",
                format!("the launchd definition cannot be written: {e}"),
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Whether `written`, a property list in any format, holds the same
    /// keys and values. Whitespace, escapes, and key order do not count.
    fn matches(&self, written: &[u8]) -> bool {
        let Ok(expected) = plist::to_value(self) else {
            return false;
        };
        plist::from_bytes::<plist::Value>(written).is_ok_and(|written| written == expected)
    }
}

/// Runs a service command.
pub(crate) fn execute(
    paths: &Paths,
    command: ServiceCommand,
    passphrase_file: impl FnOnce() -> Result<Option<PathBuf>, Failure>,
) -> Result<Output, Failure> {
    let service = Service::new(paths)?;
    match command {
        ServiceCommand::Start(args) => {
            let definition = service.definition(passphrase_file()?, Some(args))?;
            let changed = service.start(&definition, true)?;
            service.report(
                changed,
                if changed {
                    "started"
                } else {
                    "already started"
                },
            )
        }
        ServiceCommand::Run(args) => {
            let definition = service.definition(passphrase_file()?, Some(args))?;
            let changed = service.start(&definition, false)?;
            service.report(
                changed,
                if changed {
                    "started"
                } else {
                    "already started"
                },
            )
        }
        ServiceCommand::Restart => {
            let recorded = match service.job()?.and_then(|job| job.path) {
                Some(path) if path.is_file() => Some(path),
                _ => [&service.agent, &service.session]
                    .into_iter()
                    .find(|path| path.is_file())
                    .cloned(),
            };
            match recorded {
                Some(path) => {
                    service.unload()?;
                    service.load(&path, false)?;
                }
                // Nothing is recorded: the service starts with the defaults.
                None => {
                    let definition = service.definition(passphrase_file()?, None)?;
                    service.unload()?;
                    service.start(&definition, true)?;
                }
            }
            service.report(true, "restarted")
        }
        ServiceCommand::Stop => {
            let unloaded = service.unload()?;
            let removed = [&service.agent, &service.session]
                .into_iter()
                .map(|path| remove(path))
                .collect::<Result<Vec<_>, _>>()?
                .contains(&true);
            let changed = unloaded || removed;
            service.report(changed, if changed { "stopped" } else { "not started" })
        }
        ServiceCommand::Kill => {
            let changed = service.unload()?;
            service.report(changed, if changed { "stopped" } else { "not loaded" })
        }
        ServiceCommand::Info => {
            let value = service.info()?;
            let text = |key: &str| value[key].as_str().map(str::to_owned);
            let state = match (
                value["loaded"] == true,
                value["pid"].as_u64(),
                value["last_exit"].as_i64(),
            ) {
                (false, ..) => "not loaded".to_owned(),
                (true, Some(pid), _) => format!("running (PID {pid})"),
                (true, None, Some(status)) => format!("loaded, not running (last exit {status})"),
                (true, None, None) => "loaded, not running".to_owned(),
            };
            let registered = value["registered"] == true;
            Ok(Output {
                plain: records([vec![
                    service.label.clone(),
                    yes(registered).to_owned(),
                    yes(value["loaded"] == true).to_owned(),
                    yes(value["running"] == true).to_owned(),
                    optional(value["pid"].as_u64().map(|pid| pid.to_string()).as_deref()),
                    optional(
                        value["last_exit"]
                            .as_i64()
                            .map(|status| status.to_string())
                            .as_deref(),
                    ),
                    optional(text("plist").as_deref()),
                    field(&text("log").unwrap_or_default()),
                ]]),
                text: format!(
                    "Service:    {}\nState:      {state}\nAt login:   {}\nDefinition: {}\nLog:        {}",
                    service.label,
                    yes(registered),
                    text("plist").map_or_else(|| "none".to_owned(), |path| label(&path)),
                    label(&text("log").unwrap_or_default()),
                ),
                value,
            })
        }
    }
}

impl Service {
    fn new(paths: &Paths) -> Result<Self, Failure> {
        let (dir, label) = identify(paths)?;
        let home = std::env::home_dir()
            .filter(|home| home.is_absolute())
            .ok_or_else(|| failure("service_failed", "the home directory is unknown"))?;
        let uid = rustix::process::getuid().as_raw();
        Ok(Self {
            domain: format!("gui/{uid}"),
            agent: home
                .join("Library/LaunchAgents")
                .join(format!("{label}.plist")),
            session: dir.join("service.plist"),
            log: dir.join("daemon.log"),
            paths: Paths::at(dir),
            label,
        })
    }

    fn target(&self) -> String {
        format!("{}/{}", self.domain, self.label)
    }

    /// The definition of the job that runs the daemon with `args`.
    fn definition(
        &self,
        passphrase_file: Option<PathBuf>,
        args: Option<DaemonRunArgs>,
    ) -> Result<Definition, Failure> {
        let program = std::env::current_exe().map_err(|e| {
            failure(
                "service_failed",
                format!("the path of airc is unknown: {e}"),
            )
        })?;
        let mut arguments = vec![
            utf8(&program)?,
            "--state-dir".to_owned(),
            utf8(&self.paths.dir)?,
            "--no-input".to_owned(),
        ];
        if let Some(file) = passphrase_file {
            arguments.extend(["--passphrase-file".to_owned(), utf8(&file)?]);
        }
        arguments.extend(["daemon".to_owned(), "run".to_owned()]);
        if let Some(args) = args {
            if args.web_port.is_some() {
                return Err(crate::output::usage(
                    "use airc daemon run for the browser listener",
                ));
            }
            if args.restored {
                return Err(crate::output::usage(
                    "use 'airc daemon run --restored' for the first start after a restore",
                ));
            }
            arguments.extend(run_arguments(args));
        }
        let level = std::env::var("AIRC_LOG")
            .ok()
            .filter(|level| !level.is_empty());
        Definition::new(self.label.clone(), arguments, level, utf8(&self.log)?)
    }

    /// The job, if launchd holds it.
    fn job(&self) -> Result<Option<Job>, Failure> {
        let output = Command::new(LAUNCHCTL)
            .args(["print", &self.target()])
            .output()
            .map_err(|e| failure("service_failed", format!("{LAUNCHCTL}: {e}")))?;
        if output.status.success() {
            return Ok(Some(parse_job(&String::from_utf8_lossy(&output.stdout))));
        }
        match output.status.code() {
            Some(NOT_LOADED) => Ok(None),
            _ => Err(launchctl_failure("print", &output.stderr)),
        }
    }

    /// Loads the job with `definition` and waits for the daemon. With
    /// `register`, launchd also loads it at each login. Returns whether
    /// anything changed.
    fn start(&self, definition: &Definition, register: bool) -> Result<bool, Failure> {
        let path = if register { &self.agent } else { &self.session };
        if let Some(job) = self.job()? {
            // launchd reports the canonical path of the definition.
            let loaded_from = job.path.as_ref().and_then(|path| path.canonicalize().ok());
            let same = loaded_from.is_some()
                && loaded_from == path.canonicalize().ok()
                && fs::read(path).is_ok_and(|current| definition.matches(&current));
            if !same {
                return Err(failure(
                    "service_loaded",
                    format!(
                        "the service {} is loaded with another configuration; run 'airc service stop' first",
                        self.label
                    ),
                ));
            }
            if job.pid.is_some() {
                return Ok(false);
            }
            // Stopped through 'airc daemon stop'. Loading the job anew
            // also clears the exit status of that run.
            self.unload()?;
            self.load(path, false)?;
            return Ok(true);
        }
        if Client::connect(&self.paths).is_ok() {
            return Err(failure(
                "daemon_already_running",
                format!(
                    "a daemon outside the service is running for {}; stop it with 'airc daemon stop'",
                    self.paths.dir.display()
                ),
            ));
        }
        write(path, &definition.xml()?)?;
        if register {
            remove(&self.session)?;
        }
        self.load(path, true)?;
        Ok(true)
    }

    /// Loads the definition at `path` and waits until its daemon answers.
    /// After a failure the job is not loaded and, with `discard`, the
    /// definition is removed.
    fn load(&self, path: &Path, discard: bool) -> Result<(), Failure> {
        let logged = fs::metadata(&self.log).map_or(0, |log| log.len());
        // A job the user disabled with launchctl cannot be loaded.
        let _ = Command::new(LAUNCHCTL)
            .args(["enable", &self.target()])
            .output();
        let started = run(Command::new(LAUNCHCTL)
            .args(["bootstrap", &self.domain])
            .arg(path))
        .and_then(|_| self.ready(logged));
        if started.is_err() {
            let _ = self.unload();
            if discard {
                let _ = remove(path);
            }
        }
        started
    }

    /// Waits until the daemon of the loaded job answers on its socket.
    /// `logged` is the length the log had before the job was loaded.
    fn ready(&self, logged: u64) -> Result<(), Failure> {
        let deadline = Instant::now() + START_WAIT;
        let failed = |what: &str| {
            let cause = self
                .logged_since(logged)
                .map_or_default(|line| format!(": {}", printable(&line)));
            failure(
                "service_failed",
                format!("{what}{cause}; see {}", self.log.display()),
            )
        };
        loop {
            match self.job()? {
                None => return Err(failed("launchd dropped the service")),
                Some(Job { pid: Some(pid), .. }) => {
                    let status = Client::connect(&self.paths)
                        .and_then(|mut client| client.call_as::<api::Status>(&Request::Status));
                    if status.is_ok_and(|status| status.pid == pid) {
                        return Ok(());
                    }
                }
                Some(Job {
                    last_exit: Some(_), ..
                }) => return Err(failed("the daemon did not start")),
                Some(_) => {}
            }
            if Instant::now() >= deadline {
                return Err(failed("the daemon did not answer in time"));
            }
            std::thread::sleep(POLL);
        }
    }

    /// The last line written to the log after it had length `from`.
    fn logged_since(&self, from: u64) -> Option<String> {
        let mut log = fs::File::open(&self.log).ok()?;
        log.seek(SeekFrom::Start(from)).ok()?;
        let mut added = Vec::new();
        log.read_to_end(&mut added).ok()?;
        String::from_utf8_lossy(&added)
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(|line| line.trim().to_owned())
    }

    /// Removes the job from launchd, which ends the daemon with SIGTERM.
    /// Returns whether a job was loaded.
    fn unload(&self) -> Result<bool, Failure> {
        if self.job()?.is_none() {
            return Ok(false);
        }
        // launchctl may report that the removal is still in progress; the
        // job's absence decides.
        let removal = Command::new(LAUNCHCTL)
            .args(["bootout", &self.target()])
            .output()
            .map_err(|e| failure("service_failed", format!("{LAUNCHCTL}: {e}")))?;
        let deadline = Instant::now() + STOP_WAIT;
        while self.job()?.is_some() {
            if Instant::now() >= deadline {
                return Err(launchctl_failure("bootout", &removal.stderr));
            }
            std::thread::sleep(POLL);
        }
        Ok(true)
    }

    fn info(&self) -> Result<Value, Failure> {
        let job = self.job()?;
        let registered = self.agent.is_file();
        let plist = job
            .as_ref()
            .and_then(|job| job.path.clone())
            .or_else(|| registered.then(|| self.agent.clone()))
            .or_else(|| self.session.is_file().then(|| self.session.clone()));
        let pid = job.as_ref().and_then(|job| job.pid);
        let definition = plist.as_deref().and_then(recorded_definition);
        let program = definition.as_ref().map(|(program, _)| program.clone());
        let recorded = definition.and_then(|(_, options)| options);
        let network = recorded.as_ref().map(|options| self.network(options));
        Ok(json!({
            "label": self.label,
            "state_dir": self.paths.dir.to_string_lossy(),
            "registered": registered,
            "loaded": job.is_some(),
            "running": pid.is_some(),
            "pid": pid,
            "last_exit": job.as_ref().and_then(|job| job.last_exit),
            "plist": plist.map(|path| path.to_string_lossy().into_owned()),
            "log": self.log.to_string_lossy(),
            "program": program,
            "run_options": recorded.as_ref().map(DaemonRunArgs::fields),
            "network": network.flatten(),
        }))
    }

    /// The network settings a daemon started with `options` runs with:
    /// `daemon.yaml` with the options applied, as `airc daemon run` applies
    /// them, and the options that have no setting. `None` when
    /// `daemon.yaml` cannot be read or the result does not combine.
    fn network(&self, options: &DaemonRunArgs) -> Option<Value> {
        let mut settings = airc_state::settings::Daemon::load(&self.paths).ok()?;
        options.clone().apply(&mut settings);
        settings.check().ok()?;
        let airc_state::settings::Daemon {
            version: _,
            relays,
            direct,
            share_known_peers,
            discover_lan,
            dns_discovery,
            advertise_name,
            peer_retry_max_secs,
        } = settings;
        let relays = match relays {
            airc_net::Relays::Public => json!("public"),
            airc_net::Relays::Disabled => json!("none"),
            airc_net::Relays::Custom(urls) => json!(urls),
        };
        Some(json!({
            "relays": relays,
            "direct": direct,
            "share_known_peers": share_known_peers,
            "discover_lan": discover_lan,
            "dns_discovery": dns_discovery,
            "require_hybrid": options.transport.require_hybrid,
            "require_peer_auth": options.require_peer_auth,
            "loopback": options.loopback,
            "advertise_name": advertise_name,
            "peer_retry_max_secs": peer_retry_max_secs,
        }))
    }

    /// The result of a command that changes the service.
    fn report(&self, changed: bool, what: &str) -> Result<Output, Failure> {
        let mut value = self.info()?;
        value["changed"] = changed.into();
        let mut text = format!("Service {}: {what}", self.label);
        if let Some(pid) = value["pid"].as_u64() {
            text.push_str(&format!(" (PID {pid})"));
        }
        if value["loaded"] == true {
            text.push_str(if value["registered"] == true {
                ", loaded at login"
            } else {
                ", not loaded at login"
            });
        } else if value["registered"] == true {
            text.push_str("; it stays registered for the next login");
        }
        Ok(Output {
            plain: None,
            text,
            value,
        })
    }
}

/// The canonical path of the state directory of `paths` and the label of
/// its job.
fn identify(paths: &Paths) -> Result<(PathBuf, String), Failure> {
    // The canonical path names the directory whichever way it was reached.
    // A directory that does not exist has none.
    let dir = paths
        .dir
        .canonicalize()
        .or_else(|_| std::path::absolute(&paths.dir))
        .map_err(|e| failure("state_directory", format!("{}: {e}", paths.dir.display())))?;
    let label = format!(
        "airc.daemon.{:016x}",
        fnv1a(dir.as_os_str().as_encoded_bytes())
    );
    Ok((dir, label))
}

/// Whether this process runs as the job of the state directory of `paths`.
/// launchd sets `XPC_SERVICE_NAME` to the label of the job it starts.
pub(crate) fn runs_as_service(paths: &Paths) -> bool {
    let Some(name) = std::env::var_os("XPC_SERVICE_NAME") else {
        return false;
    };
    identify(paths).is_ok_and(|(_, label)| name == label.as_str())
}

/// The program a definition runs, and its `daemon run` options when it
/// runs `daemon run`.
fn recorded_definition(path: &Path) -> Option<(String, Option<DaemonRunArgs>)> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Recorded {
        program_arguments: Vec<String>,
    }
    let recorded: Recorded = plist::from_file(path).ok()?;
    let program = recorded.program_arguments.first()?.clone();
    let options =
        match <crate::args::Cli as clap::Parser>::try_parse_from(recorded.program_arguments)
            .ok()
            .map(|cli| cli.command)
        {
            Some(crate::args::Command::Daemon(crate::args::DaemonCommand::Run {
                options,
                daemonize: false,
            })) => Some(options),
            _ => None,
        };
    Some((program, options))
}

/// The options of `daemon run` as arguments.
fn run_arguments(args: DaemonRunArgs) -> Vec<String> {
    let DaemonRunArgs {
        transport:
            RunArgs {
                relay,
                no_relay,
                relay_only,
                require_hybrid,
            },
        share_known_peers,
        discover_lan,
        dns_discovery,
        loopback,
        require_peer_auth,
        advertise_name,
        web_port: _,
        web_origin: _,
        restored: _,
    } = args;
    let mut arguments = Vec::new();
    for url in relay {
        arguments.extend(["--relay".to_owned(), url]);
    }
    for (set, flag) in [
        (no_relay, "--no-relay"),
        (relay_only, "--relay-only"),
        (require_hybrid, "--require-hybrid"),
        (require_peer_auth, "--require-peer-auth"),
        (share_known_peers, "--share-known-peers"),
        (discover_lan, "--discover-lan"),
        (loopback, "--loopback"),
        (advertise_name, "--advertise-name"),
    ] {
        if set {
            arguments.push(flag.to_owned());
        }
    }
    if let Some(zone) = dns_discovery {
        arguments.extend(["--dns-discovery".to_owned(), zone]);
    }
    arguments
}

/// Reads the fields of a job from the output of `launchctl print`. The
/// job's own fields are indented by one tab; nested sections by more.
fn parse_job(printed: &str) -> Job {
    let mut job = Job::default();
    for line in printed.lines() {
        let Some((key, value)) = line
            .strip_prefix('\t')
            .filter(|field| !field.starts_with(char::is_whitespace))
            .and_then(|field| field.split_once(" = "))
        else {
            continue;
        };
        match key {
            "path" => job.path = Some(PathBuf::from(value)),
            "pid" => job.pid = value.parse().ok(),
            // "(never exited)" before the first run ends.
            "last exit code" => job.last_exit = value.parse().ok(),
            _ => {}
        }
    }
    job
}

/// Runs a command and returns its stdout.
fn run(command: &mut Command) -> Result<String, Failure> {
    let program = command.get_program().to_string_lossy().into_owned();
    let action = command
        .get_args()
        .next()
        .map_or_default(|arg| arg.to_string_lossy().into_owned());
    let output = command
        .output()
        .map_err(|e| failure("service_failed", format!("{program}: {e}")))?;
    if !output.status.success() {
        return Err(launchctl_failure(&action, &output.stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn launchctl_failure(action: &str, stderr: &[u8]) -> Failure {
    let stderr = String::from_utf8_lossy(stderr);
    let reason = stderr
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no reason given")
        .trim();
    failure(
        "service_failed",
        format!("launchctl {action} failed: {}", label(reason)),
    )
}

/// Replaces the file at `path`, creating its directory.
fn write(path: &Path, content: &[u8]) -> Result<(), Failure> {
    let failed = |e: std::io::Error| failure("service_failed", format!("{}: {e}", path.display()));
    let directory = path.parent().expect("a definition has a directory");
    fs::create_dir_all(directory).map_err(failed)?;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(failed)?;
    file.write_all(content).map_err(failed)?;
    file.persist(path).map_err(|e| failed(e.error))?;
    Ok(())
}

/// Removes the file at `path`. Returns whether there was one.
fn remove(path: &Path) -> Result<bool, Failure> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(failure(
            "service_failed",
            format!("{}: {e}", path.display()),
        )),
    }
}

fn utf8(path: &Path) -> Result<String, Failure> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        failure(
            "invalid_argument",
            format!("{} is not UTF-8", path.display()),
        )
    })
}

/// 64-bit FNV-1a. The label of a state directory must not change between
/// versions, which rules out the standard library's hashers.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_of_a_printed_job() {
        let running = "gui/501/airc.daemon.0 = {\n\tactive count = 1\n\tpath = /Users/a b/Library/LaunchAgents/x.plist\n\tstate = running\n\n\tenvironment = {\n\t\tpid = 7\n\t}\n\n\truns = 1\n\tpid = 4242\n\tlast exit code = (never exited)\n}\n";
        assert_eq!(
            parse_job(running),
            Job {
                path: Some(PathBuf::from("/Users/a b/Library/LaunchAgents/x.plist")),
                pid: Some(4242),
                last_exit: None,
            }
        );
        let exited = "x = {\n\tpath = /p\n\tstate = not running\n\tlast exit code = 1\n}\n";
        assert_eq!(
            parse_job(exited),
            Job {
                path: Some(PathBuf::from("/p")),
                pid: None,
                last_exit: Some(1),
            }
        );
    }

    #[test]
    fn renders_every_run_option() {
        let args = DaemonRunArgs {
            transport: RunArgs {
                relay: vec![
                    "https://a.example".to_owned(),
                    "https://b.example".to_owned(),
                ],
                no_relay: false,
                relay_only: true,
                require_hybrid: true,
            },
            share_known_peers: true,
            discover_lan: false,
            dns_discovery: Some("zone.example".to_owned()),
            loopback: true,
            require_peer_auth: true,
            advertise_name: true,
            web_port: None,
            web_origin: None,
            restored: false,
        };
        assert_eq!(
            run_arguments(args),
            [
                "--relay",
                "https://a.example",
                "--relay",
                "https://b.example",
                "--relay-only",
                "--require-hybrid",
                "--require-peer-auth",
                "--share-known-peers",
                "--loopback",
                "--advertise-name",
                "--dns-discovery",
                "zone.example",
            ]
        );
    }

    fn sample(arguments: &[&str], level: Option<&str>) -> Result<Definition, Failure> {
        Definition::new(
            "airc.daemon.0123456789abcdef".to_owned(),
            arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect(),
            level.map(str::to_owned),
            "/Users/a & b/state/daemon.log".to_owned(),
        )
    }

    const ARGUMENTS: [&str; 8] = [
        "/Applications/AiRC.app/Contents/MacOS/airc",
        "--state-dir",
        "/Users/a & b/state",
        "--no-input",
        "--passphrase-file",
        "/p<q>",
        "daemon",
        "run",
    ];

    /// A definition of `ARGUMENTS` as builds that formatted the XML
    /// themselves wrote it.
    const EARLIER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>airc.daemon.0123456789abcdef</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>/Applications/AiRC.app/Contents/MacOS/airc</string>\n\
         \t\t<string>--state-dir</string>\n\
         \t\t<string>/Users/a &amp; b/state</string>\n\
         \t\t<string>--no-input</string>\n\
         \t\t<string>--passphrase-file</string>\n\
         \t\t<string>/p&lt;q&gt;</string>\n\
         \t\t<string>daemon</string>\n\
         \t\t<string>run</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<dict>\n\
         \t\t<key>SuccessfulExit</key>\n\
         \t\t<false/>\n\
         \t</dict>\n\
         \t<key>ExitTimeOut</key>\n\
         \t<integer>20</integer>\n\
         \t<key>StandardOutPath</key>\n\
         \t<string>/Users/a &amp; b/state/daemon.log</string>\n\
         \t<key>StandardErrorPath</key>\n\
         \t<string>/Users/a &amp; b/state/daemon.log</string>\n\
         </dict>\n\
         </plist>\n";

    #[test]
    fn a_definition_written_by_an_earlier_build_is_the_same() {
        let Ok(definition) = sample(&ARGUMENTS, None) else {
            panic!("the definition is refused");
        };
        assert!(definition.matches(EARLIER.as_bytes()));
        let Ok(written) = definition.xml() else {
            panic!("the definition is not written");
        };
        assert!(definition.matches(&written));
        let Ok(other) = sample(&ARGUMENTS[..7], None) else {
            panic!("the definition is refused");
        };
        assert!(!other.matches(EARLIER.as_bytes()));
        let Ok(logged) = sample(&ARGUMENTS, Some("debug")) else {
            panic!("the definition is refused");
        };
        assert!(!logged.matches(EARLIER.as_bytes()));
        assert!(!definition.matches(b"not a property list"));
    }

    #[test]
    fn markup_in_arguments_survives_the_definition() {
        let arguments = [
            "/Users/O'Brien/\"AiRC\" & <co>/airc",
            "--state-dir",
            "/tmp/]]> &amp; \u{e9}\u{1f600}",
        ];
        let Ok(definition) = sample(&arguments, Some("iroh=warn,airc_net=debug")) else {
            panic!("the definition is refused");
        };
        let Ok(written) = definition.xml() else {
            panic!("the definition is not written");
        };
        let Ok(value) = plist::from_bytes::<plist::Value>(&written) else {
            panic!("the definition does not parse");
        };
        let dictionary = value.as_dictionary().expect("a dictionary");
        let read: Vec<&str> = dictionary["ProgramArguments"]
            .as_array()
            .expect("an array")
            .iter()
            .filter_map(plist::Value::as_string)
            .collect();
        assert_eq!(read, arguments);
        assert_eq!(
            dictionary["EnvironmentVariables"]
                .as_dictionary()
                .and_then(|environment| environment["AIRC_LOG"].as_string()),
            Some("iroh=warn,airc_net=debug")
        );
        assert_eq!(
            dictionary["StandardErrorPath"].as_string(),
            Some("/Users/a & b/state/daemon.log")
        );
    }

    #[test]
    fn control_characters_are_refused() {
        for text in ["/a\nb", "/a\rb", "/a\u{1}b", "/a\tb", "/a\u{7f}b"] {
            let Err(refused) = sample(&["/airc", text], None) else {
                panic!("{text:?} is accepted");
            };
            assert_eq!(refused.error.code, "invalid_argument");
        }
        assert!(sample(&["/airc"], Some("debug\n")).is_err());
    }

    #[test]
    fn hashes_stably() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
