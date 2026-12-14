//! Dispatch for commands that use the local state directory.

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_state::Paths;
use serde_json::Value;

use crate::args::{AgentCommand, Cli, CodexCommand, Command};
use crate::output::{CommandOutput, Failure, Mode, Output};
use crate::{service, skills};

mod activity;
mod admission;
mod batch;
mod channels;
mod daemon;
mod identity;
mod ignores;
mod leases;
mod lifecycle;
mod mailbox;
mod message;
mod migration;
mod mutes;
mod owner;
mod passphrases;
mod peers;
mod profile;
mod quorum;
mod subchannels;
mod subidentities;
mod task;
mod update;
mod web;

use passphrases::Passphrases;

/// Sends daemon and mailbox diagnostics to stderr at the levels in
/// `AIRC_LOG`.
fn init_service_diagnostics() {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let filter = match std::env::var("AIRC_LOG") {
        Ok(value) if !value.is_empty() => log_filter(&value).unwrap_or_else(|| {
            eprintln!(
                "airc: AIRC_LOG={} is not a level or a list of TARGET=LEVEL; using warn",
                crate::output::printable(&value)
            );
            log_filter("warn").unwrap_or_default()
        }),
        _ => log_filter("warn").unwrap_or_default(),
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
        .finish()
        .with(filter)
        .try_init();
}

/// The filter that `AIRC_LOG` names: comma-separated directives, each a
/// level or `TARGET=LEVEL`. Targets that no directive names log at the bare
/// level, or at `warn` without one. `None` when a directive is not of
/// either form.
fn log_filter(value: &str) -> Option<tracing_subscriber::filter::Targets> {
    use tracing_subscriber::filter::{LevelFilter, Targets};

    // `Targets` reads a bare word as a target enabled at every level, which
    // would accept a misspelt level.
    let bare_levels = value
        .split(',')
        .filter(|directive| !directive.contains('='))
        .all(|directive| directive.trim().parse::<LevelFilter>().is_ok());
    if !bare_levels {
        return None;
    }
    let targets: Targets = value.parse().ok()?;
    Some(match targets.default_level() {
        Some(_) => targets,
        None => targets.with_default(LevelFilter::WARN),
    })
}

/// Reports on standard error each relay entry that is not an `http` or
/// `https` URL with a host. Such an entry is used as earlier builds used it.
fn warn_unusual_relays(settings: &airc_state::settings::Daemon) {
    for url in settings.unusual_relays() {
        eprintln!(
            "airc: warning: relay {} is not an http or https URL with a host",
            crate::output::label(url)
        );
    }
}

/// Access to the selected daemon, including the identity used on each call.
struct Session {
    paths: Paths,
    acting: Option<String>,
    /// Set once the daemon's local API version was found to match.
    checked: std::cell::OnceCell<()>,
}

impl Session {
    /// A connection to a daemon of this build's local API version.
    fn connect(&self) -> Result<Client, Failure> {
        let mut client = Client::connect(&self.paths)?;
        if self.checked.get().is_none() {
            client.check_version()?;
            let _ = self.checked.set(());
        }
        Ok(client.acting(self.acting.clone()))
    }

    fn call(&self, request: Request) -> Result<Value, Failure> {
        Ok(self.connect()?.call(&request)?)
    }

    /// [`Self::call`] without the version check, for the requests that
    /// inspect or stop a daemon of another version.
    fn call_any_version(&self, request: Request) -> Result<Value, Failure> {
        Ok(Client::connect(&self.paths)?
            .acting(self.acting.clone())
            .call(&request)?)
    }
}

pub(crate) fn execute(cli: Cli, mode: Mode) -> Result<CommandOutput, Failure> {
    let check = match &cli.command {
        Command::Claude(AgentCommand::Check) => Some(skills::Host::Claude),
        Command::Codex(CodexCommand::Check) => Some(skills::Host::Codex),
        _ => None,
    };
    if let Some(host) = check {
        return skills::check(host, cli.state_dir, cli.acting).map(CommandOutput::Buffered);
    }
    let host = match &cli.command {
        Command::Claude(AgentCommand::Init) => Some(skills::Host::Claude),
        Command::Codex(CodexCommand::Init) => Some(skills::Host::Codex),
        _ => None,
    };
    if let Some(host) = host {
        return skills::install(host, cli.state_dir).map(CommandOutput::Buffered);
    }
    // An update check uses no state directory.
    if let Command::Update(command) = cli.command {
        return update::execute(command).map(CommandOutput::Buffered);
    }
    let session = Session {
        paths: Paths::resolve(cli.state_dir)?,
        acting: cli.acting,
        checked: std::cell::OnceCell::new(),
    };
    let input = Passphrases {
        file: cli.passphrase_file,
        no_input: cli.no_input,
    };
    let output = match cli.command {
        Command::Init {
            protect,
            credential_store,
            suite,
        } => identity::init(protect, credential_store, suite, &session.paths, &input),
        Command::Identity(command) => identity::execute(command, &session, &input),
        Command::Daemon(command) => return daemon::execute(command, &session, &input),
        Command::Service(command) => {
            service::execute(&session.paths, command, || input.unattended(&session.paths))
        }
        Command::Owner(command) => owner::owner(command, &session, &input),
        Command::Migration(command) => migration::migration(command, &session, &input),
        Command::Peer(command) => peers::execute(command, &session),
        Command::Channel(crate::args::ChannelCommand::RevokeAll { identity, apply }) => {
            return channels::revoke_all(identity, apply, &session, mode);
        }
        Command::Channel(command) => channels::execute(command, &session, &input),
        Command::Contact(command) => channels::contact(command, &session, &input),
        Command::Mailbox(command) => return mailbox::execute(command, &session, mode),
        Command::Subchannel(command) => subchannels::execute(command, &session),
        Command::Message(command) => return message::execute(command, &session, mode),
        Command::Ignore(command) => ignores::execute(command, &session),
        Command::Mute(command) => mutes::execute(command, &session),
        Command::Activity(command) => activity::execute(command, &session),
        Command::Task(command) => return task::execute(command, &session, mode),
        Command::Contract(command) => leases::contract(command, &session),
        Command::Lease(command) => leases::lease(command, &session),
        Command::Vote(command) => quorum::vote(command, &session),
        Command::Quorum(command) => quorum::quorum(command, &session),
        Command::Card(command) => profile::card(command, &session),
        Command::Participant(command) => profile::participant(command, &session),
        Command::Web(command) => web::execute(command, &session, mode),
        Command::Sub(command) => return subidentities::execute(command, &session),
        Command::Status(command) => profile::status(command, &session),
        Command::Profile(command) => profile::profile(command, &session),
        Command::Claude(_)
        | Command::Codex(_)
        | Command::Update(_)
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

#[cfg(test)]
mod tests {
    use tracing_subscriber::filter::LevelFilter;

    use super::log_filter;

    /// The most detailed level `value` enables for `target`.
    fn level(value: &str, target: &str) -> Option<LevelFilter> {
        let filter = log_filter(value)?;
        let enabled = [
            LevelFilter::TRACE,
            LevelFilter::DEBUG,
            LevelFilter::INFO,
            LevelFilter::WARN,
            LevelFilter::ERROR,
        ]
        .into_iter()
        .find(|level| {
            level
                .into_level()
                .is_some_and(|level| filter.would_enable(target, &level))
        });
        Some(enabled.unwrap_or(LevelFilter::OFF))
    }

    #[test]
    fn airc_log_names_a_level_or_levels_per_target() {
        assert_eq!(level("debug", "airc_net"), Some(LevelFilter::DEBUG));
        assert_eq!(level("INFO", "iroh"), Some(LevelFilter::INFO));
        assert_eq!(level("off", "iroh"), Some(LevelFilter::OFF));
        let mixed = "iroh=warn,airc_net=debug";
        assert_eq!(level(mixed, "airc_net"), Some(LevelFilter::DEBUG));
        assert_eq!(level(mixed, "airc_net::iroh"), Some(LevelFilter::DEBUG));
        assert_eq!(level(mixed, "iroh"), Some(LevelFilter::WARN));
        assert_eq!(level(mixed, "airc_daemon"), Some(LevelFilter::WARN));
        let default = "error,airc_daemon=trace";
        assert_eq!(level(default, "iroh"), Some(LevelFilter::ERROR));
        assert_eq!(level(default, "airc_daemon"), Some(LevelFilter::TRACE));
        for invalid in ["verbose", "iroh=loud", "a=b=c", "debgu,iroh=warn"] {
            assert!(log_filter(invalid).is_none(), "{invalid} is accepted");
        }
    }
}
