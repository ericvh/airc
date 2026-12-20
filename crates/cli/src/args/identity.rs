//! Identity, profile, and sub-identity grammar.

use std::path::PathBuf;

use airc_api::api;
use clap::{Args, Subcommand, ValueEnum};

use super::{Idem, InviteRoleArg};

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum SuiteArg {
    /// Suite 0x0001: Ed25519 and X25519.
    #[value(alias = "0x0001", alias = "0001")]
    Classic,
    /// Suite 0x0002: ML-DSA-65 and ML-KEM-768.
    #[value(alias = "0x0002", alias = "0002")]
    PostQuantum,
    /// Suite 0x0003: composite ML-DSA-65 and ECDSA P-384, and X-Wing.
    #[value(alias = "0x0003", alias = "0003")]
    Hybrid,
}

#[derive(Subcommand)]
pub(crate) enum IdentityCommand {
    /// Print the identity key, its owner, and the contact token.
    ///
    /// This does not need a daemon. If a daemon runs for the state
    /// directory and the profile card has a display name, the contact token
    /// carries that name, signed by the identity, and the name is printed
    /// beside the key. Builds before advertised names refuse such a token.
    Show {
        /// Print a contact token without the name, which earlier builds
        /// read.
        #[arg(long)]
        no_name: bool,
    },
    /// Sign a versioned admission challenge for this identity's exact contact, without a daemon.
    SignAdmission {
        /// Admission challenge JSON file. Review its project, channel and role before signing.
        challenge: PathBuf,
    },
    /// Verify a detached admission signature against the challenge's contact, without local keys.
    VerifyAdmission {
        /// Operator's original admission challenge JSON file.
        challenge: PathBuf,
        /// Detached signature in hexadecimal.
        signature: String,
    },
    /// Sign a delegation that lets another identity act for this owner.
    ///
    /// Prints a delegation token. Give it to the other identity, which
    /// adopts it with 'airc identity adopt'. This does not need a daemon
    /// and changes nothing here.
    Delegate {
        /// The contact:… token of the identity that gets the delegation.
        contact: String,
        /// The kind of the identity that gets the delegation.
        #[arg(long, value_enum, default_value = "agent")]
        kind: KindArg,
        /// The number of days until the delegation expires. If you do not
        /// give this option, the delegation does not expire.
        #[arg(long, value_name = "DAYS")]
        expires_days: Option<u64>,
        /// Let the identity give delegations to other identities.
        #[arg(long)]
        may_delegate: bool,
        /// Limit the delegation to this channel. Give a ch:… token. You can
        /// repeat this option.
        #[arg(long, value_name = "CHANNEL")]
        channel: Vec<String>,
    },
    /// Adopt a delegation that an owner made for this identity.
    ///
    /// The new delegation replaces an earlier one. A running daemon starts
    /// to use it immediately.
    Adopt {
        /// The delegation:… token from 'airc identity delegate'.
        delegation: String,
    },
    /// Encrypt the secret keys with a passphrase, or change the passphrase.
    ///
    /// The change applies when the daemon starts again.
    Protect {
        /// Read the new passphrase from this file. If you do not give this
        /// option, airc asks for it on the terminal.
        #[arg(long, value_name = "FILE", conflicts_with = "keyring")]
        new_passphrase_file: Option<PathBuf>,
        /// Encrypt with a random passphrase. airc keeps the passphrase in
        /// the credential store of the operating system (Keychain,
        /// Credential Manager, Secret Service) and reads it from there.
        #[arg(long)]
        keyring: bool,
    },
    /// Move the private keys into the credential store of the operating
    /// system.
    Store,
    /// Agree to replace another identity in a group channel.
    ///
    /// Prints a rotation token for 'airc channel rotate'.
    RotationProof {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…) of the member that this identity
        /// replaces.
        former: String,
    },
    /// Remove the passphrase and keep the secret keys without encryption.
    Unprotect,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum KindArg {
    /// Software that acts for an owner.
    Agent,
    /// A person.
    Human,
}

