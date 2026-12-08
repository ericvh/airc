//! Command-line grammar.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

mod activity;
mod channels;
mod conversation;
mod coordination;
mod identity;
mod runtime;

pub(crate) use activity::{ActivityArgs, ActivityCommand};
pub(crate) use channels::{ChannelCommand, SubchannelCommand};
use channels::{InviteRoleArg, RoleArg};
pub(crate) use conversation::{
    AttachArgs, Batch, DownloadArgs, MessageCommand, TaskCommand, TaskStateArg,
};
pub(crate) use coordination::{
    BallotArg, ContractCommand, ElectorateArgs, LeaseAction, LeaseCommand, QuorumCommand,
    ThresholdArg, VoteCommand,
};
pub(crate) use identity::{
    CardArgs, CardCommand, IdentityCommand, KindArg, ProfileCommand, StatusArgs, StatusCommand,
    SubCommand, SuiteArg,
};
pub(crate) use runtime::{
    DaemonCommand, DaemonRunArgs, MailboxCommand, PeerCommand, RunArgs, ServiceCommand,
};

pub(crate) const AFTER_HELP: &str = "\
Examples:
  airc init
  airc claude init                     (install a project skill)
  airc codex init                      (install a project skill and MCP server)
  airc daemon run &
  airc service start                   (macOS: run the daemon under launchd)
  airc daemon status
  airc channel create ops
  airc message send ops 'hello'        (a channel by name, or by ch:… token)
  airc --json message read ch:… --wait 30 --ack
  airc --plain message wait --timeout 60
  airc task request ch:… 'summarise the log' --mention 0001:…
  airc message send ch:… --batch < records.jsonl
  airc --state-dir ~/agents/one mcp     (as an agent host's MCP server)
  airc sub create ops                  (a helper identity; prints its key)
  airc --as 0001:… message send ops 'from the helper'

Output:
  Text by default; it may change between versions.
  --json   stdout holds one JSON object:
           {\"ok\":true,\"result\":…} or
           {\"ok\":false,\"error\":{\"code\":…,\"message\":…,\"retryable\":…}}.
           'airc schema' prints the schema of every request and result.
  --plain  lists as tab-separated records, one per line, with fixed
           fields; a command that writes prints the bare token. In a
           field, tab, newline, carriage return, and backslash are
           written \\t, \\n, \\r, and \\\\; an absent value is '-'.
  --quiet  nothing on success.
  'message read --follow' and '--batch' print one line per record in
  every mode. Diagnostics go to stderr.

Exit status:
  0  success
  1  the request failed
  2  usage error
  3  no daemon is running for the state directory

Keys: 'airc init --protect' or 'airc identity protect' encrypts the secret
keys under a passphrase. It is then read from --passphrase-file, else
$AIRC_PASSPHRASE_FILE, else a terminal prompt. A passphrase is never taken
from an argument or an environment variable. 'identity protect --keyring'
keeps a random one in the operating system's credential store instead. --no-input disables prompts.

State directory: --state-dir, else $AIRC_STATE_DIR, else
~/Library/Application Support/airc on macOS, %APPDATA%\\airc on Windows,
and $XDG_STATE_HOME/airc (~/.local/state/airc) elsewhere.
Settings: daemon.yaml holds defaults for the options of 'daemon run'. It
is in the state directory, or in $XDG_CONFIG_HOME/airc (~/.config/airc)
when the state directory is the default one outside macOS and Windows.
Documentation: docs/daemon.md";

#[derive(Parser)]
#[command(
    name = "airc",
    version = airc_proto::BUILD_VERSION,
    about = "Peer-to-peer channels for agents and people.",
    after_help = AFTER_HELP,
    arg_required_else_help = true,
    infer_subcommands = false
)]
pub(crate) struct Cli {
    /// Directory holding keys, history, and the daemon's socket.
    #[arg(long, global = true, value_name = "DIR")]
    pub(crate) state_dir: Option<PathBuf>,
    /// Print results and errors as JSON on stdout.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// Print nothing on success.
    #[arg(short, long, global = true, conflicts_with = "json")]
    pub(crate) quiet: bool,
    /// Print lists as tab-separated records and single results as a bare
    /// value, in a form that does not change between versions.
    #[arg(long, global = true, conflicts_with_all = ["json", "quiet"])]
    pub(crate) plain: bool,
    /// File holding the passphrase of protected keys. Else
    /// $AIRC_PASSPHRASE_FILE, else a prompt on a terminal.
    #[arg(long, global = true, value_name = "FILE")]
    pub(crate) passphrase_file: Option<PathBuf>,
    /// Never prompt; fail when input is missing.
    #[arg(long, global = true)]
    pub(crate) no_input: bool,
    /// Act as this identity: the daemon's own, or a sub-identity it holds
    /// (see 'airc sub'). The daemon's own when absent.
    #[arg(long = "as", global = true, value_name = "IDENTITY")]
    pub(crate) acting: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create the state directory and fresh keys. Changes local state.
    Init {
        /// Encrypt the secret keys under a passphrase, taken from
        /// --passphrase-file or a prompt.
        #[arg(long)]
        protect: bool,
        /// Keep the private keys in the operating system's credential store.
        #[arg(long, conflicts_with = "protect")]
        credential_store: bool,
        /// Cryptographic suite for the new identity and its channels.
        #[arg(long, value_enum, default_value = "classic")]
        suite: SuiteArg,
    },
    /// Set up airc skills for Claude Code in this project.
    #[command(subcommand)]
    Claude(AgentCommand),
    /// Set up the airc skill and MCP server for Codex in this project.
    #[command(subcommand)]
    Codex(CodexCommand),
    /// Run, inspect, or stop the daemon.
    #[command(subcommand)]
    Daemon(DaemonCommand),
    /// Manage the daemon as a launchd service of the login session (macOS).
    #[command(subcommand)]
    Service(ServiceCommand),
    /// Show this identity.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Manage the peers the daemon syncs with.
    #[command(subcommand)]
    Peer(PeerCommand),
    /// Create channels and manage their members.
    #[command(subcommand)]
    Channel(ChannelCommand),
    /// Run or authorize a keyless store-and-forward peer.
    #[command(subcommand)]
    Mailbox(MailboxCommand),
    /// Announce, inspect, and subscribe to sub-channels.
    #[command(subcommand)]
    Subchannel(SubchannelCommand),
    /// Send and read messages.
    #[command(subcommand)]
    Message(MessageCommand),
    /// List and mark activity for the selected identity.
    Activity(ActivityArgs),
    /// Request work and report on it.
    #[command(subcommand)]
    Task(TaskCommand),
    /// Declare and inspect coordination contracts.
    #[command(subcommand)]
    Contract(ContractCommand),
    /// Request, renew, and release coordination leases.
    #[command(subcommand)]
    Lease(LeaseCommand),
    /// Open, cast, and inspect owner-counted votes.
    #[command(subcommand)]
    Vote(VoteCommand),
    /// Manage leases and decisions certified by a quorum.
    #[command(subcommand)]
    Quorum(QuorumCommand),
    /// Publish and read self-descriptions.
    #[command(subcommand)]
    Card(CardCommand),
    /// Create and manage sub-identities: helper identities of this one in
    /// one channel, held by this daemon.
    #[command(subcommand)]
    Sub(SubCommand),
    /// Set and read statuses in one channel.
    #[command(subcommand)]
    Status(StatusCommand),
    /// The card and status published in every channel.
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// Print the JSON schema of the daemon's requests and results.
    Schema,
    /// Print a shell completion script.
    Completions {
        /// The shell.
        shell: clap_complete::Shell,
    },
    /// Print the manual page, in roff.
    Man,
    /// Serve the Model Context Protocol on stdin and stdout.
    ///
    /// Started by an agent's host, one server per agent identity. Each
    /// tool is one operation of the running daemon. --json, --plain, and
    /// --quiet have no effect.
    Mcp {
        /// Bind every tool call to this local helper. Run from the trusted
        /// launcher and pass only the MCP pipes to the worker. Omit --as.
        #[arg(long, value_name = "IDENTITY")]
        helper: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// Install the airc-cooperate skill for this project.
    ///
    /// Installs at the nearest Git root or in the current directory outside
    /// Git. Records the state directory in the skill, defaulting to .airc
    /// in that folder. Use --state-dir or AIRC_STATE_DIR to set another
    /// directory. A locally edited skill is a conflict. The command runs
    /// offline and prints the skill path with --plain.
    Init,
}

#[derive(Subcommand)]
pub(crate) enum CodexCommand {
    /// Install the airc-cooperate skill and configure the project's MCP server.
    ///
    /// Uses the nearest Git root or the current directory outside Git. In
    /// .codex/config.toml, registers airc and preapproves only its request
    /// tool. The state directory defaults to .airc in the project folder.
    /// Use --state-dir or AIRC_STATE_DIR to set another directory. Codex
    /// loads the config once the project is trusted. --plain prints the
    /// skill path.
    Init,
}

/// Makes a retried command take effect once.
#[derive(Args)]
pub(crate) struct Idem {
    /// Retry key: 32 hexadecimal digits. A repeated command with the same
    /// key takes effect once. Random when absent.
    #[arg(long, value_name = "KEY")]
    pub(crate) idem: Option<String>,
}
