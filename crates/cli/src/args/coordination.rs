//! Contract, lease, vote, and quorum grammar.

use clap::{Args, Subcommand, ValueEnum};

use super::{Idem, RoleArg};

#[derive(Args)]
pub(crate) struct ElectorateArgs {
    /// Put this owner key in the electorate. You can repeat this option.
    #[arg(long, value_name = "OWNER", conflicts_with = "role")]
    pub(crate) owner: Vec<String>,
    /// Put all owners with this role or a higher role in the electorate.
    /// The default is writer.
    #[arg(long, value_enum)]
    pub(crate) role: Option<RoleArg>,
    /// The agreement of owners that a decision needs.
    #[arg(long, value_enum, default_value = "two-thirds")]
    pub(crate) threshold: ThresholdArg,
    /// Show the lowest eligible candidate as tentative until a quorum
    /// certifies a decision. Use this only if duplicated work is
    /// acceptable.
    #[arg(long)]
    pub(crate) optimistic: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ThresholdArg {
    /// More than half of the owners.
    Majority,
    /// More than two thirds of the owners.
    TwoThirds,
    /// All owners.
    Unanimous,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum BallotArg {
    /// Vote for the proposal.
    Approve,
    /// Vote against the proposal.
    Reject,
}

#[derive(Subcommand)]
pub(crate) enum VoteCommand {
    /// Open a vote on a proposal. Each owner has one ballot.
    Declare {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The text of the proposal.
        name: String,
        /// The deadline for ballots. A ballot after the deadline does not
        /// count. Give Unix milliseconds or an RFC 3339 time, for example
        /// 2026-12-08T18:00:00Z.
        #[arg(long, value_name = "TIME", value_parser = super::timestamp)]
        deadline_ms: u64,
        #[command(flatten)]
        electorate: ElectorateArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// Cast the ballot of your owner.
    Cast {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The vote token (msg:…) that 'airc vote declare' printed.
        #[arg(value_name = "VOTE")]
        contract: String,
        /// Your vote.
        #[arg(value_enum)]
        ballot: BallotArg,
        /// Refuse to sign if the electorate epoch from 'airc --json vote list' changed.
        #[arg(long, value_name = "EPOCH")]
        epoch: Option<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the votes of a channel, their ballots, and their certified
    /// results.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum QuorumCommand {
    /// Declare a lease contract that a quorum of owners certifies.
    Declare {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The name of the contract.
        name: String,
        /// The maximum number of holders of one resource at the same time.
        #[arg(long, default_value_t = 1, value_name = "N")]
        slots: u16,
        /// The duration of a lease, in milliseconds.
        #[arg(long, value_name = "MS")]
        lease_ms: u64,
        /// A holder stops using the resource this number of milliseconds
        /// before its lease ends. This allows for differences between
        /// clocks.
        #[arg(long, default_value_t = 0, value_name = "MS")]
        margin_ms: u64,
        #[command(flatten)]
        electorate: ElectorateArgs,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the quorum contracts of a channel, their candidates, and their
    /// evidence.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
    /// Request a lease of one resource.
    Acquire {
        #[command(flatten)]
        action: QuorumAction,
        /// The name of the resource.
        #[arg(value_name = "RESOURCE")]
        token: String,
        /// Renew the lease automatically if this identity gets it.
        #[arg(long)]
        auto_renew: bool,
    },
    /// Request an extension of a lease.
    Renew(QuorumLeaseAction),
    /// Release a lease.
    Release(QuorumLeaseAction),
    /// Publish the next eligible candidate.
    ///
    /// The daemon usually proposes automatically. Use this command if a
    /// proposal is necessary and none comes.
    Propose(QuorumAction),
    /// Acknowledge a candidate that 'airc quorum list' shows.
    Ack {
        #[command(flatten)]
        action: QuorumAction,
        /// The candidate token from 'airc quorum list'.
        candidate: String,
    },
}

#[derive(Args)]
pub(crate) struct QuorumAction {
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The contract token (msg:…) that 'airc quorum declare' printed.
    pub(crate) contract: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct QuorumLeaseAction {
    #[command(flatten)]
    pub(crate) action: QuorumAction,
    /// The certified grant token from 'airc quorum list'.
    pub(crate) grant: String,
}

#[derive(Subcommand)]
pub(crate) enum ContractCommand {
    /// Declare a lease contract. One member, the arbiter, gives the leases.
    Declare {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The display name of the contract.
        name: String,
        /// The identity key (0001:…) of the arbiter.
        #[arg(long, value_name = "IDENTITY")]
        arbiter: String,
        /// The maximum number of holders of one resource at the same time.
        #[arg(long, default_value_t = 1, value_name = "N")]
        slots: u16,
        /// The duration of a lease, in milliseconds.
        #[arg(long, value_name = "MS")]
        lease_ms: u64,
        /// A holder stops using the resource this number of milliseconds
        /// before its lease ends. This allows for differences between
        /// clocks.
        #[arg(long, default_value_t = 0, value_name = "MS")]
        margin_ms: u64,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the contracts of a channel and the state of their resources.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum LeaseCommand {
    /// Request a lease of a resource and print the request token.
    Request {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The contract token (msg:…) that 'airc contract declare' printed.
        contract: String,
        /// The name of the resource.
        #[arg(value_name = "RESOURCE")]
        token: String,
        /// Renew the lease automatically while this daemon runs. This
        /// setting stays after the daemon starts again.
        #[arg(long)]
        auto_renew: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Request an extension of a lease.
    Renew(LeaseAction),
    /// Cancel a request, or release its lease.
    Release(LeaseAction),
}

#[derive(Args)]
pub(crate) struct LeaseAction {
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The contract token (msg:…) that 'airc contract declare' printed.
    pub(crate) contract: String,
    /// The request token that 'airc lease request' printed.
    pub(crate) request: String,
    #[command(flatten)]
    pub(crate) idem: Idem,
}
