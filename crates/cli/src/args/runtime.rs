//! Daemon, service, peer, and mailbox grammar.

use clap::{Args, Subcommand};

use super::Idem;

#[derive(Subcommand)]
pub(crate) enum DaemonCommand {
    /// Run the daemon in the foreground by default.
    ///
    /// The options replace the settings in daemon.yaml. If there are no
    /// options and no settings, the daemon uses the public iroh relays.
    Run {
        /// Start in a new session and wait up to 30 seconds for readiness.
        /// Requires non-interactive unlock. Discards runtime diagnostics.
        #[cfg(unix)]
        #[arg(long)]
        daemonize: bool,
        #[command(flatten)]
        options: DaemonRunArgs,
    },
    /// Show the identity, the address, and the connections of the daemon.
    Status,
    /// Inspect recent journal and transport events without message contents.
    Activity {
        /// Last event sequence already read from this daemon run.
        #[arg(long)]
        after: Option<u64>,
        /// Include visible participant observations from the last 30 seconds in JSON output.
        #[arg(long)]
        participants: bool,
    },
    /// Print the change counter of the daemon. Wait until it is different
    /// from --after.
    ///
    /// The counter changes when the daemon stores entries. It also changes
    /// when local state changes, for example a read cursor.
    Changes {
        /// The counter from an earlier call. Use 0 if there is no earlier
        /// call.
        #[arg(long, default_value_t = 0, value_name = "N")]
        after: u64,
        /// The maximum time to wait, in seconds.
        #[arg(long, default_value_t = 0, value_name = "SECONDS")]
        wait: u64,
    },
    /// Stop the daemon.
    Stop,
    /// Release the signing hold after a restore.
    ///
    /// When the journal may be an older copy, the daemon writes no entry in
    /// a channel until a peer shows its latest entry there, and signs no
    /// new migration vote. Release the hold only after making sure that
    /// this state directory holds the latest entries and votes its
    /// identities signed. Without --channel, the whole hold ends, migration
    /// votes included.
    ReleaseSigning {
        /// Release this channel only.
        #[arg(long, value_name = "CHANNEL")]
        channel: Option<String>,
    },
    /// Check the local file formats and do a test of pending journal
    /// upgrades.
    ///
    /// The command reads the public keys, the daemon settings, the saved
    /// state, the sub-identity records, the profile, and the format version
    /// of the journal. It copies an older journal, upgrades the copy, reads
    /// it, and then deletes it. The command does not need a passphrase. It
    /// can run while the daemon uses the directory. Text and JSON also
    /// list files with generic temporary names for manual review. An
    /// active writer or another program may own them.
    Check,
    /// Write a consistent copy of the state directory to a new directory.
    ///
    /// The copy holds the keys file, the delegation, the saved state
    /// (saved messages, reminders, watches, cursors, peers), the
    /// sub-identities, the profile, the owner contacts, the settings, the
    /// imported history archives, and the journal with every committed
    /// write. The command can run while the daemon uses the directory.
    /// Pending deletion cleanup returns a retryable error. The destination
    /// must be absent or empty and is created readable by you only. The copy holds the secret keys as keys.json stores them: in
    /// clear unless the keys are protected. To restore, stop the daemon and
    /// start it with --state-dir set to the copy, or move the copy into
    /// place.
    Backup {
        /// The new directory to write the copy to.
        #[arg(long, value_name = "DIR")]
        to: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
pub(crate) enum UpdateCommand {
    /// Report the latest release, whether it is newer than this build, and
    /// the command that installs it.
    ///
    /// The command makes one request, to
    /// https://github.com/hugoferreira/airc/releases/latest, and reads the
    /// release tag from the redirect. It sends no identifier, but GitHub
    /// sees the address of this computer. The command downloads and
    /// installs nothing: Homebrew or the user installs the release, and a
    /// daemon run as a service restarts into it.
    Check,
}

#[derive(Subcommand)]
pub(crate) enum ServiceCommand {
    /// Start the daemon now and at each login.
    ///
    /// The command takes the options of 'daemon run' and records them in
    /// ~/Library/LaunchAgents. If the daemon fails, launchd starts it
    /// again. After 'airc daemon stop', the daemon stays stopped until the
    /// next login, 'service start', or 'service restart'. The daemon cannot
    /// prompt, so protected keys need --passphrase-file or the credential
    /// store. Diagnostics go to daemon.log in the state directory. If the
    /// service already runs with the same options, the command succeeds.
    Start(DaemonRunArgs),
    /// Start the daemon now, but not at login.
    ///
    /// This is the same as 'service start', but the definition is kept in
    /// the state directory.
    Run(DaemonRunArgs),
    /// Stop the daemon if it runs, then start it with the recorded options.
    ///
    /// If the service was never started, the command starts it as 'service
    /// start' does without options.
    Restart,
    /// Stop the daemon and do not start it at login.
    Stop,
    /// Stop the daemon, but start it again at the next login.
    Kill,
    /// Show the service of this state directory.
    Info,
}

#[derive(Args, Clone)]
pub(crate) struct DaemonRunArgs {
    #[command(flatten)]
    pub(crate) transport: RunArgs,
    /// Send the direct addresses of added peers to other endpoints that ask
    /// for them. This lets peers find each other without relays.
    #[arg(long)]
    pub(crate) share_known_peers: bool,
    /// Announce and find direct endpoints on the local network.
    #[arg(long, conflicts_with = "relay_only")]
    pub(crate) discover_lan: bool,
    /// Find endpoints through TXT records in this DNS zone.
    #[arg(long, value_name = "ZONE")]
    pub(crate) dns_discovery: Option<String>,
    /// Listen for direct paths on 127.0.0.1 only. Use this for daemons on
    /// one machine. No port opens on other interfaces.
    #[arg(long, conflicts_with = "relay_only")]
    pub(crate) loopback: bool,
    /// Use a peer connection only after the peer proved that it holds a
    /// pinned peer authentication key. Pin keys with 'airc peer pin'. This
    /// also requires X25519MLKEM768, as --require-hybrid does.
    #[arg(long)]
    pub(crate) require_peer_auth: bool,
    /// Send the display name of the profile card, signed by the identity,
    /// to each connected endpoint. Endpoints that share no channel with you
    /// then see the name beside your key. The name is a claim and is never
    /// an address.
    #[arg(long)]
    pub(crate) advertise_name: bool,
    /// Loopback WebSocket port behind a trusted HTTPS reverse proxy.
    #[arg(long, requires="web_origin",value_parser=clap::value_parser!(u16).range(1..))]
    pub(crate) web_port: Option<u16>,
    /// Exact HTTPS origin serving the WASM client.
    #[arg(long, requires = "web_port")]
    pub(crate) web_origin: Option<String>,
    /// Start from restored state and invalidate outstanding compact capabilities and introductions.
    #[arg(long)]
    pub(crate) restored: bool,
}

#[derive(Subcommand)]
pub(crate) enum MailboxCommand {
    /// Run a mailbox in its own state directory.
    ///
    /// A mailbox stores and forwards the encrypted entries of group
    /// channels. It has no channel keys and cannot read the content.
    Run {
        /// A group channel token (ch:…) to store. Repeat for more channels.
        /// Omit it to accept channel registrations from configured sponsor peers.
        #[arg(long, value_name = "CHANNEL", required_unless_present = "peer")]
        channel: Vec<String>,
        /// The peer:… address token of a peer to sync with. You can repeat
        /// this option.
        #[arg(long, value_name = "ADDR")]
        peer: Vec<String>,
        /// Stop storing new entries when the journal, with its write-ahead
        /// log, holds this many bytes. Entries already held are still
        /// served, and peers keep what the mailbox refuses. The mailbox
        /// stores again below nine tenths of the limit, or after a restart
        /// with a higher one. 'mailbox status' and a warning on stderr
        /// report the stall.
        #[arg(long, value_name = "BYTES", default_value_t = airc_mailbox::DEFAULT_MAX_STORAGE)]
        max_storage: u64,
        /// Listen for Prometheus scrapes on this address. Off by default.
        #[arg(long, value_name = "HOST:PORT")]
        metrics_listen: Option<std::net::SocketAddr>,
        /// Ask the push gateway at this https URL to notify devices that
        /// registered for pushes and are away. The gateway learns a
        /// device's push handle and the time, and no channel or content.
        /// Off by default.
        #[arg(long, value_name = "URL")]
        push_gateway: Option<String>,
        #[command(flatten)]
        transport: RunArgs,
    },
    /// Show the endpoint, the peer authentication key, and the storage of
    /// the mailbox in the state directory.
    ///
    /// Members that run with --require-peer-auth pin the key with 'airc
    /// peer pin ENDPOINT KEY'. The command writes when the directory lacks
    /// them: it creates the state directory and the endpoint and peer
    /// authentication keys, as the first 'mailbox run' would, so that the
    /// key can be pinned before the mailbox first runs. It can run while
    /// the mailbox runs, and then writes nothing.
    Status,
    /// Let a mailbox store the encrypted entries of a group channel. You
    /// must be an admin.
    Allow(MailboxAction),
    /// Stop a mailbox from storing a group channel. You must be an admin.
    Remove(MailboxAction),
    /// Register a mailbox or update its address and key. Requires the writer role or higher.
    Register {
        /// Group channel token or name.
        channel: String,
        /// Mailbox address token from 'mailbox run'.
        addr: String,
        /// Mailbox peer authentication key from 'mailbox status'.
        key: String,
    },
    /// Withdraw your mailbox registration in a group channel.
    Withdraw {
        /// Group channel token or name.
        channel: String,
        /// Mailbox address token.
        addr: String,
    },
    /// Retry sync with a mailbox you sponsor in a group channel.
    Retry {
        /// Group channel token or name.
        channel: String,
        /// Mailbox address token.
        addr: String,
    },
    /// List mailbox registrations, sponsors, and available channel statistics.
    List,
}

#[derive(Args)]
pub(crate) struct MailboxAction {
    /// The group channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The peer:… address token of the mailbox.
    pub(crate) addr: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args, Clone)]
pub(crate) struct RunArgs {
    /// Use this relay, not the public relays. You can repeat this option.
    #[arg(long, value_name = "URL", conflicts_with = "no_relay")]
    pub(crate) relay: Vec<String>,
    /// Use no relay. Peers can then connect only to socket addresses.
    #[arg(long)]
    pub(crate) no_relay: bool,
    /// Send all traffic through relays. Use no direct path.
    #[arg(long, conflicts_with = "no_relay")]
    pub(crate) relay_only: bool,
    /// Accept only peer QUIC connections that use X25519MLKEM768. By
    /// default, the daemon prefers the hybrid exchange but also accepts
    /// classical peers.
    #[arg(long)]
    pub(crate) require_hybrid: bool,
}

impl DaemonRunArgs {
    /// The options as structured fields: `relay`, `no_relay`, `relay_only`,
    /// `require_hybrid`, `require_peer_auth`, `share_known_peers`,
    /// `discover_lan`, `dns_discovery`, `loopback`, and `advertise_name`.
    #[cfg(target_os = "macos")]
    pub(crate) fn fields(&self) -> serde_json::Value {
        serde_json::json!({
            "relay": self.transport.relay,
            "no_relay": self.transport.no_relay,
            "relay_only": self.transport.relay_only,
            "require_hybrid": self.transport.require_hybrid,
            "require_peer_auth": self.require_peer_auth,
            "share_known_peers": self.share_known_peers,
            "discover_lan": self.discover_lan,
            "dns_discovery": self.dns_discovery,
            "loopback": self.loopback,
            "advertise_name": self.advertise_name,
        })
    }

