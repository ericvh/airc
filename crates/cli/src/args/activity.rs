//! Activity paging and seen-state arguments.

use airc_daemon::api;
use clap::{Args, Subcommand, ValueEnum};

#[derive(Args)]
pub(crate) struct ActivityArgs {
    #[command(subcommand)]
    pub(crate) operation: Option<ActivityCommand>,
    /// Include only this category.
    #[arg(long, value_enum)]
    pub(crate) kind: Option<Kind>,
    /// Include unseen items only.
    #[arg(long)]
    pub(crate) unread: bool,
    /// Filter activity excerpts by text.
    #[arg(long)]
    pub(crate) query: Option<String>,
    /// Continue fetching older rows from this cursor.
    #[arg(long)]
    pub(crate) before: Option<String>,
    /// Number of rows to return, 1 through 100.
    #[arg(long)]
    pub(crate) limit: Option<usize>,
}

#[derive(Subcommand)]
pub(crate) enum ActivityCommand {
    /// Mark activity seen without moving a message cursor.
    Read {
        /// Source entry token of a row.
        #[arg(required_unless_present = "through", conflicts_with = "through")]
        event: Option<String>,
        /// Mark every row through this cursor seen.
        #[arg(long)]
        through: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Kind {
    Direct,
    Mention,
    Thread,
    Task,
    Reaction,
}

impl From<Kind> for api::ActivityKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Direct => Self::Direct,
            Kind::Mention => Self::Mention,
            Kind::Thread => Self::Thread,
            Kind::Task => Self::Task,
            Kind::Reaction => Self::Reaction,
        }
    }
}
