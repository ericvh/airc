//! `airc`: command-line client of the daemon, and the daemon itself.

use std::io::Write;
use std::process::ExitCode;

use airc_api::api;
use airc_state::Paths;
use clap::Parser;

mod args;
mod attachments;
mod commands;
mod files;
mod output;
mod service;
mod skills;

use args::{Cli, Command};
use output::Mode;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            use clap::error::ErrorKind;
            let json = std::env::args()
                .skip(1)
                .take_while(|arg| arg != "--")
                .any(|arg| arg == "--json");
            let shown = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );
            let message = error.render().to_string();
            let message = airc_api::text::compact::redact_bearers(&message);
            if !json || shown || error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            {
                if matches!(message, std::borrow::Cow::Borrowed(_)) {
                    error.exit();
                }
                if error.use_stderr() {
                    let _ = std::io::stderr().write_all(message.as_bytes());
                } else {
                    let _ = std::io::stdout().write_all(message.as_bytes());
                }
                return ExitCode::from(if error.use_stderr() { 2 } else { 0 });
            }
            // The contract of --json holds for a usage error too.
            let message = message
                .lines()
                .next()
                .unwrap_or_default()
                .trim_start_matches("error: ");
            let error = api::Error::new("usage", message);
            println!("{}", output::json_result(Err(&error)));
            return ExitCode::from(2);
        }
    };
    match &cli.command {
        Command::Completions { shell } => {
            let mut command = <Cli as clap::CommandFactory>::command();
            let mut script = Vec::new();
            clap_complete::generate(*shell, &mut command, "airc", &mut script);
            // A reader that has gone away is no failure.
            let _ = std::io::stdout().write_all(&script);
            return ExitCode::SUCCESS;
        }
        Command::Man => {
            let command = <Cli as clap::CommandFactory>::command();
            let mut page = Vec::new();
            let rendered = clap_mangen::Man::new(command).render(&mut page);
            let _ = std::io::stdout().write_all(&page);
            return ExitCode::from(u8::from(rendered.is_err()));
        }
        _ => {}
    }
    if let Some(option) = cli.mcp_acting_conflict() {
        eprintln!("airc: {option} cannot be combined with --as");
        return ExitCode::from(2);
    }
    if let Command::Mcp {
        helper,
        allow_group_administration,
    } = cli.command
    {
        let paths = match Paths::resolve(cli.state_dir) {
            Ok(paths) => paths,
            Err(error) => {
                eprintln!("airc: {error}");
                return ExitCode::from(1);
            }
        };
        let served = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .and_then(|runtime| {
                let served = runtime.block_on(async {
                    match helper {
                        Some(identity) => airc_mcp::serve_helper(&paths, identity).await,
                        None if allow_group_administration => {
                            airc_mcp::serve_group_administration(&paths).await
                        }
                        None => airc_mcp::serve(&paths, cli.acting).await,
                    }
                });
                // Calls still waiting on the daemon are abandoned.
                runtime.shutdown_background();
                served
            });
        return match served {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("airc: {error}");
                ExitCode::from(1)
            }
        };
    }
    let mode = if cli.json {
        Mode::Json
    } else if cli.plain {
        Mode::Plain
    } else if cli.quiet {
        Mode::Quiet
    } else {
        Mode::Text
    };
    output::finish(mode, commands::execute(cli, mode))
}
