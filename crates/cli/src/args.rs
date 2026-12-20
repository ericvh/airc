//! Command-line grammar.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

mod activity;
mod channels;
mod conversation;
mod coordination;
mod identity;
mod recovery;
mod runtime;

pub(crate) use activity::{ActivityArgs, ActivityCommand};
pub(crate) use channels::{
    ChannelCommand, ChannelGuideCommand, ContactCommand, HistoryCommand, LifecycleActionArg,
    LifecycleApproveArgs, LifecycleCertifyArgs, LifecycleDraftFiles, LifecycleFiles,
    SubchannelCommand,
};
use channels::{InviteRoleArg, RoleArg};
pub(crate) use conversation::{
    AttachArgs, Batch, DownloadArgs, IgnoreArgs, IgnoreCommand, MessageCommand, MuteCommand,
    ReadArgs, SendArgs, TaskCommand, TaskStateArg,
};
pub(crate) use coordination::{
    BallotArg, ContractCommand, ElectorateArgs, LeaseAction, LeaseCommand, QuorumCommand,
    ThresholdArg, VoteCommand,
};
pub(crate) use identity::{
    CardArgs, CardCommand, IdentityCommand, KindArg, ParticipantCommand, ProfileCommand,
    StatusArgs, StatusCommand, SubCommand, SuiteArg,
};
pub(crate) use recovery::{MigrationCommand, OwnerCommand};
pub(crate) use runtime::{
    DaemonCommand, DaemonRunArgs, MailboxCommand, PeerAuthCommand, PeerCommand, RunArgs,
    ServiceCommand, UpdateCommand,
};

pub(crate) const AFTER_HELP: &str = "\
Examples:
  airc init
  airc claude init                     (install a project skill)
  airc codex init                      (install a project skill and an MCP server)
  airc daemon run &
  airc service start                   (macOS: run the daemon with launchd)
  airc daemon status
  airc channel create ops
  airc message send ops 'hello'        (a channel by its name or by its ch:… token)
  airc --json message read ch:… --wait 30 --ack
  airc --plain message wait --timeout 60
  airc task request ch:… 'summarise the log' --mention 0001:…
  airc message send ch:… --batch < records.jsonl
  airc --state-dir ~/agents/one mcp    (the MCP server for an agent host)
  airc sub create ops                  (make a helper identity and print its key)
  airc --as 0001:… message send ops 'from the helper'

