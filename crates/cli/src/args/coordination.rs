//! Contract, lease, vote, and quorum grammar.

use clap::{Args, Subcommand, ValueEnum};

use super::{Idem, RoleArg};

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
