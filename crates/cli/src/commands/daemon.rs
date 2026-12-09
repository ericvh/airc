//! Foreground daemon lifecycle and status commands.

use airc_api::api::{self, Request};
use airc_daemon::Options;
use airc_daemon::state;
use airc_state::Paths;
use airc_state::settings;
use secrecy::SecretString;
use serde_json::json;

use super::{Passphrases, Session};
use crate::args::{DaemonCommand, DaemonRunArgs};
use crate::output::{Failure, Output, failure, label, printable, typed, utc};

pub(super) fn execute(
    command: DaemonCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    let paths = &session.paths;
    match command {
        DaemonCommand::Run(args) => {
            let passphrase = input.unlock(paths)?;
            run_daemon(paths, args, passphrase)
        }
        DaemonCommand::Changes { after, wait } => {
            let value = session.call(Request::Changes {
                after,
                wait_ms: wait.saturating_mul(1000),
            })?;
            let changes: api::Changes = typed(&value)?;
            Ok(Output {
                plain: Some(changes.generation.to_string()),
                text: format!("Change counter: {}", changes.generation),
                value,
            })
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
            Ok(Output {
                plain: None,
                text: format!(
                    "Identity:  {}{}\nContact:   {}\nEndpoint:  {}\nAddress:   {}\nRelays:    {relays}{connected}\nChannels:  {}\nPID:       {}\nBuild:     {build}{}{notices}",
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
            Ok(Output {
                plain: Some(
                    if journal.backup.is_some() {
                        "upgrade"
                    } else {
                        "ok"
                    }
                    .to_owned(),
                ),
                text: format!("Local file formats checked\nJournal: {line}"),
                value: json!({
                    "journal_version": journal.found,
                    "reads_version": journal.reads,
                    "upgrade": journal.backup.is_some(),
                    "backup": journal.backup,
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

fn run_daemon(
    paths: &Paths,
    args: DaemonRunArgs,
    passphrase: Option<SecretString>,
) -> Result<Output, Failure> {
    super::init_service_diagnostics();
    let loopback = args.loopback;
    let require_hybrid = args.transport.require_hybrid;
    let require_peer_auth = args.require_peer_auth;
    let settings::DaemonFile {
        network:
            settings::Daemon {
                version: _,
                relays,
                direct,
                share_known_peers,
                discover_lan,
                dns_discovery,
            },
        advertise_name,
    } = daemon_settings(paths, args)?;
    let options = Options {
        paths: paths.clone(),
        relays,
        direct,
        require_hybrid,
        require_peer_auth,
        share_known_peers,
        discover_lan,
        dns_discovery,
        passphrase,
        loopback,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("daemon_failed", e.to_string()))?;
    let dir = paths.dir.display().to_string();
    runtime
        .block_on(airc_daemon::run_advertising(
            options,
            advertise_name,
            || {
                eprintln!("airc: daemon running for {dir}");
            },
        ))
        .map_err(|e| failure(e.code(), e.to_string()))?;
    Ok(Output {
        plain: None,
        value: json!({}),
        text: "Daemon stopped".to_owned(),
    })
}

/// The settings of `daemon.yaml` with each option given taking the place
/// of its setting.
fn daemon_settings(paths: &Paths, args: DaemonRunArgs) -> Result<settings::DaemonFile, Failure> {
    let mut file = settings::DaemonFile::open(paths).map_err(settings_failure)?;
    args.apply(&mut file);
    file.network.check().map_err(|reason| {
        failure(
            "invalid_settings",
            format!(
                "the options and {} do not combine: {reason}",
                paths.settings().display()
            ),
        )
    })?;
    super::warn_unusual_relays(&file.network);
    Ok(file)
}

fn settings_failure(error: state::Error) -> Failure {
    match error {
        state::Error::NewerVersion { .. } => failure("invalid_settings", error.to_string()),
        _ => error.into(),
    }
}
