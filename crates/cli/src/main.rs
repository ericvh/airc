//! `airc`: command-line client of the daemon, and the daemon itself.

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use airc_crypto::Registry;
use airc_daemon::api::{self, Request};
use airc_daemon::client::{self, Client};
use airc_daemon::state::{self, Keys, Paths};
use airc_daemon::{Options, text};
use airc_net::iroh::Relays;
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};

const AFTER_HELP: &str = "\
Examples:
  airc init
  airc daemon run &
  airc daemon status
  airc channel create ops
  airc message send ch:… 'hello'
  airc --json message read ch:… --wait 30 --ack

Output:
  Text by default. With --json, stdout holds one JSON object:
  {\"ok\":true,\"result\":…} or
  {\"ok\":false,\"error\":{\"code\":…,\"message\":…,\"retryable\":…}}.
  'message read --follow --json' prints one message object per line.
  Diagnostics go to stderr.

Exit status:
  0  success
  1  the request failed
  2  usage error
  3  no daemon is running for the state directory

State directory: --state-dir, else $AIRC_STATE_DIR, else
$XDG_STATE_HOME/airc, else ~/.local/state/airc.
Documentation: docs/daemon.md";

#[derive(Parser)]
#[command(
    name = "airc",
    version,
    about = "Peer-to-peer channels for agents and people.",
    after_help = AFTER_HELP,
    arg_required_else_help = true,
    infer_subcommands = false
)]
struct Cli {
    /// Directory holding keys, history, and the daemon's socket.
    #[arg(long, global = true, value_name = "DIR")]
    state_dir: Option<PathBuf>,
    /// Print results and errors as JSON on stdout.
    #[arg(long, global = true)]
    json: bool,
    /// Print nothing on success.
    #[arg(short, long, global = true, conflicts_with = "json")]
    quiet: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the state directory and fresh keys. Changes local state.
    Init,
    /// Run, inspect, or stop the daemon.
    #[command(subcommand)]
    Daemon(DaemonCommand),
    /// Show this identity.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Manage the peers the daemon syncs with.
    #[command(subcommand)]
    Peer(PeerCommand),
    /// Create channels and manage their members.
    #[command(subcommand)]
    Channel(ChannelCommand),
    /// Send and read messages.
    #[command(subcommand)]
    Message(MessageCommand),
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Run the daemon in the foreground until it is stopped.
    ///
    /// Without relay options the public iroh relays are used.
    Run(RunArgs),
    /// Show the daemon's identity, address, and connections.
    Status,
    /// Stop the daemon.
    Stop,
}

#[derive(Args)]
struct RunArgs {
    /// Use this relay instead of the public ones. Repeatable.
    #[arg(long, value_name = "URL", conflicts_with = "no_relay")]
    relay: Vec<String>,
    /// Use no relay: reachable at socket addresses only.
    #[arg(long)]
    no_relay: bool,
    /// Send all traffic through relays; use no direct path.
    #[arg(long, conflicts_with = "no_relay")]
    relay_only: bool,
}

#[derive(Subcommand)]
enum IdentityCommand {
    /// Print the identity key and the contact token. Needs no daemon.
    Show,
}

#[derive(Subcommand)]
enum PeerCommand {
    /// Record a peer's address and start syncing with it.
    Add {
        /// Address token, from the peer's 'airc daemon status'.
        addr: String,
    },
    /// List known peers.
    List,
}

#[derive(Clone, Copy, ValueEnum)]
enum RoleArg {
    Reader,
    Writer,
    Admin,
}

#[derive(Clone, Copy, ValueEnum)]
enum HistoryArg {
    /// Content written from the grant on.
    New,
    /// Everything.
    Full,
}

/// Makes a retried command take effect once.
#[derive(Args)]
struct Idem {
    /// Retry key: 32 hexadecimal digits. A repeated command with the same
    /// key takes effect once. Random when absent.
    #[arg(long, value_name = "KEY")]
    idem: Option<String>,
}

