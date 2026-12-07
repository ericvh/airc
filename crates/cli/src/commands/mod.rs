//! Dispatch for commands that use the local state directory.

use airc_daemon::api::{self, Request};
use airc_daemon::client::Client;
use airc_daemon::state::Paths;
use serde_json::Value;

use crate::args::{AgentCommand, Cli, CodexCommand, Command};
use crate::output::{CommandOutput, Failure, Mode, Output};
use crate::{profile, quorum, service, skills};

mod activity;
mod batch;
mod channels;
mod daemon;
mod identity;
mod leases;
mod mailbox;
mod message;
mod passphrases;
mod peers;
mod subchannels;
mod subidentities;
mod task;

use passphrases::Passphrases;

/// Sends daemon and mailbox diagnostics to stderr at the level in `AIRC_LOG`.
fn init_service_diagnostics() {
    let level = std::env::var("AIRC_LOG")
        .ok()
        .and_then(|level| level.parse().ok())
        .unwrap_or(tracing_subscriber::filter::LevelFilter::WARN);
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(level)
        .try_init();
}

/// Access to the selected daemon, including the identity used on each call.
struct Session {
    paths: Paths,
    acting: Option<String>,
}

impl Session {
    fn connect(&self) -> Result<Client, Failure> {
        Ok(Client::connect(&self.paths)?.acting(self.acting.clone()))
    }

    fn call(&self, request: Request) -> Result<Value, Failure> {
        Ok(self.connect()?.call(&request)?)
    }
}

pub(crate) fn execute(cli: Cli, mode: Mode) -> Result<CommandOutput, Failure> {
    let host = match &cli.command {
        Command::Claude(AgentCommand::Init) => Some(skills::Host::Claude),
        Command::Codex(CodexCommand::Init) => Some(skills::Host::Codex),
        _ => None,
    };
    if let Some(host) = host {
        return skills::install(host, cli.state_dir).map(CommandOutput::Buffered);
    }
    let session = Session {
        paths: Paths::resolve(cli.state_dir)?,
        acting: cli.acting,
    };
    let input = Passphrases {
        file: cli.passphrase_file,
        no_input: cli.no_input,
    };
    let call = |request| session.call(request);
    let output = match cli.command {
        Command::Init {
            protect,
            credential_store,
            suite,
        } => identity::init(protect, credential_store, suite, &session.paths, &input),
        Command::Identity(command) => identity::execute(command, &session, &input),
        Command::Daemon(command) => daemon::execute(command, &session, &input),
        Command::Service(command) => {
            service::execute(&session.paths, command, || input.unattended(&session.paths))
        }
        Command::Peer(command) => peers::execute(command, &session),
        Command::Channel(command) => channels::execute(command, &session),
        Command::Mailbox(command) => return mailbox::execute(command, &session, mode),
        Command::Subchannel(command) => subchannels::execute(command, &session),
        Command::Message(command) => return message::execute(command, &session, mode),
        Command::Activity(command) => activity::execute(command, &session),
        Command::Task(command) => return task::execute(command, &session, mode),
        Command::Contract(command) => leases::contract(command, &session),
        Command::Lease(command) => leases::lease(command, &session),
        Command::Vote(command) => quorum::vote(command, call),
        Command::Quorum(command) => quorum::quorum(command, call),
        Command::Card(command) => profile::card(command, call),
        Command::Sub(command) => return subidentities::execute(command, &session),
        Command::Status(command) => profile::status(command, call),
        Command::Profile(command) => profile::profile(command, call),
        Command::Claude(_)
        | Command::Codex(_)
        | Command::Mcp { .. }
        | Command::Completions { .. }
        | Command::Man => {
            unreachable!("handled before a result is formed")
        }
        Command::Schema => {
            let value = api::schema();
            Ok(Output {
                plain: None,
                text: serde_json::to_string_pretty(&value).expect("schema serializes"),
                value,
            })
        }
    }?;
    Ok(CommandOutput::Buffered(output))
}
