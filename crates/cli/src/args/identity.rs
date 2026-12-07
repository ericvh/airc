//! Identity, profile, and sub-identity grammar.

use std::path::PathBuf;

use airc_daemon::api;
use clap::{Args, Subcommand, ValueEnum};

use super::{Idem, InviteRoleArg};

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum SuiteArg {
    #[value(alias = "0x0001", alias = "0001")]
    Classic,
    #[value(alias = "0x0002", alias = "0002")]
    PostQuantum,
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
    /// Relay local API JSON lines over a connection bound to one helper.
    /// Run from the trusted launcher. Reads stdin and writes only API
    /// response lines to stdout until EOF, expiry, or removal.
    Connect {
        /// Identity token of a currently admitted local helper.
        identity: String,
    },
    /// List the sub-identities this daemon holds that this identity
    /// created.
    List,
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

impl From<KindArg> for api::Kind {
    fn from(kind: KindArg) -> Self {
        match kind {
            KindArg::Human => Self::Human,
            KindArg::Agent => Self::Agent,
        }
    }
}