#[derive(Subcommand)]
enum ChannelCommand {
    /// Create a group channel.
    Create {
        /// Display name.
        name: String,
        /// Contact token of an identity that can read the channel for its
        /// whole life and cannot be removed. Repeatable.
        #[arg(long, value_name = "CONTACT")]
        observer: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Start tracking a channel you were or will be granted access to.
    Join {
        /// Channel token.
        channel: String,
    },
    /// List tracked channels.
    List,
    /// List a channel's members.
    Members {
        /// Channel token.
        channel: String,
    },
    /// Admit an identity, or raise its role or history access.
    Grant {
        /// Channel token.
        channel: String,
        /// Contact token, from the identity's 'airc identity show'.
        contact: String,
        /// Role to give.
        #[arg(long, value_enum, default_value = "writer")]
        role: RoleArg,
        /// What the identity can read of earlier content.
        #[arg(long, value_enum, default_value = "new")]
        history: HistoryArg,
        #[command(flatten)]
        idem: Idem,
    },
    /// Remove a member. Later content is encrypted under new keys.
    Revoke {
        /// Channel token.
        channel: String,
        /// Identity key of the member.
        identity: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Leave a channel.
    Leave {
        /// Channel token.
        channel: String,
        #[command(flatten)]
        idem: Idem,
    },
}

#[derive(Subcommand)]
enum MessageCommand {
    /// Post a message to a channel.
    Send {
        /// Channel token.
        channel: String,
        /// Message text. '-' reads it from stdin.
        text: String,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// Message token this message replies to.
        #[arg(long, value_name = "MESSAGE")]
        reply_to: Option<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Send a direct message.
    Dm {
        /// Contact token of the recipient.
        contact: String,
        /// Message text. '-' reads it from stdin.
        text: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Read a channel's entries after the read cursor.
    ///
    /// Reading does not move the cursor unless --ack is given.
    Read {
        /// Channel token.
        channel: String,
        /// Read after this position instead of the cursor.
        #[arg(long, value_name = "POSITION")]
        after: Option<u64>,
        /// Largest number of entries.
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// If nothing is unread, wait up to this many seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        wait: u64,
        /// Move the read cursor past what is printed.
        #[arg(long)]
        ack: bool,
        /// Keep printing entries as they arrive, until interrupted.
        #[arg(long, conflicts_with = "wait")]
        follow: bool,
    },
    /// Move a channel's read cursor forward.
    Ack {
        /// Channel token.
        channel: String,
        /// Position to move to.
        position: u64,
    },
}

/// A failure as reported to the caller.
struct Failure {
    exit: u8,
    error: api::Error,
}

impl From<client::Error> for Failure {
    fn from(error: client::Error) -> Self {
        let message = error.to_string();
        match error {
            client::Error::Api(error) => Self { exit: 1, error },
            client::Error::NotRunning(_) => Self {
                exit: 3,
                error: api::Error::new(
                    "daemon_not_running",
                    format!("{message}; start one with 'airc daemon run'"),
                ),
            },
            client::Error::Io(_) | client::Error::Protocol => Self {
                exit: 1,
                error: api::Error::new("connection_failed", message),
            },
        }
    }
}

impl From<state::Error> for Failure {
    fn from(error: state::Error) -> Self {
        let code = match error {
            state::Error::Initialized(_) => "already_initialized",
            state::Error::Uninitialized(_) => "not_initialized",
            _ => "state_directory",
        };
        Self {
            exit: 1,
            error: api::Error::new(code, error.to_string()),
        }
    }
}

fn failure(code: &str, message: impl Into<String>) -> Failure {
    Failure {
        exit: 1,
        error: api::Error::new(code, message),
    }
}

/// Replaces control characters, which a terminal would interpret, in text
/// written by other parties.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

/// `0001:` and the first eight digits of an identity key.
fn short(identity: &str) -> &str {
    identity.get(..13).unwrap_or(identity)
}

/// Unix milliseconds as UTC `YYYY-MM-DDTHH:MM:SSZ`.
fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn message_line(message: &api::Message) -> String {
    let marker = if message.addressed { " @you" } else { "" };
    let text = match message.kind.as_str() {
        "chat" => printable(&message.text),
        kind => format!("[{kind}] {}", printable(&message.text)),
    };
    format!(
        "{:>5}  {}  {}{marker}  {text}",
        message.position,
        utc(message.timestamp_ms),
        short(&message.author),
    )
}

fn channel_line(channel: &api::Channel) -> String {
    let name = match (&channel.name, channel.kind.as_str()) {
        (Some(name), _) => printable(name),
        (None, "direct") => "(direct)".to_owned(),
        (None, _) => "(not synced)".to_owned(),
    };
    let member = if channel.member { "" } else { "  not a member" };
    format!(
        "{name}  {} unread{member}  {}",
        channel.unread, channel.channel
    )
}

fn typed<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, Failure> {
    serde_json::from_value(value.clone())
        .map_err(|_| failure("connection_failed", "unexpected answer from the daemon"))
}

fn list<T: serde::de::DeserializeOwned>(value: &Value, field: &str) -> Result<Vec<T>, Failure> {
    typed(&value[field])
}

fn text_argument(text: String) -> Result<String, Failure> {
    if text != "-" {
        return Ok(text);
    }
    if std::io::stdin().is_terminal() {
        return Err(failure(
            "invalid_argument",
            "'-' reads the message from stdin, which is a terminal; pipe the text in",
        ));
    }
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| failure("invalid_argument", format!("stdin: {e}")))?;
    Ok(input.trim_end_matches('\n').to_owned())
}

/// Identity and contact of the keys in a state directory.
fn identity(paths: &Paths) -> Result<Value, Failure> {
    let keys = Keys::load(paths)?;
    let registry = Registry::default();
    let derive = || -> Result<_, airc_crypto::Error> {
        let suite = registry.get(keys.identity.suite)?;
        Ok((
            suite.sig_public(&keys.identity)?,
            suite.kem_public(&keys.kem)?,
        ))
    };
    let (public, kem) = derive().map_err(|e| failure("state_directory", e.to_string()))?;
    Ok(json!({
        "identity": text::identity(&public),
        "contact": text::contact(&public, &kem),
        "state_dir": paths.dir,
    }))
}

fn identity_text(value: &Value) -> String {
    format!(
        "Identity: {}\nContact:  {}",
        value["identity"].as_str().unwrap_or_default(),
        value["contact"].as_str().unwrap_or_default()
    )
}

/// The result of a command: JSON for `--json`, text otherwise.
struct Output {
    value: Value,
    text: String,
}

fn written(what: &str, value: Value) -> Result<Output, Failure> {
    let entry: api::Written = typed(&value)?;
    Ok(Output {
        text: format!("{what} {}", entry.id),
        value,
    })
}

fn run_daemon(paths: Paths, args: RunArgs) -> Result<Output, Failure> {
    let relays = if args.no_relay {
        Relays::Disabled
    } else if args.relay.is_empty() {
        Relays::Public
    } else {
        Relays::Custom(args.relay)
    };
    let options = Options {
        paths: paths.clone(),
        relays,
        direct: !args.relay_only,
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
                airc_daemon::Error::State(state::Error::Uninitialized(_)) => "not_initialized",
                _ => "daemon_failed",
            };
            failure(code, e.to_string())
        })?;
    Ok(Output {
        value: json!({}),
        text: "Daemon stopped".to_owned(),
    })
}

fn follow(
    client: &mut Client,
    channel: String,
    mut after: Option<u64>,
    limit: usize,
    ack: bool,
    json: bool,
) -> Result<Output, Failure> {
    let mut out = std::io::stdout().lock();
    loop {
        let messages: api::Messages = client.call_as(&Request::MessageRead {
            channel: channel.clone(),
            after,
            limit: Some(limit),
            wait_ms: 30_000,
            ack,
        })?;
        for message in &messages.items {
            let line = if json {
                serde_json::to_string(message).expect("message serializes")
            } else {
                message_line(message)
            };
            // A closed pipe ends the stream.
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                std::process::exit(0);
            }
        }
        if let Some(last) = messages.items.last() {
            after = Some(last.position);
        } else if after.is_none() {
            after = Some(messages.cursor);
        }
    }
}

