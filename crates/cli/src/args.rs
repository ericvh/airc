//! Command-line grammar.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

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
    version,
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
    Mcp,
}

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// Install the airc-cooperate skill for this project.
    ///
    /// Installs at the nearest Git root or in the current directory outside
    /// Git. An identical skill already installed is a success. A different
    /// file at the destination is a conflict. The command runs offline and
    /// prints the skill path with --plain.
    Init,
}

#[derive(Subcommand)]
pub(crate) enum CodexCommand {
    /// Install the airc-cooperate skill and configure the project's MCP server.
    ///
    /// Uses the nearest Git root or the current directory outside Git. In
    /// .codex/config.toml, registers airc and preapproves only its request
    /// tool. Use --state-dir to select the daemon identity. Codex loads the
    /// config once the project is trusted. --plain prints the skill path.
    Init,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum SuiteArg {
    #[value(alias = "0x0001", alias = "0001")]
    Classic,
    #[value(alias = "0x0002", alias = "0002")]
    PostQuantum,
}

#[derive(Args)]
pub(crate) struct ElectorateArgs {
    /// Select this owner explicitly. Repeatable.
    #[arg(long, conflicts_with = "role")]
    pub(crate) owner: Vec<String>,
    /// Minimum electorate role, writer by default.
    #[arg(long, value_enum)]
    pub(crate) role: Option<RoleArg>,
    /// Required owner agreement.
    #[arg(long, value_enum, default_value = "two-thirds")]
    pub(crate) threshold: ThresholdArg,
    /// Display a tentative proposal while awaiting certification.
    #[arg(long)]
    pub(crate) optimistic: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ThresholdArg {
    Majority,
    TwoThirds,
    Unanimous,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum BallotArg {
    Approve,
    Reject,
}

#[derive(Subcommand)]
pub(crate) enum VoteCommand {
    /// Open a vote on a proposal.
    Declare {
        /// Channel token or name.
        channel: String,
        /// Proposal text.
        name: String,
        /// Ballot deadline in Unix milliseconds.
        #[arg(long)]
        deadline_ms: u64,
        #[command(flatten)]
        electorate: ElectorateArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Cast the owner's ballot.
    Cast {
        /// Channel token or name.
        channel: String,
        /// Vote declaration token.
        contract: String,
        /// How to vote.
        #[arg(value_enum)]
        ballot: BallotArg,
        #[command(flatten)]
        idem: Idem,
    },
    /// Inspect votes, ballots, and certified outcomes.
    List {
        /// Channel token or name.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum QuorumCommand {
    /// Declare a quorum lease contract.
    Declare {
        /// Channel token or name.
        channel: String,
        /// Contract name.
        name: String,
        /// Maximum concurrent holders per token.
        #[arg(long, default_value_t = 1)]
        slots: u16,
        /// Lease duration in milliseconds.
        #[arg(long)]
        lease_ms: u64,
        /// Holder drift margin in milliseconds.
        #[arg(long, default_value_t = 0)]
        margin_ms: u64,
        #[command(flatten)]
        electorate: ElectorateArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Inspect quorum contracts, candidate IDs, and evidence.
    List {
        /// Channel token or name.
        channel: String,
    },
    /// Request a lease of one resource.
    Acquire {
        #[command(flatten)]
        action: QuorumAction,
        /// Resource name.
        token: String,
        /// Automatically renew if this identity obtains the lease.
        #[arg(long)]
        auto_renew: bool,
    },
    /// Request a lease extension.
    Renew(QuorumLeaseAction),
    /// Release a lease.
    Release(QuorumLeaseAction),
    /// Publish the next eligible candidate.
    Propose(QuorumAction),
    /// Acknowledge a candidate shown by quorum list.
    Ack {
        #[command(flatten)]
        action: QuorumAction,
        /// Canonical candidate token.
        candidate: String,
    },
}

#[derive(Args)]
pub(crate) struct QuorumAction {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Contract declaration token.
    pub(crate) contract: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct QuorumLeaseAction {
    #[command(flatten)]
    pub(crate) action: QuorumAction,
    /// Certified grant token.
    pub(crate) grant: String,
}

#[derive(Subcommand)]
pub(crate) enum ContractCommand {
    /// Declare an arbiter-mode lease contract.
    Declare {
        /// Channel token or name.
        channel: String,
        /// Display name.
        name: String,
        /// Identity key of the arbiter.
        #[arg(long)]
        arbiter: String,
        /// Concurrent lease holders per token.
        #[arg(long, default_value_t = 1)]
        slots: u16,
        /// Lease duration in milliseconds.
        #[arg(long)]
        lease_ms: u64,
        /// Time to allow for clock disagreement in milliseconds.
        #[arg(long, default_value_t = 0)]
        margin_ms: u64,
        #[command(flatten)]
        idem: Idem,
    },
    /// List contracts and the state of their tokens.
    List {
        /// Channel token or name.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum LeaseCommand {
    /// Ask for a lease of the named token.
    Request {
        /// Channel token or name.
        channel: String,
        /// Declaration token.
        contract: String,
        /// Name of the resource to lease.
        token: String,
        /// Keep renewing the lease while this daemon is running.
        #[arg(long)]
        auto_renew: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Ask to extend a lease.
    Renew(LeaseAction),
    /// Withdraw a request or release its lease.
    Release(LeaseAction),
}

#[derive(Args)]
pub(crate) struct LeaseAction {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Declaration token.
    pub(crate) contract: String,
    /// Message token returned by lease request.
    pub(crate) request: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Subcommand)]
pub(crate) enum TaskCommand {
    /// Open a task. Prints its token, which later task commands take.
    Request {
        /// Channel token or name.
        channel: String,
        /// What is asked for. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// Seconds from now after which no result is wanted.
        #[arg(long, value_name = "SECONDS")]
        deadline_in: Option<u64>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Report on a task without ending it.
    Progress {
        /// Channel token or name.
        channel: String,
        /// Task token.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// End a task with a result.
    Result {
        /// Channel token or name.
        channel: String,
        /// Task token.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Report that the task was not fulfilled.
        #[arg(long)]
        failed: bool,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Withdraw a task you requested.
    Cancel {
        /// Channel token or name.
        channel: String,
        /// Task token.
        task: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List a channel's tasks, oldest first.
    List {
        /// Channel token or name.
        channel: String,
        /// Only tasks in this state.
        #[arg(long, value_enum)]
        state: Option<TaskStateArg>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum TaskStateArg {
    Open,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Subcommand)]
pub(crate) enum CardCommand {
    /// Publish your card in a channel, replacing an earlier one.
    Set {
        /// Channel token or name.
        channel: String,
        /// Display name.
        #[arg(long, value_name = "NAME")]
        name: String,
        /// Kind to state. The kind of your delegation when absent, else
        /// human.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Model identifier, for agents.
        #[arg(long)]
        model: Option<String>,
        /// Capability label. Repeatable.
        #[arg(long, value_name = "LABEL")]
        skill: Vec<String>,
        /// Free-form description.
        #[arg(long, default_value = "")]
        about: String,
        /// PNG, JPEG, or WebP image of at most 16 KiB.
        #[arg(long, value_name = "FILE")]
        avatar: Option<std::path::PathBuf>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Save the avatar of an identity's card to a new file.
    Avatar {
        /// Channel token.
        channel: String,
        /// Identity key.
        identity: String,
        /// File to create.
        file: std::path::PathBuf,
    },
    /// List the latest card of each identity in a channel.
    List {
        /// Channel token or name.
        channel: String,
    },
    /// Show one identity's card.
    Show {
        /// Channel token or name.
        channel: String,
        /// Identity key.
        identity: String,
    },
}

/// A status: what it says and how long it applies.
#[derive(Args)]
pub(crate) struct StatusArgs {
    /// Status text.
    #[arg(default_value = "")]
    pub(crate) text: String,
    /// One emoji shown before the text.
    #[arg(long)]
    pub(crate) emoji: Option<String>,
    /// Seconds from now after which the status no longer applies.
    #[arg(long, value_name = "SECONDS")]
    pub(crate) expires_in: Option<u64>,
}

#[derive(Subcommand)]
pub(crate) enum StatusCommand {
    /// Set your status in a channel.
    Set {
        /// Channel token.
        channel: String,
        #[command(flatten)]
        status: StatusArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Clear your status in a channel.
    Clear {
        /// Channel token.
        channel: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the current status of each identity in a channel.
    List {
        /// Channel token.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ProfileCommand {
    /// Show the profile and how many channels hold it.
    Show,
    /// Replace the profile's card and publish it in every channel.
    Set {
        /// Display name.
        #[arg(long, value_name = "NAME")]
        name: String,
        /// Kind to state. The kind of your delegation when absent, else
        /// human.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Model identifier, for agents.
        #[arg(long)]
        model: Option<String>,
        /// Capability label. Repeatable.
        #[arg(long, value_name = "LABEL")]
        skill: Vec<String>,
        /// Free-form description.
        #[arg(long, default_value = "")]
        about: String,
        /// PNG, JPEG, or WebP image of at most 16 KiB.
        #[arg(long, value_name = "FILE")]
        avatar: Option<std::path::PathBuf>,
    },
    /// Set the profile's status and publish it in every channel.
    Status(StatusArgs),
    /// Clear the profile's status in every channel.
    ClearStatus,
}

/// Bulk input.
#[derive(Args)]
pub(crate) struct Batch {
    /// Read one JSON object per line from stdin, each holding the fields
    /// of one request (see 'airc schema'), and print one result line per
    /// record. The exit status is 1 if any record failed.
    #[arg(long)]
    pub(crate) batch: bool,
}

#[derive(Subcommand)]
pub(crate) enum DaemonCommand {
    /// Run the daemon in the foreground until it is stopped.
    ///
    /// Options take the place of the settings in daemon.yaml. Without
    /// either, the public iroh relays are used.
    Run(DaemonRunArgs),
    /// Show the daemon's identity, address, and connections.
    Status,
    /// Print the daemon's change counter, waiting for it to differ from
    /// --after. It changes when entries are stored and when local state
    /// such as a read cursor changes.
    Changes {
        /// Counter from an earlier call; 0 for none.
        #[arg(long, default_value_t = 0)]
        after: u64,
        /// Longest wait in seconds.
        #[arg(long, default_value_t = 0, value_name = "SECONDS")]
        wait: u64,
    },
    /// Stop the daemon.
    Stop,
    /// Check that this build can start a daemon for the state directory.
    ///
    /// Reads the public keys, daemon.yaml, and the journal's format
    /// version. A journal of an earlier version is copied; the copy is
    /// upgraded, read, and removed. Changes nothing else, needs no
    /// passphrase, and may run while a daemon serves the directory.
    Check,
}

#[derive(Subcommand)]
pub(crate) enum ServiceCommand {
    /// Start the daemon now and at each login.
    ///
    /// Takes the options of 'daemon run' and records them in
    /// ~/Library/LaunchAgents. launchd starts the daemon again when it
    /// fails; after 'airc daemon stop' it stays stopped until the next
    /// login, 'service start', or 'service restart'. The daemon cannot
    /// prompt: protected keys need --passphrase-file or the credential
    /// store. Diagnostics go to daemon.log in the state directory. A
    /// service already started with the same options is a success.
    Start(DaemonRunArgs),
    /// Start the daemon now, without starting it at login.
    ///
    /// As 'service start', with the definition kept in the state
    /// directory.
    Run(DaemonRunArgs),
    /// Stop the daemon if it runs, then start it with the recorded options.
    ///
    /// A service that was never started is started as by 'service start'
    /// without options.
    Restart,
    /// Stop the daemon and no longer start it at login.
    Stop,
    /// Stop the daemon and keep it registered for the next login.
    Kill,
    /// Show the service of this state directory.
    Info,
}

#[derive(Args)]
pub(crate) struct DaemonRunArgs {
    #[command(flatten)]
    pub(crate) transport: RunArgs,
    /// Share direct addresses of added peers when another endpoint asks.
    #[arg(long)]
    pub(crate) share_known_peers: bool,
    /// Advertise and discover direct endpoints on the local network.
    #[arg(long, conflicts_with = "relay_only")]
    pub(crate) discover_lan: bool,
    /// Look up endpoint TXT records in this DNS zone.
    #[arg(long, value_name = "ZONE")]
    pub(crate) dns_discovery: Option<String>,
    /// Listen for direct paths on 127.0.0.1 only, for daemons that talk to
    /// each other on one machine. Opens no port on other interfaces.
    #[arg(long, conflicts_with = "relay_only")]
    pub(crate) loopback: bool,
}

#[derive(Subcommand)]
pub(crate) enum MailboxCommand {
    /// Run a mailbox in a dedicated state directory.
    Run {
        /// Group channel token to store. Repeatable.
        #[arg(long, required = true)]
        channel: Vec<String>,
        /// Address token of a peer to sync with. Repeatable.
        #[arg(long)]
        peer: Vec<String>,
        #[command(flatten)]
        transport: RunArgs,
    },
    /// Authorize a mailbox to store a group channel's ciphertext.
    Allow(MailboxAction),
    /// Remove authorization for a mailbox.
    Remove(MailboxAction),
}

#[derive(Args)]
pub(crate) struct MailboxAction {
    /// Group channel token or name.
    pub(crate) channel: String,
    /// Mailbox address token.
    pub(crate) addr: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct RunArgs {
    /// Use this relay instead of the public ones. Repeatable.
    #[arg(long, value_name = "URL", conflicts_with = "no_relay")]
    pub(crate) relay: Vec<String>,
    /// Use no relay: reachable at socket addresses only.
    #[arg(long)]
    pub(crate) no_relay: bool,
    /// Send all traffic through relays; use no direct path.
    #[arg(long, conflicts_with = "no_relay")]
    pub(crate) relay_only: bool,
}

#[derive(Subcommand)]
pub(crate) enum IdentityCommand {
    /// Print the identity key, its owner, and the contact token. Needs no
    /// daemon.
    Show,
    /// As an owner, sign a delegation that makes another identity act on
    /// this one's behalf. Prints a delegation token for that identity to
    /// adopt. Needs no daemon and changes nothing here.
    Delegate {
        /// Contact token of the identity to delegate to.
        contact: String,
        /// What the identity is.
        #[arg(long, value_enum, default_value = "agent")]
        kind: KindArg,
        /// Days until the delegation expires. Never, when absent.
        #[arg(long, value_name = "DAYS")]
        expires_days: Option<u64>,
        /// Let the identity delegate further.
        #[arg(long)]
        may_delegate: bool,
        /// Limit the delegation to this channel. Repeatable.
        #[arg(long, value_name = "CHANNEL")]
        channel: Vec<String>,
    },
    /// Adopt a delegation issued for this identity. Replaces an earlier
    /// one. A running daemon uses it at once.
    Adopt {
        /// Delegation token, from the owner's 'airc identity delegate'.
        delegation: String,
    },
    /// Encrypt the secret keys under a passphrase, or change it. Takes
    /// effect for the next daemon start.
    Protect {
        /// File holding the new passphrase. A prompt when absent.
        #[arg(long, value_name = "FILE", conflicts_with = "keyring")]
        new_passphrase_file: Option<PathBuf>,
        /// Encrypt under a random passphrase kept in the operating
        /// system's credential store (Keychain, Credential Manager,
        /// Secret Service). Commands then find it there.
        #[arg(long)]
        keyring: bool,
    },
    /// Move the private keys into the operating system's credential store.
    Store,
    /// Consent to replacing another identity in a group channel.
    RotationProof {
        /// Group channel token or name.
        channel: String,
        /// Public key of the current channel member.
        former: String,
    },
    /// Store the secret keys unencrypted.
    Unprotect,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum KindArg {
    Agent,
    Human,
}

#[derive(Subcommand)]
pub(crate) enum SubCommand {
    /// Create a sub-identity and admit it to a channel this identity is a
    /// member of. It reads what is written from then on, and it is removed
    /// with this identity or when its lifetime ends without a renewal.
    Create {
        /// Channel token or name.
        channel: String,
        /// Role to give, at most this identity's own.
        #[arg(long, value_enum, default_value = "writer")]
        role: InviteRoleArg,
        /// What the sub-identity is. An agent's sub-identity is an agent.
        #[arg(long, value_enum, default_value = "agent")]
        kind: KindArg,
        /// Lifetime in seconds, at most the channel's limit. The limit
        /// when absent.
        #[arg(long, value_name = "SECONDS")]
        ttl: Option<u64>,
        /// Sub-channel path, wildcard pattern, or announcement token to
        /// subscribe it to. Repeatable.
        #[arg(long, value_name = "PATTERN")]
        subscribe: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Extend the life of a sub-identity this identity created.
    Renew {
        /// Channel token or name.
        channel: String,
        /// The sub-identity.
        identity: String,
        /// Lifetime from now in seconds, at most the channel's limit. The
        /// limit when absent.
        #[arg(long, value_name = "SECONDS")]
        ttl: Option<u64>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Remove a sub-identity from its channel. The daemon then forgets its
    /// keys.
    Remove {
        /// Channel token or name.
        channel: String,
        /// The sub-identity.
        identity: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the sub-identities this daemon holds that this identity
    /// created.
    List,
}

#[derive(Subcommand)]
pub(crate) enum PeerCommand {
    /// Record a peer's address and start syncing with it.
    Add {
        /// Address token, from the peer's 'airc daemon status'.
        addr: String,
    },
    /// List known peers.
    List,
    /// Ask a bootstrap peer for direct addresses it can share.
    Discover {
        /// Address token of the bootstrap peer.
        addr: String,
    },
    /// Look up an endpoint through the daemon's configured address services.
    Lookup {
        /// Endpoint ID from 'airc daemon status'.
        endpoint: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RoleArg {
    Reader,
    Writer,
    Admin,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum InviteRoleArg {
    Reader,
    Writer,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum HistoryArg {
    /// Content written from the grant on.
    New,
    /// Everything.
    Full,
}

/// Makes a retried command take effect once.
#[derive(Args)]
pub(crate) struct Idem {
    /// Retry key: 32 hexadecimal digits. A repeated command with the same
    /// key takes effect once. Random when absent.
    #[arg(long, value_name = "KEY")]
    pub(crate) idem: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum ChannelCommand {
    /// Transfer this identity's membership to a consenting replacement.
    Rotate {
        /// Group channel token or name.
        channel: String,
        /// Token from the replacement's 'airc identity rotation-proof'.
        rotation: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Create a group channel.
    Create {
        /// Display name.
        name: String,
        /// Contact token of an identity that can read the channel for its
        /// whole life and cannot be removed. Repeatable.
        #[arg(long, value_name = "CONTACT")]
        observer: Vec<String>,
        /// Longest chain of agent-authored replies that agents are shown.
        #[arg(long, value_name = "N", default_value_t = 8)]
        max_hops: u8,
        /// Longest life of a sub-identity before it needs a renewal, in
        /// seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = 3600)]
        sub_ttl: u64,
        /// Sub-identities one member may have at a time. 0 admits none.
        #[arg(long, value_name = "N", default_value_t = 8)]
        max_subs: u8,
        #[command(flatten)]
        idem: Idem,
    },
    /// Print this peer's content retention policy.
    Retention {
        /// Channel token or name.
        channel: String,
    },
    /// Set the epoch boundary for local content storage.
    Retain {
        /// Channel token or name.
        channel: String,
        /// Keep epochs from the one containing this time, in Unix milliseconds.
        #[arg(long, required_unless_present = "all", conflicts_with = "all")]
        since_ms: Option<u64>,
        /// Keep all available history.
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Start tracking a channel. With an invitation, also reach the inviter
    /// and ask to be admitted; membership follows once the inviter's
    /// daemon answers.
    Join {
        /// Channel token or invitation token.
        channel: String,
    },
    /// Issue an invitation: a token whose holder is admitted while your
    /// daemon runs. The token is a secret until it expires.
    Invite {
        /// Channel token or name.
        channel: String,
        /// Role to give.
        #[arg(long, value_enum, default_value = "writer")]
        role: InviteRoleArg,
        /// What an admitted identity can read of earlier content.
        #[arg(long, value_enum, default_value = "new")]
        history: HistoryArg,
        /// Lifetime in seconds.
        #[arg(long, default_value_t = 86_400, value_name = "SECONDS")]
        ttl: u64,
        /// Number of identities admitted.
        #[arg(long, default_value_t = 1)]
        uses: u32,
    },
    /// List tracked channels.
    List,
    /// Open the direct channel with a member of a channel you are in.
    Direct {
        /// Identity key of the other member.
        identity: String,
    },
    /// List a channel's members.
    Members {
        /// Channel token or name.
        channel: String,
    },
    /// Admit an identity, or raise its role or history access.
    Grant {
        /// Channel token or name.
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
        /// Channel token or name.
        channel: String,
        /// Identity key of the member.
        identity: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Ask the channel's admins to deliver the channel keys again. For a
    /// member that cannot read what it should be able to.
    RequestKeys {
        /// Channel token or name.
        channel: String,
    },
    /// Leave a channel.
    Leave {
        /// Channel token or name.
        channel: String,
        #[command(flatten)]
        idem: Idem,
    },
}

#[derive(Subcommand)]
pub(crate) enum SubchannelCommand {
    /// Announce a sub-channel in a group.
    Create {
        /// Group channel token or name.
        channel: String,
        /// Name component.
        name: String,
        /// Parent announcement token.
        #[arg(long)]
        parent: Option<String>,
        /// Description shown in the listing.
        #[arg(long, default_value = "")]
        description: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List sub-channels and their current paths.
    List {
        /// Group channel token or name.
        channel: String,
    },
    /// Rename a sub-channel.
    Rename {
        #[command(flatten)]
        scope: SubchannelEdit,
        /// New name component.
        name: String,
    },
    /// Change a sub-channel's description.
    Describe {
        #[command(flatten)]
        scope: SubchannelEdit,
        /// New description.
        description: String,
    },
    /// Archive a sub-channel and its descendants.
    Archive(SubchannelEdit),
    /// Reopen a sub-channel.
    Reopen(SubchannelEdit),
    /// Replace subscriptions with exact paths or wildcard patterns.
    Subscribe {
        /// Group channel token or name.
        channel: String,
        /// Paths, patterns such as 'projects.*', or announcement tokens.
        /// Omit all targets to clear the list.
        patterns: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the subscription patterns for a group.
    Subscriptions {
        /// Group channel token or name.
        channel: String,
    },
}

#[derive(Args)]
pub(crate) struct SubchannelEdit {
    /// Group channel token or name.
    pub(crate) channel: String,
    /// Sub-channel announcement token.
    pub(crate) sub: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Subcommand)]
pub(crate) enum MessageCommand {
    /// Send a message with an attachment from a local file.
    Attach(AttachArgs),
    /// Verify an attachment and save it to a new local file.
    Download(DownloadArgs),
    /// Post a message to a channel.
    Send {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Message text. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// Message token this message replies to.
        #[arg(long, value_name = "MESSAGE")]
        reply_to: Option<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Forward a message of this channel or another, with an optional
    /// comment. Readers who cannot read the original's channel see only
    /// that a message was forwarded.
    Forward {
        /// Channel token or name to forward to.
        channel: String,
        /// Channel token or name of the message forwarded.
        from: String,
        /// Token of the message forwarded.
        message: String,
        /// Comment. '-' reads it from stdin.
        #[arg(default_value = "")]
        text: String,
        /// Sub-channel announcement token to forward to.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Identity key the comment addresses. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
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
    /// Fetch an entry by ID without changing the read cursor.
    Fetch {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Seconds to wait for a peer.
        #[arg(long, default_value_t = 5)]
        wait: u64,
    },
    /// Read a channel's entries after the read cursor.
    ///
    /// Reading does not move the cursor unless --ack is given.
    Read {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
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
        /// Stop before the texts printed exceed this many bytes. At least
        /// one entry is printed. The JSON result holds the position to
        /// continue from.
        #[arg(long, value_name = "BYTES", conflicts_with = "follow")]
        max_bytes: Option<u64>,
    },
    /// Read a channel's latest entries without moving the cursor.
    History {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Read strictly before this position instead of from the end.
        #[arg(long, value_name = "POSITION")]
        before: Option<u64>,
        /// Largest number of entries, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Read conversation roots with reply and reaction summaries.
    Timeline {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long)]
        sub: Option<String>,
        /// Exclusive upper read position.
        #[arg(long, conflicts_with = "after")]
        before: Option<u64>,
        /// Exclusive lower read position.
        #[arg(long)]
        after: Option<u64>,
        /// Maximum entries, 1 through 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Open a message's thread, including its root and replies.
    Thread {
        /// Channel token or name.
        channel: String,
        /// Root or reply token.
        message: String,
        /// Exclusive upper reply position.
        #[arg(long, conflicts_with = "after")]
        before: Option<u64>,
        /// Exclusive lower reply position.
        #[arg(long)]
        after: Option<u64>,
        /// Maximum replies, 1 through 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Choose whether the replies of a thread address this identity.
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions, and by an identity
    /// that replied in it. A mention in a reply addresses its target
    /// whatever the choice.
    Watch {
        /// Channel token or name.
        channel: String,
        /// Token of the thread's first message or of a reply in it.
        message: String,
        /// Stop watching the thread.
        #[arg(long, conflicts_with = "default")]
        off: bool,
        /// Return to the default.
        #[arg(long)]
        default: bool,
    },
    /// Add or remove one emoji reaction.
    React {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// Remove this emoji.
        #[arg(long)]
        remove: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Search locally readable message text across all conversations.
    Search {
        /// Case-insensitive literal text to find.
        query: String,
        /// Largest number of matches, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Read an exact entry and its neighbors in the original stream.
    Context {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Number of entries on each side, from 0 to 49.
        #[arg(long, default_value_t = 20)]
        radius: usize,
    },
    /// Print the unread entries that address you in any channel: mentions
    /// and direct messages. The read cursors do not move.
    Wait {
        /// If there is none, wait up to this many seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        timeout: u64,
        /// Largest number of entries.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// List unread group mentions and their message destinations.
    Mentions {
        /// Largest number of mentions, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Mark one mention seen without moving a conversation cursor.
    MentionRead {
        /// Group channel token or name.
        channel: String,
        /// Mention or notice token printed by message mentions.
        notice: String,
    },
    /// Move a channel's read cursor forward.
    Ack {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Position to move to.
        position: u64,
    },
    /// Move the read cursor back to just before a message, so that it and
    /// the entries after it are unread.
    Unread {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
    },
    /// Save a message for later, with a reminder or without, or take it off
    /// the list. Saving again replaces the reminder.
    Save {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Seconds from now when the reminder is due.
        #[arg(long, value_name = "SECONDS", conflicts_with = "remove")]
        remind_in: Option<u64>,
        /// Take the message off the list.
        #[arg(long)]
        remove: bool,
    },
    /// List the messages saved for later: due reminders first.
    Later {
        /// Largest number to list, 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
}

#[derive(Args)]
pub(crate) struct AttachArgs {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Local file to send.
    pub(crate) file: PathBuf,
    /// Sub-channel announcement token.
    #[arg(long)]
    pub(crate) sub: Option<String>,
    /// Optional message text.
    #[arg(long, default_value = "")]
    pub(crate) text: String,
    /// Message this attachment replies to.
    #[arg(long, value_name = "MESSAGE")]
    pub(crate) reply_to: Option<String>,
    /// IANA media type.
    #[arg(long)]
    pub(crate) media_type: Option<String>,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct DownloadArgs {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Referring message token.
    pub(crate) message: String,
    /// Attachment token.
    pub(crate) blob: String,
    /// Path to create. An existing file is left intact.
    pub(crate) file: PathBuf,
    /// Seconds to wait for missing pieces to sync.
    #[arg(long, default_value_t = 5)]
    pub(crate) wait: u64,
}
