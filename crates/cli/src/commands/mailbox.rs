//! Foreground mailbox service and channel authorization.

use std::process::ExitCode;

use airc_api::api::{Request, op};
use airc_api::text;
use airc_net::Relays;
use airc_state::Paths;
use serde_json::json;

use super::Session;
use crate::args::{MailboxCommand, RunArgs};
use crate::output::{CommandOutput, Failure, Mode, Output, failure, json_result, written};

pub(super) fn execute(
    command: MailboxCommand,
    session: &Session,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let (scope, enabled) = match command {
        MailboxCommand::Run {
            channel,
            peer,
            max_storage,
            metrics_listen,
            push_gateway,
            transport,
        } => {
            let service = Service {
                channels: channel,
                peers: peer,
                max_storage,
                metrics_listen,
                push_gateway,
            };
            return run_mailbox(session.paths.clone(), service, transport, mode);
        }
        MailboxCommand::Status => return status(&session.paths),
        MailboxCommand::Allow(scope) => (scope, true),
        MailboxCommand::Remove(scope) => (scope, false),
        MailboxCommand::Register { channel, addr, key } => {
            return registration(session, channel, addr, Some(key));
        }
        MailboxCommand::Withdraw { channel, addr } => {
            return registration(session, channel, addr, None);
        }
        MailboxCommand::Retry { channel, addr } => {
            let value = session.call(Request::MailboxRetry(op::MailboxRetry { channel, addr }))?;
            return Ok(CommandOutput::Buffered(Output::single(
                value,
                String::new(),
                "Mailbox sync requested".to_owned(),
            )));
        }
        MailboxCommand::List => return registrations(session),
    };
    written(
        if enabled {
            "Authorized mailbox with"
        } else {
            "Removed mailbox with"
        },
        session.call(Request::MailboxSet(op::MailboxSet {
            channel: scope.channel,
            addr: scope.addr,
            enabled,
            idem: scope.idem.idem,
        }))?,
    )
    .map(CommandOutput::Buffered)
}

fn registration(
    session: &Session,
    channel: String,
    addr: String,
    key: Option<String>,
) -> Result<CommandOutput, Failure> {
    let status = if key.is_some() {
        "Registered mailbox"
    } else {
        "Withdrew mailbox registration"
    };
    let value = session.call(Request::MailboxRegister(op::MailboxRegister {
        channel,
        addr,
        key,
    }))?;
    Ok(CommandOutput::Buffered(Output::single(
        value,
        String::new(),
        status.to_owned(),
    )))
}

fn registrations(session: &Session) -> Result<CommandOutput, Failure> {
    use crate::output::{label, typed, yes};
    let value = session.call(Request::MailboxList)?;
    let list: airc_api::api::MailboxRegistrations = typed(&value)?;
    Ok(CommandOutput::Buffered(Output::listing(
        value,
        &list.registrations,
        |item| {
            vec![
                item.channel.clone(),
                item.endpoint.clone(),
                item.sponsor.clone(),
                yes(item.active).to_owned(),
                yes(item.connected).to_owned(),
            ]
        },
        |item| {
            let summary = format!(
                "{}  {}  {}  {}  {}",
                item.channel,
                item.endpoint,
                label(item.sponsor_name.as_deref().unwrap_or(&item.sponsor)),
                if item.active { "Active" } else { "Revoked" },
                if item.connected {
                    "Connected"
                } else {
                    "Offline"
                }
            );
            if let Some(stats) = &item.statistics {
                format!(
                    "{summary}\n  Reported {} ms · last sync {} ms · {} envelopes · {} ciphertext bytes · {} received · {} offered{}{}",
                    stats.reported_ms,
                    stats.last_sync_ms,
                    stats.retained_envelopes,
                    stats.ciphertext_bytes,
                    stats.received_envelopes,
                    stats.offered_envelopes,
                    if stats.stalled {
                        " · Storage stalled"
                    } else {
                        ""
                    },
                    if stats.stale { " · Stale" } else { "" },
                )
            } else {
                summary
            }
        },
        Some("No mailbox registrations."),
    )))
}