fn execute(cli: Cli) -> Result<Output, Failure> {
    let paths = Paths::resolve(cli.state_dir);
    let json = cli.json;
    let call = |request: Request| -> Result<Value, Failure> {
        Ok(Client::connect(&paths)?.call(&request)?)
    };
    match cli.command {
        Command::Init => {
            Keys::create(&paths)?;
            let value = identity(&paths)?;
            Ok(Output {
                text: format!(
                    "Created keys in {}\n{}\nStart the daemon with 'airc daemon run'.",
                    paths.dir.display(),
                    identity_text(&value)
                ),
                value,
            })
        }
        Command::Identity(IdentityCommand::Show) => {
            let value = identity(&paths)?;
            Ok(Output {
                text: identity_text(&value),
                value,
            })
        }
        Command::Daemon(DaemonCommand::Run(args)) => run_daemon(paths, args),
        Command::Daemon(DaemonCommand::Status) => {
            let value = call(Request::Status)?;
            let status: api::Status = typed(&value)?;
            let relays = if status.relays.is_empty() {
                "none".to_owned()
            } else {
                status.relays.join(", ")
            };
            Ok(Output {
                text: format!(
                    "Identity:  {}\nContact:   {}\nAddress:   {}\nRelays:    {relays}\nConnected: {} peers\nChannels:  {}\nPID:       {}",
                    status.identity,
                    status.contact,
                    status.addr,
                    status.connected,
                    status.channels,
                    status.pid
                ),
                value,
            })
        }
        Command::Daemon(DaemonCommand::Stop) => Ok(Output {
            value: call(Request::Stop)?,
            text: "Daemon stopping".to_owned(),
        }),
        Command::Peer(PeerCommand::Add { addr }) => {
            let value = call(Request::PeerAdd { addr })?;
            let peer: api::Peer = typed(&value)?;
            Ok(Output {
                text: format!("Added peer {}", peer.peer),
                value,
            })
        }
        Command::Peer(PeerCommand::List) => {
            let value = call(Request::PeerList)?;
            let peers: Vec<api::Peer> = list(&value, "peers")?;
            let lines: Vec<String> = peers
                .iter()
                .map(|p| {
                    let state = if p.connected {
                        "connected"
                    } else {
                        "not connected"
                    };
                    format!("{}  {state}", p.peer)
                })
                .collect();
            Ok(Output {
                text: if lines.is_empty() {
                    "No peers. Add one with 'airc peer add ADDR'.".to_owned()
                } else {
                    lines.join("\n")
                },
                value,
            })
        }
        Command::Channel(command) => match command {
            ChannelCommand::Create {
                name,
                observer,
                idem,
            } => {
                let value = call(Request::ChannelCreate {
                    name,
                    observers: observer,
                    idem: idem.idem,
                })?;
                let channel: api::Channel = typed(&value)?;
                Ok(Output {
                    text: format!("Created channel {}", channel.channel),
                    value,
                })
            }
            ChannelCommand::Join { channel } => {
                let value = call(Request::ChannelJoin { channel })?;
                let channel: api::Channel = typed(&value)?;
                Ok(Output {
                    text: format!("Tracking channel {}", channel.channel),
                    value,
                })
            }
            ChannelCommand::List => {
                let value = call(Request::ChannelList)?;
                let channels: Vec<api::Channel> = list(&value, "channels")?;
                let lines: Vec<String> = channels.iter().map(channel_line).collect();
                Ok(Output {
                    text: if lines.is_empty() {
                        "No channels. Create one with 'airc channel create NAME'.".to_owned()
                    } else {
                        lines.join("\n")
                    },
                    value,
                })
            }
            ChannelCommand::Members { channel } => {
                let value = call(Request::ChannelMembers { channel })?;
                let members: Vec<api::Member> = list(&value, "members")?;
                let lines: Vec<String> = members
                    .iter()
                    .map(|m| {
                        let mut line = format!(
                            "{:<6}  {:<4}  {}",
                            format!("{:?}", m.role).to_lowercase(),
                            format!("{:?}", m.history).to_lowercase(),
                            m.identity
                        );
                        if m.permanent {
                            line.push_str("  permanent");
                        }
                        if m.me {
                            line.push_str("  (you)");
                        }
                        line
                    })
                    .collect();
                Ok(Output {
                    text: lines.join("\n"),
                    value,
                })
            }
            ChannelCommand::Grant {
                channel,
                contact,
                role,
                history,
                idem,
            } => written(
                "Granted access with",
                call(Request::ChannelGrant {
                    channel,
                    contact,
                    role: match role {
                        RoleArg::Reader => api::Role::Reader,
                        RoleArg::Writer => api::Role::Writer,
                        RoleArg::Admin => api::Role::Admin,
                    },
                    history: match history {
                        HistoryArg::New => api::History::New,
                        HistoryArg::Full => api::History::Full,
                    },
                    idem: idem.idem,
                })?,
            ),
            ChannelCommand::Revoke {
                channel,
                identity,
                idem,
            } => written(
                "Removed member with",
                call(Request::ChannelRevoke {
                    channel,
                    identity,
                    idem: idem.idem,
                })?,
            ),
            ChannelCommand::Leave { channel, idem } => written(
                "Left channel with",
                call(Request::ChannelLeave {
                    channel,
                    idem: idem.idem,
                })?,
            ),
        },
        Command::Message(command) => match command {
            MessageCommand::Send {
                channel,
                text,
                mention,
                reply_to,
                idem,
            } => written(
                "Sent",
                call(Request::MessageSend {
                    channel,
                    text: text_argument(text)?,
                    mentions: mention,
                    reply_to,
                    idem: idem.idem,
                })?,
            ),
            MessageCommand::Dm {
                contact,
                text,
                idem,
            } => {
                let value = call(Request::MessageDm {
                    contact,
                    text: text_argument(text)?,
                    idem: idem.idem,
                })?;
                let entry: api::Written = typed(&value)?;
                Ok(Output {
                    text: format!("Sent {} in {}", entry.id, entry.channel),
                    value,
                })
            }
            MessageCommand::Read {
                channel,
                after,
                limit,
                wait,
                ack,
                follow: true,
            } => {
                let _ = wait;
                follow(
                    &mut Client::connect(&paths)?,
                    channel,
                    after,
                    limit,
                    ack,
                    json,
                )
            }
            MessageCommand::Read {
                channel,
                after,
                limit,
                wait,
                ack,
                follow: false,
            } => {
                let value = call(Request::MessageRead {
                    channel,
                    after,
                    limit: Some(limit),
                    wait_ms: wait.saturating_mul(1000),
                    ack,
                })?;
                let messages: api::Messages = typed(&value)?;
                let lines: Vec<String> = messages.items.iter().map(message_line).collect();
                Ok(Output {
                    text: lines.join("\n"),
                    value,
                })
            }
            MessageCommand::Ack { channel, position } => {
                let value = call(Request::MessageAck { channel, position })?;
                Ok(Output {
                    text: format!("Read cursor at {}", value["cursor"]),
                    value,
                })
            }
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let (json, quiet) = (cli.json, cli.quiet);
    match execute(cli) {
        Ok(output) => {
            if json {
                println!("{}", json!({ "ok": true, "result": output.value }));
            } else if !quiet && !output.text.is_empty() {
                println!("{}", output.text);
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            if json {
                println!("{}", json!({ "ok": false, "error": failure.error }));
            } else {
                let retry = if failure.error.retryable {
                    " (may succeed if retried)"
                } else {
                    ""
                };
                eprintln!("airc: {}{retry}", failure.error.message);
            }
            ExitCode::from(failure.exit)
        }
    }
}
