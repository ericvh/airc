//! Owner key history and migration grammar.

use std::path::PathBuf;

use clap::Subcommand;

use super::SuiteArg;

#[derive(Subcommand)]
pub(crate) enum OwnerCommand {
    /// Write an enrollment statement: this identity becomes an owner key.
    ///
    /// The statement fixes the owner ID, this identity's keys, and the
    /// recovery policy: the recovery signers, and how many of them can
    /// replace the owner key without its signature. This identity and the
    /// recovery signers endorse the statement with 'airc owner endorse'.
    /// This does not need a daemon.
    Enroll {
        /// A recovery signer's identity key (0001:…). Repeat for each
        /// signer, up to 8. A recovery signer is the identity of another
        /// state directory.
        #[arg(long = "recovery", value_name = "IDENTITY", required = true)]
        recovery: Vec<String>,
        /// How many recovery signers must endorse a recovery.
        #[arg(long, value_name = "N")]
        threshold: u8,
        /// The new file to write the statement to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Write a planned owner key rotation statement.
    ///
    /// The replacement keys are the identity of another state directory,
    /// given as its contact token. The current owner key and the
    /// replacement endorse the statement. This reads the owner key history
    /// that this state directory pins, and does not need a daemon.
    Rotate {
        /// The contact token (contact:…) of the replacement identity.
        #[arg(long, value_name = "CONTACT")]
        replacement: String,
        /// The owner ID (owner:…). The default is the owner whose active
        /// key is this identity.
        #[arg(long, value_name = "OWNER")]
        owner: Option<String>,
        /// The new file to write the statement to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Write an owner key recovery statement.
    ///
    /// The recovery replaces the owner key without its signature: the
    /// recovery policy's threshold of signers and the replacement endorse
    /// it. Run this in a state directory that pins the owner, such as a
    /// recovery signer's. This does not need a daemon.
    Recover {
        /// The owner ID (owner:…).
        #[arg(long, value_name = "OWNER")]
        owner: String,
        /// The contact token (contact:…) of the replacement identity.
        #[arg(long, value_name = "CONTACT")]
        replacement: String,
        /// The new file to write the statement to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Write a statement that changes the recovery policy.
    ///
    /// The change also replaces the owner key. The current and the
    /// replacement owner keys, and a threshold of the current and of the
    /// new recovery signers, endorse it. This does not need a daemon.
    SetRecovery {
        /// The contact token (contact:…) of the replacement identity.
        #[arg(long, value_name = "CONTACT")]
        replacement: String,
        /// A new recovery signer's identity key (0001:…). Repeat for each.
        #[arg(long = "recovery", value_name = "IDENTITY", required = true)]
        recovery: Vec<String>,
        /// How many new recovery signers must endorse a recovery.
        #[arg(long, value_name = "N")]
        threshold: u8,
        /// The owner ID (owner:…). The default is the owner whose active
        /// key is this identity.
        #[arg(long, value_name = "OWNER")]
        owner: Option<String>,
        /// The new file to write the statement to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Endorse a statement with this identity.
    ///
    /// The command verifies the statement and refuses an identity that the
    /// statement does not ask to sign. It needs the passphrase of protected
    /// keys, does not need a daemon, and changes nothing here. Compare the
    /// owner ID it prints with the one you trust.
    Endorse {
        /// The statement file.
        statement: PathBuf,
        /// The new file to write the endorsement to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Verify a statement with its endorsements and pin the history.
    ///
    /// With a running daemon, the daemon records the history and applies
    /// the retirement of replaced keys at once. Without one, the command
    /// records it in the state directory. Submit at each daemon that is to
    /// know the history.
    Submit {
        /// The statement file.
        statement: PathBuf,
        /// An endorsement file. Repeat for each.
        #[arg(long, value_name = "FILE", required = true)]
        endorsement: Vec<PathBuf>,
    },
    /// Show the owner key histories that the daemon pins.
    ///
    /// For each owner: whether one history is in effect, the active key,
    /// the recovery policy, the records, and the retired keys.
    Show {
        /// The owner ID (owner:…). The default is every pinned owner.
        owner: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum MigrationCommand {
    /// Write the first migration policy of a channel.
    ///
    /// The policy names one voter for each owner of the channel's original
    /// anchors: the creator and observers of a group, or the two
    /// identities of a direct channel. The original anchors approve it with
    /// 'airc migration approve'.
    Policy {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Let this identity vote for the owner: OWNER=IDENTITY, with an
        /// owner:… ID or a legacy owner's key. The default voter is the
        /// owner's current key. You can repeat this option.
        #[arg(long, value_name = "OWNER=IDENTITY")]
        voter: Vec<String>,
        /// The votes a certificate needs. The default is the smallest q
        /// with 2q > n + f. A direct channel needs both votes.
        #[arg(long, value_name = "Q")]
        threshold: Option<u16>,
        /// The number f of voters that may be dishonest or compromised.
        #[arg(long, value_name = "F", default_value_t = 0)]
        faults: u16,
        /// The new file to write the policy to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Approve a first migration policy as an original anchor.
    ///
    /// The daemon records that this state directory approved the policy
    /// before it signs, and refuses a different policy for the channel
    /// later.
    Approve {
        /// The policy file.
        policy: PathBuf,
        /// The new file to write the approvals to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Combine a policy and the approvals of every original anchor.
    ///
    /// This does not need a daemon.
    Bootstrap {
        /// The policy file.
        policy: PathBuf,
        /// An approvals file. Repeat for each original anchor.
        #[arg(long, value_name = "FILE", required = true)]
        approval: Vec<PathBuf>,
        /// The new file to write the bootstrap evidence to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Pin the channel's migration policy.
    ///
    /// Give the bootstrap evidence, which the daemon verifies against the
    /// channel's original anchors, or a policy file with the policy ID you
    /// obtained over a trusted route, such as from 'airc migration status'
    /// on a daemon that pinned it.
    Pin {
        /// The bootstrap evidence file.
        #[arg(required_unless_present = "policy", conflicts_with = "policy")]
        bootstrap: Option<PathBuf>,
        /// A policy file. Needs --id.
        #[arg(long, value_name = "FILE", requires = "id")]
        policy: Option<PathBuf>,
        /// The trusted policy ID.
        #[arg(long, value_name = "ID", requires = "policy")]
        id: Option<String>,
    },
    /// Propose a successor channel at what the daemon holds now.
    ///
    /// Writes the proposal, the history evidence of its boundary, and the
    /// successor roster, after the checks a voter's daemon applies.
    Propose {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The successor's suite. The default is the channel's.
        #[arg(long, value_enum)]
        suite: Option<SuiteArg>,
        /// The name of a group successor. The default is the channel's.
        #[arg(long)]
        name: Option<String>,
        /// The hop limit of a group successor.
        #[arg(long, value_name = "N")]
        max_hops: Option<u8>,
        /// The longest life of a sub-identity in a group successor, in
        /// seconds.
        #[arg(long, value_name = "SECONDS")]
        sub_ttl: Option<u64>,
        /// The sub-identities one member of a group successor may have.
        #[arg(long, value_name = "N")]
        max_subs: Option<u8>,
        /// The new file to write the proposal to.
        #[arg(long, value_name = "FILE")]
        proposal: PathBuf,
        /// The new file to write the history evidence to.
        #[arg(long, value_name = "FILE")]
        history: PathBuf,
        /// The new file to write the roster to.
        #[arg(long, value_name = "FILE")]
        roster: PathBuf,
        /// Propose even though contracts with a lease, a waiting request,
        /// or an undecided candidate would stay in the source, where they
        /// end at the boundary.
        #[arg(long)]
        leave_contracts: bool,
    },
    /// Check a proposal against what the daemon holds, before voting.
    Check {
        /// The proposal file.
        #[arg(long, value_name = "FILE")]
        proposal: PathBuf,
        /// The history evidence file.
        #[arg(long, value_name = "FILE")]
        history: PathBuf,
        /// The roster file.
        #[arg(long, value_name = "FILE")]
        roster: PathBuf,
        /// Accept that contracts with a lease, a waiting request, or an
        /// undecided candidate stay in the source, where they end at the
        /// boundary.
        #[arg(long)]
        leave_contracts: bool,
    },
    /// Vote for a proposal with this identity. The daemon must be stopped.
    ///
    /// The command checks that the history evidence and the roster match
    /// the proposal, records the vote so that this owner votes for no other
    /// proposal of the channel, and signs. Run 'airc migration check' with
    /// the daemon running first. Needs the passphrase of protected keys.
    Vote {
        /// The proposal file.
        #[arg(long, value_name = "FILE")]
        proposal: PathBuf,
        /// The history evidence file.
        #[arg(long, value_name = "FILE")]
        history: PathBuf,
        /// The roster file.
        #[arg(long, value_name = "FILE")]
        roster: PathBuf,
        /// A policy file to pin first, for a state directory that holds no
        /// pin of the channel's policy. Needs --policy-id.
        #[arg(long, value_name = "FILE", requires = "policy_id")]
        policy: Option<PathBuf>,
        /// The policy ID you obtained over a trusted route, such as from
        /// 'airc migration status' on a daemon that pinned the policy.
        #[arg(long, value_name = "ID", requires = "policy")]
        policy_id: Option<String>,
        /// The new file to write the vote to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Combine votes into a migration certificate and verify it.
    Certify {
        /// The proposal file.
        #[arg(long, value_name = "FILE")]
        proposal: PathBuf,
        /// A vote file. Repeat for each.
        #[arg(long, value_name = "FILE", required = true)]
        vote: Vec<PathBuf>,
        /// The new file to write the certificate to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Write a group successor's first entries before its cutover applies.
    ///
    /// Run it on the daemon whose identity holds the creator seat of the
    /// roster, once the migration is certified. It writes the successor's
    /// genesis and the grants of its member seats, and saves them to a
    /// file. Once the cutover applies, any daemon that applied it starts
    /// the successor from the file with 'airc migration activate', also
    /// while the creator seat's daemon is offline.
    PrepareActivation {
        /// The certificate file.
        #[arg(long, value_name = "FILE")]
        certificate: PathBuf,
        /// The roster file.
        #[arg(long, value_name = "FILE")]
        roster: PathBuf,
        /// The new file to write the activation to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Start the successor of an applied cutover from its activation file.
    Activate {
        /// The activation file that 'airc migration prepare-activation'
        /// wrote.
        activation: PathBuf,
    },
    /// Abandon migration proposals with this identity's vote. The daemon
    /// must be stopped.
    ///
    /// Use it when the voters locked different proposals of the channel
    /// and none can reach its threshold. The command records the
    /// abandonment, so that this owner never votes for those proposals,
    /// and signs it. Every voter of the policy signs the same proposals;
    /// 'airc migration unlock' combines the signatures. Needs the
    /// passphrase of protected keys.
    Abandon {
        /// The source channel, as a ch:… token.
        channel: String,
        /// The migration ID of a proposal to abandon. Repeat for each.
        #[arg(long, value_name = "ID", required = true)]
        migration: Vec<String>,
        /// A policy file to pin first, for a state directory that holds no
        /// pin of the channel's policy. Needs --policy-id.
        #[arg(long, value_name = "FILE", requires = "policy_id")]
        policy: Option<PathBuf>,
        /// The policy ID you obtained over a trusted route.
        #[arg(long, value_name = "ID", requires = "policy")]
        policy_id: Option<String>,
        /// The new file to write the signature to.
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
    },
    /// Unlock the votes of abandoned proposals.
    ///
    /// Combines the abandonment signatures of every voter of the channel's
    /// policy and records them in the daemon: it then accepts no
    /// certificate of an abandoned proposal, and each voter whose vote
    /// named one may vote again. Run it on every daemon that votes,
    /// certifies, or applies.
    Unlock {
        /// The source channel, as a ch:… token or a name.
        channel: String,
        /// The migration ID of an abandoned proposal. Repeat for each.
        #[arg(long, value_name = "ID", required = true)]
        migration: Vec<String>,
        /// An abandonment signature file. Repeat for each voter.
        #[arg(long, value_name = "FILE", required = true)]
        signature: Vec<PathBuf>,
    },
    /// Show the migration state of a channel.
    ///
    /// The pinned policy, an applied cutover and its successor or dispute,
    /// the predecessor, missing history, pending resends, and abandoned
    /// proposals.
    Status {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
}