/// The relays and direct paths of the options over the defaults of
/// `daemon.yaml`. The mailbox reads no settings file.
fn transport_options(args: RunArgs) -> (Relays, bool) {
    let mut settings = airc_state::settings::Daemon::default();
    settings.apply_relay_flags(args.relay_flags());
    super::warn_unusual_relays(&settings);
    (settings.relays, settings.direct)
}

/// `mailbox status`: the endpoint and peer authentication key to pin, and
/// the storage against the ceiling.
fn status(paths: &Paths) -> Result<CommandOutput, Failure> {
    let status =
        airc_mailbox::status(paths).map_err(|e| failure("mailbox_failed", e.to_string()))?;
    let endpoint = text::peer(&status.endpoint);
    let key = status.peer_auth_key.to_string();
    let value = json!({
        "endpoint": endpoint,
        "peer_auth_key": key,
        "running": status.running,
        "storage_bytes": status.storage_bytes,
        "max_storage_bytes": status.max_storage_bytes,
        "stalled_since_ms": status.stalled_since_ms,
    });
    let mut text = format!(
        "Endpoint {endpoint}\nPeer authentication key {key}\n{}\nStorage {} bytes",
        if status.running {
            "Running"
        } else {
            "Not running"
        },
        status.storage_bytes,
    );
    if let Some(max) = status.max_storage_bytes {
        text.push_str(&format!(" of at most {max}"));
    }
    if let Some(since) = status.stalled_since_ms {
        text.push_str(&format!(
            "\nNew entries refused since {since}: the storage ceiling is reached"
        ));
    }
    let optional = |value: Option<u64>| value.map_or_else(|| "-".to_owned(), |v| v.to_string());
    let plain = [
        endpoint,
        key,
        status.running.to_string(),
        status.storage_bytes.to_string(),
        optional(status.max_storage_bytes),
        optional(status.stalled_since_ms),
    ]
    .join("\t");
    Ok(CommandOutput::Buffered(Output::single(value, plain, text)))
}

/// What `mailbox run` serves, as given on the command line.
struct Service {
    channels: Vec<String>,
    peers: Vec<String>,
    max_storage: u64,
    metrics_listen: Option<std::net::SocketAddr>,
    push_gateway: Option<String>,
}

fn run_mailbox(
    paths: Paths,
    service: Service,
    args: RunArgs,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let Service {
        channels,
        peers,
        max_storage,
        metrics_listen,
        push_gateway,
    } = service;
    let channels = channels
        .iter()
        .map(|token| {
            text::parse_channel(token)
                .ok_or_else(|| failure("invalid_argument", "invalid channel token"))
        })
        .collect::<Result<_, _>>()?;
    let peers = peers
        .iter()
        .map(|token| {
            text::parse_peer_addr(token)
                .ok_or_else(|| failure("invalid_argument", "invalid peer address"))
        })
        .collect::<Result<_, _>>()?;
    let require_hybrid = args.require_hybrid;
    let (relays, direct) = transport_options(args);
    let options = airc_mailbox::Options {
        paths,
        channels,
        peers,
        relays,
        direct,
        require_hybrid,
        max_storage,
        metrics_listen,
        push_gateway,
    };
    super::init_service_diagnostics();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    runtime
        .block_on(airc_mailbox::run(options, |ready| {
            let endpoint = text::peer(&ready.addr.peer);
            let addr = text::peer_addr(&ready.addr);
            let key = ready.peer_auth_key.to_string();
            match mode {
                Mode::Json => println!(
                    "{}",
                    json_result(Ok(&json!({
                        "addr": addr,
                        "endpoint": endpoint,
                        "peer_auth_key": key,
                    })))
                ),
                Mode::Plain => println!("{addr}"),
                Mode::Text => {
                    println!("Mailbox address {addr}");
                    println!("Endpoint {endpoint}, peer authentication key {key}");
                }
                Mode::Quiet => {}
            }
        }))
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    Ok(CommandOutput::Streamed(ExitCode::SUCCESS))
}
