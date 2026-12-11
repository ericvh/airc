//! Activity paging and seen-state arguments.

use airc_api::api;
use clap::{Args, Subcommand, ValueEnum};

#[derive(Args)]
pub(crate) struct ActivityArgs {
    #[command(subcommand)]
    pub(crate) operation: Option<ActivityCommand>,
    /// Show only rows of this kind.
    #[arg(long, value_enum)]
    pub(crate) kind: Option<Kind>,
    /// Show only rows that are not marked as seen.
    #[arg(long)]
    pub(crate) unread: bool,
    /// Include the acting identity and its notification mutes in the JSON result.
    #[arg(long)]
    pub(crate) include_mutes: bool,
    /// Show only rows whose excerpt contains this text. The match ignores
    /// case.
    #[arg(long, value_name = "TEXT")]
    pub(crate) query: Option<String>,
    /// Show the rows that are older than this cursor. Use the cursor of
    /// the last row of the previous page: the first field with --plain, or
    /// 'next' with --json.
    #[arg(long, value_name = "CURSOR")]
    pub(crate) before: Option<String>,
    /// The maximum number of rows, from 1 to 100.
    #[arg(long, value_name = "N")]
    pub(crate) limit: Option<usize>,
}

#[derive(Subcommand)]
pub(crate) enum ActivityCommand {
    /// Mark activity as seen. This does not move a read cursor.
    Read {
        /// The event token of one row: the first field with --plain.
        #[arg(required_unless_present = "through", conflicts_with = "through")]
        event: Option<String>,
        /// Mark as seen all rows up to and including this cursor.
        #[arg(long, value_name = "CURSOR")]
        through: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Kind {
    /// A message in a direct channel.
    Direct,
    /// A message in a group that mentions this identity.
    Mention,
    /// A reply in a thread that this identity watches.
    Thread,
    /// A change to a task, a lease, or a vote.
    Task,
    /// The reactions to a message of this identity.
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
