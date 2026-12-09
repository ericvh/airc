//! Foreground mailbox service and channel authorization.

use std::process::ExitCode;

use airc_api::api::Request;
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
            transport,
        } => {
            let paths = session.paths.clone();
            return run_mailbox(paths, channel, peer, max_storage, transport, mode);
        }
        MailboxCommand::Status => return status(&session.paths),
        MailboxCommand::Allow(scope) => (scope, true),
        MailboxCommand::Remove(scope) => (scope, false),
    };
    written(
        if enabled {
            "Authorized mailbox with"
        } else {
            "Removed mailbox with"
        },
        session.call(Request::MailboxSet {
            channel: scope.channel,
            addr: scope.addr,
            enabled,
            idem: scope.idem.idem,
        })?,
    )
    .map(CommandOutput::Buffered)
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

fn run_mailbox(
    paths: Paths,
    channels: Vec<String>,
    peers: Vec<String>,
    max_storage: u64,
    args: RunArgs,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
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
