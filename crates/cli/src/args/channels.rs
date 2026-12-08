//! Channel roles, membership, and sub-channel grammar.

use airc_daemon::api;
use clap::{Args, Subcommand, ValueEnum};

use super::Idem;

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RoleArg {
    Reader,
    Writer,
    Operator,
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
    /// Apply a certified cutover: close the channel at the certified
    /// boundary and name its successor. Your daemon verifies the evidence
    /// against the channel's migration policy and its own copy of the
    /// channel, then passes it on to the other members' daemons.
    Migrate {
        /// The cutover certificate, in its detached format.
        #[arg(long, value_name = "FILE")]
        certificate: std::path::PathBuf,
        /// The history evidence of the certified boundary.
        #[arg(long, value_name = "FILE")]
        history: std::path::PathBuf,
        /// The successor roster.
        #[arg(long, value_name = "FILE")]
        roster: std::path::PathBuf,
        /// Bootstrap evidence of the channel's first migration policy,
        /// when your daemon has not pinned one.
        #[arg(long, value_name = "FILE")]
        bootstrap: Option<std::path::PathBuf>,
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
    /// Lower a member's role in place. Helpers stay admitted and their roles are capped at the new role.
    Demote {
        /// Channel token or name.
        channel: String,
        /// Identity key of the member.
        identity: String,
        /// New role to give.
        #[arg(long, value_enum)]
        role: RoleArg,
        /// Expected current role, as shown by 'airc channel members'.
        #[arg(long, value_enum)]
        previous: RoleArg,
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
    /// Ask the channel's operators or admins to deliver the channel keys again. For a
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

impl From<RoleArg> for api::Role {
    fn from(role: RoleArg) -> Self {
        match role {
            RoleArg::Reader => Self::Reader,
            RoleArg::Writer => Self::Writer,
            RoleArg::Operator => Self::Operator,
            RoleArg::Admin => Self::Admin,
        }
    }
}

impl From<InviteRoleArg> for api::Role {
    fn from(role: InviteRoleArg) -> Self {
        match role {
            InviteRoleArg::Reader => Self::Reader,
            InviteRoleArg::Writer => Self::Writer,
        }
    }
}

impl From<HistoryArg> for api::History {
    fn from(history: HistoryArg) -> Self {
        match history {
            HistoryArg::New => Self::New,
            HistoryArg::Full => Self::Full,
        }
    }
}
