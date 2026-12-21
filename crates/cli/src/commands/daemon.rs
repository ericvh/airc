//! Daemon lifecycle and status commands.

#[cfg(unix)]
mod background;

use airc_api::api::{self, Request};
use std::process::ExitCode;

use airc_daemon::state;
use airc_daemon::{Ended, Options, ProgramCheck};
use airc_state::settings::{self, SettingsFile};
use airc_state::{Paths, files};
use secrecy::SecretString;
use serde_json::json;

use super::{Passphrases, Session};
use crate::args::{DaemonCommand, DaemonRunArgs};
use crate::output::{CommandOutput, Failure, Output, failure, label, printable, typed, utc};

/// Exit status of a service daemon that accepted a replaced program file
/// (`EX_TEMPFAIL`): launchd starts the program file again.
const RESTART_STATUS: u8 = 75;

pub(super) fn execute(
    command: DaemonCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<CommandOutput, Failure> {
    let paths = &session.paths;
    match command {
        DaemonCommand::Run {
            options,
            #[cfg(unix)]
            daemonize,
        } => {
            let start = |ready: &dyn Fn()| {
                // Read the program file's identity before anything slow.
                let program = program_check(paths);
                let passphrase = input.unlock(paths)?;
                run_daemon(paths, options, passphrase, program, ready)
            };
            #[cfg(unix)]
            if daemonize {
                return background::run(start);
            }
            start(&|| eprintln!("airc: daemon running for {}", paths.dir.display()))
        }
        command => report(command, session).map(CommandOutput::Buffered),
    }
}

fn report(command: DaemonCommand, session: &Session) -> Result<Output, Failure> {
    let paths = &session.paths;
    match command {
        DaemonCommand::Run { .. } => unreachable!("handled by execute"),
        DaemonCommand::Changes { after, wait } => {
            let value = session.call(Request::Changes(api::op::Changes {
                after,
                wait_ms: wait.saturating_mul(1000),
            }))?;
            let changes: api::Changes = typed(&value)?;
            Ok(Output::single(
                value,
                changes.generation.to_string(),
                format!("Change counter: {}", changes.generation),
            ))
        }
        DaemonCommand::Activity {
            after,
            participants,
        } => {
            let value = session.call(Request::DaemonActivity(api::op::DaemonActivity {
                after,
                participants: participants.then(api::ParticipantActivityScope::default),
            }))?;
            let page: api::DaemonActivity = typed(&value)?;
            let lines = page
                .events
                .iter()
                .map(|event| {
                    let what = match &event.event {
                        api::DaemonEventKind::Recorded {
                            record, message, ..
                        } => format!(
                            "recorded {} {}",
                            printable(record),
                            printable(message.as_deref().unwrap_or("-"))
                        ),
                        api::DaemonEventKind::Received(packet)
                        | api::DaemonEventKind::Sending(packet) => {
                            let direction =
                                if matches!(event.event, api::DaemonEventKind::Received(_)) {
                                    "received"
                                } else {
                                    "sending"
                                };
                            format!(
                                "{direction} {} {} {} B",
                                printable(&packet.peer),
                                printable(&packet.frame),
                                packet.bytes
                            )
                        }
                        api::DaemonEventKind::Finished { sending, success } => format!(
                            "finished {sending} {}",
                            if *success { "sent" } else { "failed" }
                        ),
                    };
                    format!("{} {} {}", event.sequence, event.at_ms, what)
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(Output::single(
                value,
                lines.clone(),
                if lines.is_empty() {
                    "No recent activity.".into()
                } else {
                    lines
                },
            ))
        }
        DaemonCommand::Status => {
            let value = session.call_any_version(Request::Status)?;
            let status: api::Status = typed(&value)?;
            let relays = if status.relays.is_empty() {
                "none".to_owned()
            } else {
                status.relays.join(", ")
            };
            let connected = if status.sub.is_none() {
                format!("\nConnected: {} peers", status.connected)
            } else {
                String::new()
            };
            let build = status.release.as_ref().map_or_else(
                || "unreported".into(),
                |release| {
                    format!(
                        "{} (sync {}, max envelope {})",
                        label(&release.version),
                        release.sync,
                        release.envelope
                    )
                },
            );
            let notices = status
                .version_notices
                .iter()
                .fold(String::new(), |mut out, notice| {
                    use std::fmt::Write;
                    let layer = match notice.layer {
                        api::VersionLayer::Sync => "sync",
                        api::VersionLayer::Envelope => "envelope",
                    };
                    let _ = write!(
                        out,
                        "\n{} (endpoint {}, {layer} version {}, seen {} times)",
                        notice.update_message(),
                        notice.peer,
                        notice.version,
                        notice.count
                    );
                    out
                });
            let notices = status
                .suite_notices
                .iter()
                .fold(notices, |mut out, notice| {
                    use std::fmt::Write;
                    let _ = write!(
                        out,
                        "\n{} (channel {}, successor {}, suite {}, endpoint {}, offered {} times)",
                        notice.update_message(),
                        notice.channel,
                        notice.successor,
                        notice.suite,
                        notice.peer,
                        notice.count
                    );
                    out
                });
            let restart = status
                .restart_needed
                .as_ref()
                .map_or_else(String::new, |restart| {
                    format!(
                        "\nRestart:   needed to run {} from {}",
                        label(&restart.version),
                        label(&restart.program)
                    )
                });
            let signing = status
                .signing_hold
                .as_ref()
                .map_or_else(String::new, |hold| {
                    format!(
                        "\nSigning:   held ({}) in {} channels until peers show the latest entries; see `airc daemon release-signing`",
                        hold.reason,
                        hold.held
                            .iter()
                            .map(|held| &held.channel)
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                    )
                });
            Ok(Output {
                plain: None,
                text: format!(
                    "Identity:  {}{}\nContact:   {}\nEndpoint:  {}\nAddress:   {}\nRelays:    {relays}{connected}\nChannels:  {}\nPID:       {}\nBuild:     {build}{restart}{signing}{}{notices}",
                    status.identity,
                    status
                        .name
                        .as_deref()
                        .map_or_else(String::new, |name| format!("  {}", printable(name))),
                    status.contact,
                    status.endpoint,
                    status.addr,
                    status.channels,
                    status.pid,
                    status.sub.as_ref().map_or_else(String::new, |sub| format!(
                        "\nSub of:    {}\nChannel:   {}\nExpires:   {} (in {} s, unless renewed by its issuer)",
                        sub.issuer,
                        sub.channel,
                        utc(sub.expires_ms),
                        sub.remaining_ms / 1000
                    ))
                ),
                value,
            })
        }
        DaemonCommand::Check => {
            let journal = airc_daemon::check(paths)
                .map_err(|error| failure(error.code(), error.to_string()))?;
            let line = match (journal.found, &journal.backup) {
                (None, _) => "none yet".to_owned(),
                (Some(found), Some(backup)) => format!(
                    "format version {found}; the next start upgrades it to {} and keeps a \
                     copy as {backup}",
                    journal.reads
                ),
                (Some(found), None) => format!("format version {found}"),
            };
            let mut output = Output::single(
                json!({
                    "journal_version": journal.found,
                    "reads_version": journal.reads,
                    "upgrade": journal.backup.is_some(),
                    "backup": journal.backup,
                }),
                if journal.backup.is_some() {
                    "upgrade"
                } else {
                    "ok"
                }
                .to_owned(),
                format!("Local file formats checked\nJournal: {line}"),
            );
            report_temporary_files(
                &mut output,
                &paths.dir,
                files::parent(&paths.gui_settings()),
            );
            Ok(output)
        }
        DaemonCommand::ReleaseSigning { channel } => {
            let value =
                session.call(Request::SigningRelease(api::op::SigningRelease { channel }))?;
            let release: api::SigningRelease = typed(&value)?;
            let mut text = if release.ended {
                "Signing hold ended".to_owned()
            } else {
                "Signing hold continues for other channels and migration votes".to_owned()
            };
            for held in &release.released {
                text.push_str(&format!(
                    "\nReleased:  {} in {}",
                    held.identity, held.channel
                ));
            }
            Ok(Output {
                plain: Some(if release.ended { "ended" } else { "held" }.to_owned()),
                text,
                value,
            })
        }
        DaemonCommand::Backup { to } => {
            let (files, journal_version) = match airc_daemon::backup(paths, &to) {
                Ok(made) => (made.files, made.journal_version),
                Err(airc_daemon::BackupError::Running) => {
                    let destination = std::path::absolute(&to).map_err(api::Error::internal)?;
                    let value = session.call(Request::DaemonBackup(api::op::DaemonBackup {
                        to: api::BackupPath::from_path(&destination),
                    }))?;
                    let made: api::Backup = typed(&value)?;
                    (made.files, made.journal_version)
                }
                Err(error) => return Err(error.api().into()),
            };
            let dir = to.display().to_string();
            let journal = journal_version.map_or_else(
                || "none yet".to_owned(),
                |found| format!("format version {found}"),
            );
            Ok(Output {
                plain: Some(dir.clone()),
                text: format!(
                    "Backed up {} to {dir}\nFiles:   {}\nJournal: {journal}",
                    paths.dir.display(),
                    files.len()
                ),
                value: json!({
                    "dir": dir,
                    "files": files,
                    "journal_version": journal_version,
                }),
            })
        }
        DaemonCommand::Stop => Ok(Output {
            plain: None,
            value: session.call_any_version(Request::Stop)?,
            text: "Daemon stopping".to_owned(),
        }),
    }
}

// A directory listing is advisory. A failed scan must not prevent the
// service from validating a replacement program against its journal.
fn report_temporary_files(
    output: &mut Output,
    state: &std::path::Path,
    settings: &std::path::Path,
) {
    let mut found = false;
    let separate = (state != settings).then_some(("settings", settings));
    for (location, dir) in std::iter::once(("state", state)).chain(separate) {
        match files::temporary_files(dir) {
            Ok(names) if names.is_empty() => {}
            Ok(names) => {
                found = true;
                output.text.push_str(&format!(
                    "\nTemporary files in the {location} directory: {}",
                    names.join(", ")
                ));
                output.value["temporary_files"][location] = json!(names);
            }
            Err(_) => {
                output.text.push_str(&format!(
                    "\nCould not check the {location} directory for temporary files."
                ));
                output.value["temporary_files"][location] = serde_json::Value::Null;
            }
        }
    }
    if found {
        output.text.push_str(
            "\nThese files may still be in use. Stop writers and verify ownership before cleanup.",
        );
    }
}

fn run_daemon(
    paths: &Paths,
    args: DaemonRunArgs,
    passphrase: Option<SecretString>,
    program: Option<ProgramCheck>,
    ready: &dyn Fn(),
) -> Result<CommandOutput, Failure> {
    super::init_service_diagnostics();
    let loopback = args.loopback;
    let require_hybrid = args.transport.require_hybrid;
    let require_peer_auth = args.require_peer_auth;
    let web = args.web_port.zip(args.web_origin.clone());
    let restored = args.restored;
    let settings::Daemon {
        version: _,
        relays,
        direct,
        share_known_peers,
        discover_lan,
        dns_discovery,
        advertise_name,
        peer_retry_max_secs,
    } = daemon_settings(paths, args)?;
    let options = Options {
        paths: paths.clone(),
        local_registry: None,
        relays,
        direct,
        require_hybrid,
        require_peer_auth,
        share_known_peers,
        discover_lan,
        dns_discovery,
        passphrase,
        loopback,
        advertise_name,
        peer_retry_max_secs,
        restored,
        program_check: program,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("daemon_failed", e.to_string()))?;
    let ended = runtime
        .block_on(airc_daemon::run_with_browser(options, web, ready))
        .map_err(|e| failure(e.code(), e.to_string()))?;
    match ended {
        Ended::Stopped => Ok(CommandOutput::Buffered(Output {
            plain: None,
            value: json!({}),
            text: "Daemon stopped".to_owned(),
        })),
        Ended::RestartNeeded(replacement) => {
            eprintln!(
                "airc: daemon restarting to run {} from {}",
                label(&replacement.version),
                label(&replacement.program)
            );
            Ok(CommandOutput::Streamed(ExitCode::from(RESTART_STATUS)))
        }
    }
}

/// How the daemon follows its program file: the path this process was
/// started from, and whether it runs as the launchd service of `paths`.
/// `None` when the path is unknown.
fn program_check(paths: &Paths) -> Option<ProgramCheck> {
    let program = std::env::current_exe()
        .and_then(std::path::absolute)
        .inspect_err(|error| {
            eprintln!("airc: the program file is unknown, so updates are not followed: {error}");
        })
        .ok()?;
    let check = ProgramCheck::new(program, crate::service::runs_as_service(paths));
    // Test builds take shorter times from the process tests.
    #[cfg(debug_assertions)]
    let check = test_times(check);
    Some(check)
}

/// `check` with the interval and the drain limit, in milliseconds, of
/// `$AIRC_TEST_PROGRAM_CHECK_MS` and `$AIRC_TEST_PROGRAM_DRAIN_MS`.
#[cfg(debug_assertions)]
fn test_times(mut check: ProgramCheck) -> ProgramCheck {
    let milliseconds = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map(std::time::Duration::from_millis)
    };
    if let Some(interval) = milliseconds("AIRC_TEST_PROGRAM_CHECK_MS") {
        check.interval = interval;
    }
    if let Some(drain) = milliseconds("AIRC_TEST_PROGRAM_DRAIN_MS") {
        check.drain = drain;
    }
    check
}

/// The settings of `daemon.yaml` with each option given taking the place
/// of its setting.
fn daemon_settings(paths: &Paths, args: DaemonRunArgs) -> Result<settings::Daemon, Failure> {
    let mut settings = settings::Daemon::open(paths).map_err(settings_failure)?;
    args.apply(&mut settings);
    settings.check().map_err(|reason| {
        failure(
            "invalid_settings",
            format!(
                "the options and {} do not combine: {reason}",
                paths.settings().display()
            ),
        )
    })?;
    super::warn_unusual_relays(&settings);
    Ok(settings)
}

fn settings_failure(error: state::Error) -> Failure {
    match error {
        state::Error::NewerVersion { .. } => failure("invalid_settings", error.to_string()),
        _ => error.into(),
    }
}

#[test]
fn temporary_file_reports_distinguish_a_separate_settings_directory_and_a_failed_scan() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings");
    std::fs::create_dir(&settings).unwrap();
    std::fs::write(settings.join(".tmpABC123"), b"partial").unwrap();
    let mut output = Output::single(json!({}), "ok".into(), String::new());
    report_temporary_files(&mut output, dir.path(), &settings);
    assert_eq!(
        output.value,
        json!({"temporary_files": {"settings":[".tmpABC123"]}})
    );

    let mut output = Output::single(json!({}), "ok".into(), String::new());
    report_temporary_files(&mut output, dir.path(), &settings.join(".tmpABC123"));
    assert_eq!(output.value, json!({"temporary_files": {"settings":null}}));
    assert!(
        output
            .text
            .contains("Could not check the settings directory")
    );
    assert_eq!(output.plain.as_deref(), Some("ok"));
}