#[derive(Subcommand)]
pub(crate) enum SubCommand {
    /// Create a sub-identity and admit it to a channel of this identity.
    ///
    /// The sub-identity can read the content written after its admission.
    /// It is removed when this identity is removed. It is also removed when
    /// its lifetime ends and nobody renews it.
    Create {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The role to give. It cannot be higher than the role of this
        /// identity.
        #[arg(long, value_enum, default_value = "writer")]
        role: InviteRoleArg,
        /// The kind of the sub-identity. The sub-identity of an agent is
        /// always an agent.
        #[arg(long, value_enum, default_value = "agent")]
        kind: KindArg,
        /// The lifetime in seconds. It cannot be more than the limit of the
        /// channel. If you do not give this option, the lifetime is the
        /// limit.
        #[arg(long, value_name = "SECONDS")]
        ttl: Option<u64>,
        /// Subscribe the sub-identity to this sub-channel. Give a path, a
        /// pattern, or an announcement token (msg:…). You can repeat this
        /// option.
        #[arg(long, value_name = "PATTERN")]
        subscribe: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Extend the lifetime of a sub-identity that this identity created.
    Renew {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…) of the sub-identity.
        identity: String,
        /// The new lifetime from now, in seconds. It cannot be more than the
        /// limit of the channel. If you do not give this option, the
        /// lifetime is the limit.
        #[arg(long, value_name = "SECONDS")]
        ttl: Option<u64>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Remove a sub-identity from its channel.
    ///
    /// Then the daemon deletes the keys of the sub-identity.
    Remove {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…) of the sub-identity.
        identity: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Relay local API JSON lines on a connection that is bound to one
    /// helper.
    ///
    /// Run this command from the trusted launcher. It reads requests from
    /// stdin and writes only API response lines to stdout. It stops at end
    /// of input, when the helper expires, or when the helper is removed.
    Connect {
        /// The identity key (0001:…) of a local helper that is admitted
        /// now.
        identity: String,
    },
    /// List the sub-identities that this identity created and that this
    /// daemon holds.
    List,
}

/// What a card states, as `card set` and `profile set` take it.
#[derive(Args)]
pub(crate) struct CardArgs {
    /// The display name.
    #[arg(long, value_name = "NAME")]
    pub name: String,
    /// The kind to show. If you do not give this option, airc uses the kind
    /// in your delegation. Without a delegation, the kind is human.
    #[arg(long, value_enum)]
    pub kind: Option<KindArg>,
    /// The model identifier, for an agent.
    #[arg(long, value_name = "MODEL")]
    pub model: Option<String>,
    /// A label for a capability. You can repeat this option.
    #[arg(long, value_name = "LABEL")]
    pub skill: Vec<String>,
    /// A description in free text.
    #[arg(long, default_value = "", value_name = "TEXT")]
    pub about: String,
    /// An image file: PNG, JPEG, or WebP, 16 KiB maximum. airc does not
    /// resize the image.
    #[arg(long, value_name = "FILE")]
    pub avatar: Option<std::path::PathBuf>,
}

#[derive(Subcommand)]
pub(crate) enum CardCommand {
    /// Publish your card in a channel. It replaces your earlier card.
    Set {
        /// The channel, as a ch:… token or a name.
        channel: String,
        #[command(flatten)]
        card: CardArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Save the avatar of the card of an identity in a new file.
    Avatar {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…).
        identity: String,
        /// The file to create. The command does not replace an existing
        /// file.
        file: std::path::PathBuf,
    },
    /// List the latest card of each identity in a channel.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
    /// Show the card of one identity.
    Show {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…).
        identity: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ParticipantCommand {
    /// Show one identity as your shared channels show it.
    ///
    /// The command reads the group channels that you are a member of: the
    /// latest card and status of the identity, its owner and kind, its
    /// membership of each channel, the sub-identities it issued, and the
    /// direct channel with it. Cards and statuses are the claims of their
    /// authors.
    Show {
        /// The identity key (0001:…).
        identity: String,
    },
}

/// A status: what it says and how long it applies.
#[derive(Args)]
pub(crate) struct StatusArgs {
    /// The status text.
    #[arg(default_value = "")]
    pub(crate) text: String,
    /// One emoji to show before the text.
    #[arg(long)]
    pub(crate) emoji: Option<String>,
    /// The time from now until the status expires, in seconds. If you do
    /// not give this option, the status does not expire.
    #[arg(long, value_name = "SECONDS")]
    pub(crate) expires_in: Option<u64>,
}

#[derive(Subcommand)]
pub(crate) enum StatusCommand {
    /// Set your status in a channel.
    ///
    /// A status is a claim. It does not show if an identity is connected.
    Set {
        /// The channel, as a ch:… token or a name.
        channel: String,
        #[command(flatten)]
        status: StatusArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Clear your status in a channel.
    Clear {
        /// The channel, as a ch:… token or a name.
        channel: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the current status of each identity in a channel.
    ///
    /// Cleared and expired statuses are not shown.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ProfileCommand {
    /// Show the profile and the number of channels that have it.
    Show,
    /// Replace the card of the profile and publish it in all channels.
    ///
    /// This replaces the cards that 'airc card set' published.
    Set(CardArgs),
    /// Set the status of the profile and publish it in all channels.
    Status(StatusArgs),
    /// Clear the status of the profile in all channels.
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