    /// Applies the options over `settings`, each option given taking the
    /// place of its setting.
    pub(crate) fn apply(self, settings: &mut airc_state::settings::Daemon) {
        let Self {
            transport,
            share_known_peers,
            discover_lan,
            dns_discovery,
            loopback: _,
            require_peer_auth: _,
            advertise_name,
            web_port: _,
            web_origin: _,
            restored: _,
        } = self;
        settings.advertise_name |= advertise_name;
        settings.apply_relay_flags(transport.relay_flags());
        settings.share_known_peers |= share_known_peers;
        settings.discover_lan |= discover_lan;
        if dns_discovery.is_some() {
            settings.dns_discovery = dns_discovery;
        }
    }
}

impl RunArgs {
    /// The relay options, as the settings apply them.
    pub(crate) fn relay_flags(self) -> airc_state::settings::RelayFlags {
        airc_state::settings::RelayFlags {
            relay: self.relay,
            no_relay: self.no_relay,
            relay_only: self.relay_only,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum PeerCommand {
    /// Record the address of a peer and start to sync with it.
    Add {
        /// The peer:… address token that 'airc daemon status' prints on the
        /// peer.
        addr: String,
    },
    /// List the known peers.
    List,
    /// Ask a bootstrap peer for the direct addresses that it can share.
    ///
    /// The bootstrap peer must run with --share-known-peers. Give a
    /// returned address to 'airc peer add'.
    Discover {
        /// The peer:… address token of the bootstrap peer.
        addr: String,
    },
    /// Find the address of an endpoint through LAN or DNS discovery.
    ///
    /// The daemon must run with --discover-lan or --dns-discovery. Give the
    /// returned token to 'airc peer add'.
    Lookup {
        /// The endpoint ID that 'airc daemon status' prints on the peer.
        endpoint: String,
    },
    /// Trust a peer authentication key for an endpoint.
    ///
    /// Connections with the endpoint are then authenticated when the peer
    /// proves that it holds the key. The pin replaces an earlier pin for
    /// the endpoint. Get the key from 'airc peer auth show' on the peer,
    /// through a route you already trust.
    Pin {
        /// The endpoint ID that 'airc daemon status' prints on the peer.
        endpoint: String,
        /// The peer authentication key, 0003:…
        key: String,
    },
    /// Remove the pin of an endpoint.
    ///
    /// Removes a pin set by 'airc peer pin' or by an invitation used.
    /// Pins in owner-contacts.yaml stay.
    Unpin {
        /// The endpoint ID.
        endpoint: String,
    },
    /// Show or replace this daemon's peer authentication key.
    #[command(subcommand)]
    Auth(PeerAuthCommand),
}

#[derive(Subcommand)]
pub(crate) enum PeerAuthCommand {
    /// Print this daemon's peer authentication key.
    ///
    /// Give it to the owner of a peer, who pins it with 'airc peer pin'.
    Show,
    /// Print this daemon's endpoint and compact peer authentication fingerprint.
    Fingerprint,
    /// Replace this daemon's peer authentication key with a fresh one.
    ///
    /// Pins of the former key on other daemons then fail. Give the new key
    /// to them again through a route you already trust.
    Rotate,
}