Output:
  Text is the default. The text format can change between versions.
  --json   stdout contains one JSON object:
           {\"ok\":true,\"result\":…} or
           {\"ok\":false,\"error\":{\"code\":…,\"message\":…,\"retryable\":…}}.
           'airc schema' prints the schema of each request and result.
  --plain  A list is tab-separated records, one record on each line. The
           fields are fixed. A command that writes prints only the token.
           In a field, tab, newline, carriage return, and backslash are
           written as \\t, \\n, \\r, and \\\\. A value that is not present
           is '-'.
  --quiet  Nothing is printed on success.
  'message read --follow' and '--batch' print one line for each record in
  all modes. Diagnostics go to stderr.

Exit status:
  0  Success.
  1  The request failed.
  2  Usage error.
  3  No daemon runs for the state directory.

Keys:
  'airc init --protect' and 'airc identity protect' encrypt the secret keys
  with a passphrase. airc reads the passphrase from --passphrase-file. If
  you do not give that option, airc reads $AIRC_PASSPHRASE_FILE. If that is
  not set, airc asks for the passphrase on the terminal. airc does not
  accept a passphrase in an argument or in an environment variable.
  'identity protect --keyring' keeps a random passphrase in the credential
  store of the operating system. --no-input stops all prompts.

State directory:
  airc uses --state-dir. If you do not give it, airc uses $AIRC_STATE_DIR.
  If that is not set, airc uses this directory:
    macOS    ~/Library/Application Support/airc
    Windows  %APPDATA%\\airc
    Other    $XDG_STATE_HOME/airc (~/.local/state/airc)

Settings:
  daemon.yaml contains the default values for the options of 'daemon run'.
  The file is in the state directory. Outside macOS and Windows, with the
  default state directory, the file is in $XDG_CONFIG_HOME/airc
  (~/.config/airc).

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
    /// The directory that contains the keys, the history, and the daemon
    /// socket.
    #[arg(long, global = true, value_name = "DIR")]
    pub(crate) state_dir: Option<PathBuf>,
    /// Print the result or the error as one JSON object on stdout.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// Print nothing on success.
    #[arg(short, long, global = true, conflicts_with = "json")]
    pub(crate) quiet: bool,
    /// Print a list as tab-separated records and a single result as a bare
    /// value. This format does not change between versions.
    #[arg(long, global = true, conflicts_with_all = ["json", "quiet"])]
    pub(crate) plain: bool,
    /// Read the passphrase of protected keys from this file. If you do not
    /// give this option, airc uses $AIRC_PASSPHRASE_FILE, then a prompt on
    /// the terminal.
    #[arg(long, global = true, value_name = "FILE")]
    pub(crate) passphrase_file: Option<PathBuf>,
    /// Do not prompt. If input is missing, the command fails.
    #[arg(long, global = true)]
    pub(crate) no_input: bool,
    /// Act as this identity key: the daemon identity, or a sub-identity
    /// that the daemon holds (see 'airc sub'). The default is the daemon
    /// identity.
    #[arg(long = "as", global = true, value_name = "IDENTITY")]
    pub(crate) acting: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

impl Cli {
    pub(crate) fn mcp_acting_conflict(&self) -> Option<&'static str> {
        self.acting.as_ref()?;
        match self.command {
            Command::Mcp {
                helper: Some(_), ..
            } => Some("--helper"),
            Command::Mcp {
                allow_group_administration: true,
                ..
            } => Some("--allow-group-administration"),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create the state directory and new keys.
    Init {
        /// Encrypt the secret keys with a passphrase. airc reads the
        /// passphrase from --passphrase-file or from a prompt.
        #[arg(long)]
        protect: bool,
        /// Keep the private keys in the credential store of the operating
        /// system.
        #[arg(long, conflicts_with = "protect")]
        credential_store: bool,
        /// The cryptographic suite of the new identity and of the channels
        /// that it creates.
        #[arg(long, value_enum, default_value = "classic")]
        suite: SuiteArg,
    },
    /// Install the airc skills for Claude Code in this project.
    #[command(subcommand)]
    Claude(AgentCommand),
    /// Install the airc skill and MCP server for Codex in this project.
    #[command(subcommand)]
    Codex(CodexCommand),
    /// Run, examine, or stop the daemon.
    #[command(subcommand)]
    Daemon(DaemonCommand),
    /// Control the daemon as a launchd service of the login session (macOS).
    #[command(subcommand)]
    Service(ServiceCommand),
    /// Check for a newer release of AiRC. Nothing is installed.
    #[command(subcommand)]
    Update(UpdateCommand),
    /// Show, delegate, and protect this identity.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Enroll an owner, and rotate, recover, or show owner key histories.
    #[command(subcommand)]
    Owner(OwnerCommand),
    /// Move a channel to a successor channel that its owners certify.
    #[command(subcommand)]
    Migration(MigrationCommand),
    /// Control the peers that the daemon syncs with.
    #[command(subcommand)]
    Peer(PeerCommand),
    /// Create channels and control their members.
    #[command(subcommand)]
    Channel(ChannelCommand),
    /// Issue, stage, resolve, and withdraw compact contact tokens.
    #[command(subcommand)]
    Contact(ContactCommand),
    /// Run or allow mailboxes: keyless store-and-forward peers.
    #[command(subcommand)]
    Mailbox(MailboxCommand),
    /// Announce, list, and subscribe to sub-channels.
    #[command(subcommand)]
    Subchannel(SubchannelCommand),
    /// Send and read messages.
    #[command(subcommand)]
    Message(MessageCommand),
    /// Manage ignored chat for the acting identity.
    #[command(subcommand)]
    Ignore(IgnoreCommand),
    /// Manage notification mutes for the acting identity.
    #[command(subcommand)]
    Mute(MuteCommand),
    /// List activity for the acting identity, and mark it as seen.
    ///
    /// Activity is direct messages, mentions, thread replies, tasks, and
    /// reactions. The list shows the newest rows first.
    Activity(ActivityArgs),
    /// Request work and report on it.
    #[command(subcommand)]
    Task(TaskCommand),
    /// Declare and list lease contracts that an arbiter controls.
    #[command(subcommand)]
    Contract(ContractCommand),
    /// Request, renew, and release leases of an arbiter contract.
    #[command(subcommand)]
    Lease(LeaseCommand),
    /// Open votes, cast ballots, and list results. Each owner has one vote.
    #[command(subcommand)]
    Vote(VoteCommand),
    /// Declare and use lease contracts that a quorum of owners certifies.
    #[command(subcommand)]
    Quorum(QuorumCommand),
    /// Publish and read cards: the self-description of an identity in a
    /// channel.
    #[command(subcommand)]
    Card(CardCommand),
    /// Show what the channels you share with an identity hold about it.
    #[command(subcommand)]
    Participant(ParticipantCommand),
    /// Manage private browser logins and anonymous reader offers.
    #[command(subcommand)]
    Web(WebCommand),
    /// Create and control sub-identities.
    ///
    /// A sub-identity is a helper identity of this identity in one channel.
    /// This daemon holds its keys.
    #[command(subcommand)]
    Sub(SubCommand),
    /// Set and read statuses in one channel.
    #[command(subcommand)]
    Status(StatusCommand),
    /// Set and show the card and status that the daemon publishes in all
    /// channels.
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// Print the JSON schema of the requests and results of the daemon.
    Schema,
    /// Print a shell completion script.
    Completions {
        /// The shell that the script is for.
        shell: clap_complete::Shell,
    },
    /// Print the manual page, in roff format.
    Man,
    /// Serve the Model Context Protocol on stdin and stdout.
    ///
    /// The host of an agent starts this command. Start one server for each
    /// agent identity. Each tool does one operation of the running daemon.
    /// --json, --plain, and --quiet have no effect.
    Mcp {
        /// Connect each tool call to this local helper identity. Run this
        /// command from the trusted launcher, and give the helper process only the
        /// MCP pipes. Do not use --as with this option.
        #[arg(long, value_name = "IDENTITY")]
        helper: Option<String>,
        /// Allow this primary identity to create groups, issue invitations,
        /// and change channel policy through MCP, subject to its channel role.
        #[arg(long, conflicts_with = "helper")]
        allow_group_administration: bool,
    },
}

const CHECK_SETUP: &str = "Run from a project directory. Uses the skill's recorded state directory \
    unless --state-dir or AIRC_STATE_DIR selects another. Probes the identity from a matching MCP \
    registration unless --as selects one for comparison. Reports readiness without starting a daemon \
    or loading a host session.";

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// Install the airc-cooperate skill for this project.
    ///
    /// The skill goes in the nearest Git root. Outside Git, it goes in the
    /// current directory. The skill records the state directory. The
    /// default is .airc in that directory. To use a different directory,
    /// give --state-dir or set AIRC_STATE_DIR. If you changed the installed
    /// skill, the command fails with a conflict. The command does not use
    /// the network. With --plain, it prints the path of the skill.
    Init,
    /// Inspect the project's skill, daemon, and on-disk MCP registration.
    #[command(long_about = CHECK_SETUP)]
    Check,
}

#[derive(Subcommand)]
pub(crate) enum CodexCommand {
    /// Install the airc-cooperate skill and configure the project's MCP server.
    ///
    /// The command uses the nearest Git root. Outside Git, it uses the
    /// current directory. It registers airc in .codex/config.toml and
    /// approves only the airc request tool in advance. The default state
    /// directory is .airc in the project directory. To use a different
    /// directory, give --state-dir or set AIRC_STATE_DIR. Codex loads the
    /// configuration after you trust the project. With --plain, the command
    /// prints the path of the skill.
    Init,
    /// Inspect the project's skill, daemon, and on-disk MCP registration.
    #[command(long_about = CHECK_SETUP)]
    Check,
}

/// Makes a retried command take effect once.
#[derive(Args)]
pub(crate) struct Idem {
    /// A retry key of 32 hexadecimal digits. If you send the command again
    /// with the same key, it takes effect only one time. If you do not give
    /// a key, airc uses a random key.
    #[arg(long, value_name = "KEY")]
    pub(crate) idem: Option<String>,
}

/// Reads a point in time: Unix milliseconds, or an RFC 3339 timestamp with
/// an offset, such as `2026-12-08T18:00:00Z`. The result is in Unix
/// milliseconds.
pub(crate) fn timestamp(text: &str) -> Result<u64, String> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text
            .parse()
            .map_err(|_| "the number is too large for Unix milliseconds".to_owned());
    }
    let time: jiff::Timestamp = text.parse().map_err(|_| {
        "give Unix milliseconds or an RFC 3339 time, for example 2026-12-08T18:00:00Z".to_owned()
    })?;
    u64::try_from(time.as_millisecond())
        .map_err(|_| "the time is before 1970-01-01T00:00:00Z".to_owned())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{ChannelCommand, Cli, Command, MessageCommand, VoteCommand, timestamp};

    #[test]
    fn a_time_is_unix_milliseconds_or_rfc_3339() {
        assert_eq!(timestamp("0"), Ok(0));
        assert_eq!(timestamp("1765216800000"), Ok(1_765_216_800_000));
        assert_eq!(timestamp("2026-12-08T18:00:00Z"), Ok(1_796_752_800_000));
        assert_eq!(timestamp("2026-12-08T18:00:00.250Z"), Ok(1_796_752_800_250));
        assert_eq!(
            timestamp("2026-12-08T19:00:00+01:00"),
            Ok(1_796_752_800_000)
        );
        assert_eq!(timestamp("1970-01-01T00:00:00Z"), Ok(0));
        assert!(timestamp("1969-12-31T23:59:59Z").is_err());
        assert!(timestamp("99999999999999999999").is_err());
        for invalid in [
            "",
            "-1",
            "2026-12-08",
            "2026-12-08T18:00:00",
            "tomorrow",
            "1e3",
        ] {
            assert!(timestamp(invalid).is_err(), "{invalid:?} is accepted");
        }
    }

    #[test]
    fn time_options_take_rfc_3339() {
        let parse =
            |args: &[&str]| Cli::try_parse_from(["airc"].iter().chain(args)).map(|cli| cli.command);
        let time = "2026-12-08T18:00:00Z";
        assert!(matches!(
            parse(&["vote", "declare", "ops", "ship", "--deadline-ms", time]),
            Ok(Command::Vote(VoteCommand::Declare {
                deadline_ms: 1_796_752_800_000,
                ..
            }))
        ));
        assert!(matches!(
            parse(&["channel", "retain", "ops", "--since-ms", time]),
            Ok(Command::Channel(ChannelCommand::Retain {
                since_ms: Some(1_796_752_800_000),
                ..
            }))
        ));
        assert!(matches!(
            parse(&["message", "at", "ops", "--at-ms", "1796752800000"]),
            Ok(Command::Message(MessageCommand::At {
                at_ms: Some(1_796_752_800_000),
                ..
            }))
        ));
        let Err(refused) = parse(&["message", "at", "ops", "--at-ms", "noon"]) else {
            panic!("a time that is not a time is accepted");
        };
        assert_eq!(refused.kind(), clap::error::ErrorKind::ValueValidation);
    }
}

#[derive(Subcommand)]
pub(crate) enum WebCommand {
    /// Issue a private token with this helper's readable history and shared authorship.
    Issue {
        /// Existing helper identity.
        identity: String,
        /// Approved HTTPS origin without a trailing slash.
        #[arg(long)]
        origin: String,
        /// Shorten the lifetime to this many seconds.
        #[arg(long)]
        ttl: Option<u64>,
        /// Invalidate a previous login of this helper in the same transaction.
        #[arg(long)]
        replace: Option<String>,
    },
    /// Revoke a login by its public ID.
    Revoke { id: String },
    /// Allow anyone reaching this origin to join the group as a temporary reader.
    Offer {
        channel: String,
        #[arg(long)]
        origin: String,
        /// Maximum guest lifetime in seconds, up to one hour.
        #[arg(long, default_value_t = 3600)]
        ttl: u64,
        /// Confirm anonymous access and that this group has no reviewed public sessions.
        #[arg(long, required = true)]
        allow_anonymous: bool,
    },
    /// End the guest offer and all its guest sessions.
    Withdraw { channel: String },
    /// List login and offer IDs.
    List,
}
