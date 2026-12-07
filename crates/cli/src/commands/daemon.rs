//! Foreground daemon lifecycle and status commands.

use airc_daemon::api::{self, Request};
use airc_daemon::state::{self, Keys, Paths};
use airc_daemon::{Options, settings};
use airc_net::iroh::Relays;
use secrecy::SecretString;
use serde_json::json;

use super::{Passphrases, Session};
use crate::args::{DaemonCommand, DaemonRunArgs, RunArgs};
use crate::output::{Failure, Output, failure, label, typed, utc};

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
            let value = session.call(Request::Status)?;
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
            let notices: String = status
                .version_notices
                .iter()
                .map(|notice| {
                    let layer = match notice.layer {
                        api::VersionLayer::Sync => "sync",
                        api::VersionLayer::Envelope => "envelope",
                    };
                    format!(
                        "\n{} (endpoint {}, {layer} version {}, seen {} times)",
                        notice.update_message(),
                        notice.peer,
                        notice.version,
                        notice.count
                    )
                })
                .collect();
            Ok(Output {
                plain: None,
                text: format!(
                    "Identity:  {}\nContact:   {}\nEndpoint:  {}\nAddress:   {}\nRelays:    {relays}{connected}\nChannels:  {}\nPID:       {}\nBuild:     {build}{}{notices}",
                    status.identity,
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
            Keys::public(paths)?;
            settings::Daemon::load(paths).map_err(settings_failure)?;
            airc_daemon::check_owner_contacts(paths)
                .map_err(|error| failure("invalid_settings", error.to_string()))?;
            state::Saved::load(paths)?;
            state::Profile::load(paths)?;
            state::SubStore::validate(paths)?;
            let journal = state::Journal::rehearse(paths)?;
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
            value: session.call(Request::Stop)?,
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
    let settings::Daemon {
        version: _,
        relays,
        direct,
        share_known_peers,
        discover_lan,
        dns_discovery,
    } = daemon_settings(paths, args)?;
    let options = Options {
        paths: paths.clone(),
        relays,
        direct,
        require_hybrid,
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
        .block_on(airc_daemon::run(options, || {
            eprintln!("airc: daemon running for {dir}");
        }))
        .map_err(|e| {
            let code = match &e {
                airc_daemon::Error::Running(_) => "daemon_already_running",
                airc_daemon::Error::OwnerContacts(_) => "invalid_settings",
                airc_daemon::Error::State(state::Error::Uninitialized(_)) => "not_initialized",
                airc_daemon::Error::State(state::Error::CredentialStore(_)) => "keyring",
                airc_daemon::Error::State(state::Error::Passphrase) => "wrong_passphrase",
                airc_daemon::Error::State(state::Error::Locked(_)) => "keys_locked",
                _ => "daemon_failed",
            };
            failure(code, e.to_string())
        })?;
    Ok(Output {
        plain: None,
        value: json!({}),
        text: "Daemon stopped".to_owned(),
    })
}

/// The settings of `daemon.yaml` with each option given taking the place
/// of its setting.
fn daemon_settings(paths: &Paths, args: DaemonRunArgs) -> Result<settings::Daemon, Failure> {
    let mut settings = settings::Daemon::open(paths).map_err(settings_failure)?;
    let DaemonRunArgs {
        transport:
            RunArgs {
                relay,
                no_relay,
                relay_only,
                require_hybrid: _,
            },
        share_known_peers,
        discover_lan,
        dns_discovery,
        loopback: _,
    } = args;
    if no_relay {
        // Without a relay only direct paths remain.
        settings.relays = Relays::Disabled;
        settings.direct = true;
    } else if !relay.is_empty() {
        settings.relays = Relays::Custom(relay);
    }
    if relay_only {
        settings.direct = false;
    }
    settings.share_known_peers |= share_known_peers;
    settings.discover_lan |= discover_lan;
    if dns_discovery.is_some() {
        settings.dns_discovery = dns_discovery;
    }
    settings.check().map_err(|reason| {
        failure(
            "invalid_settings",
            format!(
                "the options and {} do not combine: {reason}",
                paths.settings().display()
            ),
        )
    })?;
    Ok(settings)
}

fn settings_failure(error: state::Error) -> Failure {
    match error {
        state::Error::NewerVersion { .. } => failure("invalid_settings", error.to_string()),
        _ => error.into(),
    }
}
