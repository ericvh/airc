//! Daemon, service, peer, and mailbox grammar.

use clap::{Args, Subcommand};

use super::Idem;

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
    /// Check local file formats and rehearse pending journal upgrades.
    ///
    /// Reads public keys, daemon settings, saved state, sub-identity records,
    /// the profile, and the journal's format version. An older journal is
    /// copied, upgraded and read on the copy, and the copy is removed. This
    /// needs no passphrase and can run while the daemon serves the directory.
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
    /// Require X25519MLKEM768 on peer QUIC connections. By default,
    /// prefer hybrid exchange and accept classical peers.
    #[arg(long)]
    pub(crate) require_hybrid: bool,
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
