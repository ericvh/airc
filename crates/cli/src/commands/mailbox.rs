//! Foreground mailbox service and channel authorization.

use std::process::ExitCode;

use airc_api::api::Request;
use airc_api::text;
use airc_net::Relays;
use airc_state::Paths;
use serde_json::json;

use super::Session;
use crate::args::{MailboxCommand, RunArgs};
use crate::output::{CommandOutput, Failure, Mode, failure, json_result, written};

pub(super) fn execute(
    command: MailboxCommand,
    session: &Session,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let (scope, enabled) = match command {
        MailboxCommand::Run {
            channel,
            peer,
            transport,
        } => {
            return run_mailbox(session.paths.clone(), channel, peer, transport, mode);
        }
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

fn run_mailbox(
    paths: Paths,
    channels: Vec<String>,
    peers: Vec<String>,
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
    };
    super::init_service_diagnostics();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    runtime
        .block_on(airc_mailbox::run(options, |addr| {
            let addr = text::peer_addr(&addr);
            match mode {
                Mode::Json => println!("{}", json_result(Ok(&json!({ "addr": addr })))),
                Mode::Plain => println!("{addr}"),
                Mode::Text => println!("Mailbox address {addr}"),
                Mode::Quiet => {}
            }
        }))
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    Ok(CommandOutput::Streamed(ExitCode::SUCCESS))
}
