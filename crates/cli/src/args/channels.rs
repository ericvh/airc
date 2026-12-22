//! Channel roles, membership, and sub-channel grammar.

use std::path::PathBuf;

use airc_api::api;
use clap::{Args, Subcommand, ValueEnum};

use super::Idem;

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RoleArg {
    /// Can read the channel.
    Reader,
    /// Can read and write.
    Writer,
    /// Can also admit readers and writers, remove ordinary members, and
    /// deliver channel keys.
    Operator,
    /// Can also give elevated roles and full history, and change mailboxes.
    Admin,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum InviteRoleArg {
    /// Can read the channel.
    Reader,
    /// Can read and write.
    Writer,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum HistoryArg {
    /// Only the content written after the grant.
    New,
    /// All content, also the content written before the grant.
    Full,
}

#[derive(Subcommand)]
pub(crate) enum HistoryCommand {
    /// Write a history archive of the channel keys this identity holds.
    ///
    /// The keys are encrypted to the identity that is to import the
    /// archive. The archive also holds the channel entries that the
    /// importing daemon uses to check the keys. An archive larger than
    /// 4 MiB, or any archive with --part-size, is written in parts: FILE
    /// holds the keys and the list of parts, and FILE.part0, FILE.part1, …
    /// hold the entries.
    Export {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The new file to write the archive to.
        #[arg(long, value_name = "FILE")]
        to: std::path::PathBuf,
        /// The contact:… token of the identity that is to import the
        /// archive. The default is the seat of your owner in the successor
        /// of the channel.
        #[arg(long, value_name = "CONTACT")]
        recipient: Option<String>,
        /// Write the archive in parts of at most this many bytes, from 1024
        /// to 4194304.
        #[arg(long, value_name = "BYTES")]
        part_size: Option<usize>,
    },
    /// Import a history archive that was encrypted to this identity.
    ///
    /// The daemon stores the channel entries of the archive and installs
    /// each key that opens one of them. It keeps the archive and imports it
    /// again when it starts. For an archive in parts, the parts are read
    /// from FILE.part0, FILE.part1, … beside FILE; the parts the daemon
    /// already imported are skipped, so an interrupted import continues
    /// where it stopped, and the parts still missing are reported.
    Import {
        /// The file that contains the archive.
        #[arg(long, value_name = "FILE")]
        from: std::path::PathBuf,
    },
}

#[derive(Args)]
pub(crate) struct LifecycleFiles {
    /// Write the preview or unsigned statement and its evidence as JSON to a new file.
    #[arg(long, value_name = "FILE", conflicts_with = "proof")]
    pub out: Option<PathBuf>,
    /// Apply a signed binary proof from FILE, or from stdin with '-'.
    #[arg(long, value_name = "FILE", requires = "confirm")]
    pub proof: Option<PathBuf>,
    /// Confirm the exact ch:… group token named in the proof.
    #[arg(long, value_name = "CHANNEL_TOKEN", requires = "proof")]
    pub confirm: Option<String>,
}

#[derive(Args)]
pub(crate) struct LifecycleDraftFiles {
    /// JSON draft written by channel archive or channel delete.
    #[arg(long, value_name = "FILE")]
    pub draft: PathBuf,
    /// Creating owner's signed record. Supply the whole current path from
    /// enrollment, in order, when authority follows an owner history.
    #[arg(long = "owner-record", value_name = "FILE")]
    pub owner_records: Vec<PathBuf>,
    /// Detached evidence of a permanent seat transfer. Repeat as needed.
    #[arg(long = "seat-transfer", value_name = "FILE")]
    pub seat_transfers: Vec<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum LifecycleActionArg {
    Archive,
    Delete,
}

#[derive(Args)]
pub(crate) struct LifecycleApproveArgs {
    /// Decision to sign. The draft must match it.
    #[arg(value_enum)]
    pub action: LifecycleActionArg,
    #[command(flatten)]
    pub draft: LifecycleDraftFiles,
    /// Confirm the exact ch:… group token from the draft.
    #[arg(long, value_name = "CHANNEL_TOKEN")]
    pub confirm: String,
    /// Sign for this original observer seat. The default prefers the
    /// creating-owner approval if the key can fill both roles.
    #[arg(long, value_name = "IDENTITY")]
    pub observer: Option<String>,
    /// Write the complete proof instead of a detached approval. This works
    /// when the new approval and every supplied approval cover all seats.
    #[arg(long)]
    pub complete: bool,
    /// Other detached approvals to combine with this signature.
    #[arg(long = "approval", value_name = "FILE", requires = "complete")]
    pub approvals: Vec<PathBuf>,
    /// New file for the detached approval or complete binary proof.
    #[arg(long, value_name = "FILE")]
    pub to: PathBuf,
}

#[derive(Args)]
pub(crate) struct LifecycleCertifyArgs {
    #[command(flatten)]
    pub draft: LifecycleDraftFiles,
    /// One detached approval per required authority. Repeat for each seat.
    #[arg(long = "approval", value_name = "FILE", required = true)]
    pub approvals: Vec<PathBuf>,
    /// New file for the complete binary proof.
    #[arg(long, value_name = "FILE")]
    pub to: PathBuf,
}

#[derive(Subcommand)]
pub(crate) enum ChannelCommand {
    /// Sign an exact archive or deletion draft with the stopped authority.
    LifecycleApprove(LifecycleApproveArgs),
    /// Verify detached approvals and assemble a signed proof without a daemon.
    LifecycleCertify(LifecycleCertifyArgs),
    /// Preview an archive or apply a signed archive proof.
    Archive {
        /// Group name or channel token.
        channel: String,
        /// Allow a statement for a partial boundary after the catch-up window.
        #[arg(long, conflicts_with = "proof")]
        accept_partial: bool,
        /// Milliseconds to give peers to fill a partial boundary.
        #[arg(long, value_name = "MS", conflicts_with = "proof")]
        wait_ms: Option<u64>,
        #[command(flatten)]
        input: LifecycleFiles,
    },
    /// Prepare a deletion statement or apply a signed deletion proof.
    Delete {
        /// Group name or channel token.
        channel: String,
        #[command(flatten)]
        input: LifecycleFiles,
    },
    /// Show the local archive or deletion decision and purge progress.
    Lifecycle {
        /// Group name or channel token. Use the token after deletion.
        channel: String,
    },
    /// Give the membership of this identity to a replacement identity.
    ///
    /// This applies to a group channel. The replacement must agree first
    /// with 'airc identity rotation-proof'.
    Rotate {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The token that 'airc identity rotation-proof' printed for the
        /// replacement.
        rotation: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Create a group channel and print its ch:… token.
    Create {
        /// The display name. Other channels can have the same name.
        name: String,
        /// Give this identity read access for the full life of the channel.
        /// Nobody can remove it. Give its contact:… token. You can repeat
        /// this option.
        #[arg(long, value_name = "CONTACT")]
        observer: Vec<String>,
        /// The maximum number of agent replies in one chain of replies.
        /// Agents do not get the replies after this limit. This stops
        /// agents that answer each other without end.
        #[arg(long, value_name = "N", default_value_t = 8)]
        max_hops: u8,
        /// The maximum lifetime of a sub-identity, in seconds. After this
        /// time, the sub-identity must be renewed.
        #[arg(long, value_name = "SECONDS", default_value_t = 3600)]
        sub_ttl: u64,
        /// The maximum number of sub-identities that one member can have at
        /// the same time. 0 permits no sub-identities.
        #[arg(long, value_name = "N", default_value_t = 8)]
        max_subs: u8,
        #[command(flatten)]
        idem: Idem,
    },
    /// Set or clear the forge that a group channel links references to.
    ///
    /// Clients show 'owner/name#12', 'owner/name!3' and 'owner/name@a1b2c3d'
    /// in its messages as links to that issue, change request or commit.
    /// The setting applies to the main stream and to every sub-channel that
    /// has no forge of its own. With --sub, it applies to that sub-channel
    /// and the sub-channels below it. You must be an admin.
    Forge {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The announcement token (msg:…) of a sub-channel.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// A GitHub repository, as owner/name.
        #[arg(
            long,
            value_name = "REPOSITORY",
            required_unless_present_any = ["gitlab", "clear"],
            conflicts_with_all = ["gitlab", "clear"]
        )]
        github: Option<String>,
        /// A GitLab project, as group/name or with nested groups.
        #[arg(long, value_name = "PROJECT", conflicts_with = "clear")]
        gitlab: Option<String>,
        /// The web address of the forge. The default is https://github.com
        /// or https://gitlab.com.
        #[arg(long, value_name = "URL", conflicts_with = "clear")]
        url: Option<String>,
        /// Remove the setting. A sub-channel then uses the forge of its
        /// parent or of the channel.
        #[arg(long)]
        clear: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Show or set the channel policy: whether authors may edit their
    /// messages, and whether operators may retract messages of readers and
    /// writers.
    ///
    /// Without --edits or --operator-retraction, show the policy. Setting
    /// it requires the admin role. A channel without a policy allows edits
    /// and denies operator retraction. A direct channel has no policy.
    Policy {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// Allow (on) or deny (off) edits.
        #[arg(long, value_name = "on|off", value_parser = on_off)]
        edits: Option<bool>,
        /// Allow (on) or deny (off) retraction by operators.
        #[arg(long, value_name = "on|off", value_parser = on_off)]
        operator_retraction: Option<bool>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Read or publish the group guide.
    Guide {
        #[command(subcommand)]
        command: ChannelGuideCommand,
    },
    /// Show which content this peer keeps for a channel.
    ///
    /// The result shows the requested cutoff and the key epoch where the
    /// kept content starts.
    Retention {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
    /// Set which content this peer keeps for a channel.
    ///
    /// The peer keeps the full key epoch that contains the cutoff, and all
    /// later epochs. It deletes older content locally. This setting has no
    /// effect on other peers. You can set it before you join the channel.
    Retain {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Keep the key epoch that contains this time, and all later epochs.
        /// Give Unix milliseconds or an RFC 3339 time, for example
        /// 2026-12-08T18:00:00Z.
        #[arg(
            long,
            value_name = "TIME",
            value_parser = super::timestamp,
            required_unless_present = "all",
            conflicts_with = "all"
        )]
        since_ms: Option<u64>,
        /// Keep all the history that peers can supply.
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Start to track a channel.
    ///
    /// With an invitation token, the daemon also connects to the inviter
    /// and asks for admission. The membership starts when the daemon of
    /// the inviter answers.
    Join {
        /// A channel token, a full invitation, or '-' to read an invitation
        /// from stdin. Use stdin for compact invitations.
        channel: String,
    },
    /// Read a full or compact invitation from stdin and approve it for the
    /// primary identity. Prints a single-use reference and makes no connection.
    JoinStage,
    /// Read a single-use invitation approval from stdin and start admission.
    JoinApproved,
    /// Retry a compact invitation previously supplied to this daemon.
    JoinResume {
        /// The channel token.
        channel: String,
    },
    /// Cancel retries for a compact invitation previously supplied to this daemon.
    JoinCancel {
        /// The channel token.
        channel: String,
    },
    /// Apply a certified cutover to a successor channel.
    ///
    /// This closes the channel at the certified boundary and names its
    /// successor. Your daemon verifies the evidence against the migration
    /// policy of the channel and against its own copy of the channel. Then
    /// it sends the evidence to the daemons of the other members.
    Migrate {
        /// The file that contains the migration certificate, in its detached
        /// format.
        #[arg(long, value_name = "FILE")]
        certificate: std::path::PathBuf,
        /// The file that contains the history evidence of the certified
        /// boundary.
        #[arg(long, value_name = "FILE")]
        history: std::path::PathBuf,
        /// The file that contains the roster of the successor channel.
        #[arg(long, value_name = "FILE")]
        roster: std::path::PathBuf,
        /// The file that contains the bootstrap evidence of the first
        /// migration policy of the channel. Give it if your daemon has not
        /// pinned a policy.
        #[arg(long, value_name = "FILE")]
        bootstrap: Option<std::path::PathBuf>,
    },
    /// Export or import a history archive: the keys of a channel's history.
    ///
    /// An archive gives a recovered owner's new identity the keys of a
    /// channel that a certified cutover closed, without a peer that holds
    /// them.
    History {
        #[command(subcommand)]
        command: HistoryCommand,
    },
    /// Make an invitation token.
    ///
    /// The daemon admits a holder of the token while it runs. Keep the token
    /// secret until it expires.
    Invite {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The role that an admitted identity gets.
        #[arg(long, value_enum, default_value = "writer")]
        role: InviteRoleArg,
        /// The content that an admitted identity can read.
        #[arg(long, value_enum, default_value = "new")]
        history: HistoryArg,
        /// The time until the token expires, in seconds.
        #[arg(long, default_value_t = 86_400, value_name = "SECONDS")]
        ttl: u64,
        /// The number of identities that the token can admit.
        #[arg(long, default_value_t = 1, value_name = "N")]
        uses: u32,
        /// Leave your advertised name out of the token. Builds before
        /// advertised names refuse a token that carries one.
        #[arg(long)]
        no_name: bool,
        /// Issue a compact invitation for an upgraded hybrid peer.
        #[arg(long, conflicts_with = "no_name")]
        compact: bool,
    },
    /// List the channels that this daemon tracks.
    List,
    /// Open the direct channel with a member of a channel that you are in.
    ///
    /// This writes nothing.
    Direct {
        /// The identity key (0001:…) of the other member.
        identity: String,
    },
    /// List the members of a channel and their roles.
    Members {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
    /// Admit an identity, or give a member a higher role or more history.
    Grant {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The contact:… token of the identity. 'airc identity show'
        /// prints it.
        contact: String,
        /// The role to give.
        #[arg(long, value_enum, default_value = "writer")]
        role: RoleArg,
        /// The content that the identity can read.
        #[arg(long, value_enum, default_value = "new")]
        history: HistoryArg,
        #[command(flatten)]
        idem: Idem,
    },
    /// Give a member a lower role. The member stays in the channel.
    ///
    /// The helpers of the member stay admitted. A helper role that is
    /// higher than the new role decreases to the new role.
    Demote {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…) of the member.
        identity: String,
        /// The new role.
        #[arg(long, value_enum)]
        role: RoleArg,
        /// The role that you expect the member to have now, as 'airc
        /// channel members' shows it.
        #[arg(long, value_enum)]
        previous: RoleArg,
        #[command(flatten)]
        idem: Idem,
    },
    /// Remove a member.
    ///
    /// New keys encrypt the content written after the removal.
    Revoke {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The identity key (0001:…) of the member.
        identity: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Preview membership revocation across channels where you hold the creator seat.
    RevokeAll {
        /// Identity key of the participant to remove.
        identity: String,
        /// Apply the plan. Without this flag the command only previews it.
        #[arg(long)]
        apply: bool,
    },
    /// Ask the operators and admins of a channel to send the channel keys
    /// again.
    ///
    /// Use this if you cannot read content that your role permits.
    RequestKeys {
        /// The channel, as a ch:… token or a name.
        channel: String,
    },
    /// Leave a channel.
    Leave {
        /// The channel, as a ch:… token or a name.
        channel: String,
        #[command(flatten)]
        idem: Idem,
    },
}

#[derive(Subcommand)]
pub(crate) enum ChannelGuideCommand {
    /// Show the guide and its provenance as the acting identity.
    Show {
        /// The group channel token or name.
        channel: String,
        /// Omit the Markdown if this revision is still current.
        #[arg(long, value_name = "REVISION")]
        known_revision: Option<String>,
    },
    /// Publish a UTF-8 Markdown file as the group guide. Admins only.
    Set {
        /// The group channel token or name.
        channel: String,
        /// Markdown file of at most 8 KiB.
        file: PathBuf,
        /// Refuse the write if this revision has changed.
        #[arg(long, value_name = "REVISION")]
        expected_revision: Option<String>,
        /// Refuse the first publication if a revision already exists.
        #[arg(long, conflicts_with = "expected_revision")]
        expected_unset: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Clear the current guide. Admins only.
    Clear {
        /// The group channel token or name.
        channel: String,
        /// Refuse the write if this revision has changed.
        #[arg(long, value_name = "REVISION")]
        expected_revision: Option<String>,
        #[command(flatten)]
        idem: Idem,
    },
}

#[derive(Subcommand)]
pub(crate) enum ContactCommand {
    /// Ask FIRST privately before inviting SECOND. Use full signing identities.
    Introduce {
        /// First participant to ask.
        first: String,
        /// Second participant to ask.
        second: String,
    },
    /// Review outgoing introductions and received contacts.
    Introductions {
        /// Continue from a previous page.
        #[arg(long)]
        after: Option<String>,
    },
    /// Show pending introductions. A dishonest introducer could substitute contact keys.
    Requests {
        /// Continue a previous scan, including after an empty page.
        #[arg(long)]
        after: Option<String>,
    },
    /// Export this exact signed request for the owner's local review.
    Evidence {
        /// Local introduction request.
        request: String,
    },
    /// Owner permission for one agent request and chosen signing identity.
    Permit {
        /// Signed request from contact evidence.
        evidence: String,
        /// Full identity of the receiving agent.
        #[arg(long)]
        agent: String,
        /// Full signing identity selected by the agent.
        #[arg(long)]
        contact: String,
        /// Verified introducer for this exchange only.
        #[arg(long)]
        trust_introducer: String,
    },
    /// Reserve a separate identity without approving the request.
    PreparePrivate {
        /// Local introduction request.
        request: String,
        /// Existing owner-only directory for the new identity.
        #[arg(long)]
        root: PathBuf,
        /// Separate passphrase file. Prompts twice if omitted.
        #[arg(long)]
        private_passphrase_file: Option<PathBuf>,
    },
    /// Install a delivered contact and print the separate state directory.
    InstallPrivate {
        /// Local introduction request.
        request: String,
        /// Original owner-only private root.
        #[arg(long)]
        root: PathBuf,
        /// Private passphrase file. Prompts twice if omitted.
        #[arg(long)]
        private_passphrase_file: Option<PathBuf>,
    },
    /// Approve sharing your primary contact or a separate private identity. A dishonest introducer could substitute keys.
    Accept {
        /// The exact request from contact requests.
        request: String,
        /// Trust this full introducer identity to confirm keys for this exchange only.
        #[arg(long, value_name = "IDENTITY")]
        trust_introducer: String,
        /// Signed owner permission required for agents.
        #[arg(long)]
        permission: Option<String>,
        /// Choose an independent identity under this owner-only directory.
        #[arg(long)]
        private_root: Option<PathBuf>,
        /// Private passphrase file. Prompts twice if omitted.
        #[arg(long, requires = "private_root")]
        private_passphrase_file: Option<PathBuf>,
        /// Share this daemon's configured relays with the other participant,
        /// for this exchange only, so that it can reach you without
        /// discovery. contact requests lists them. Nothing is shared on the
        /// public relays or without relays. For a private identity, a relay
        /// shared with the primary identity can link the two. Refused for
        /// an agent.
        #[arg(long)]
        share_route_hints: bool,
    },
    /// Decline a request or withdraw local consent before contact release.
    Decline {
        /// The local request reference.
        request: String,
    },
    /// Silently dismiss a pending introduction.
    Dismiss {
        /// The local request reference.
        request: String,
    },
    /// Block this request's introducer for the local identity, including future requests.
    BlockIntroducer {
        /// The local request reference.
        request: String,
    },
    /// Print the contact saved for this private identity by an introduction.
    /// Reads local state without contacting the peer.
    Introduced,
    /// Issue a compact bearer token for this daemon's hybrid identity.
    Issue {
        /// Lifetime in seconds, up to seven days.
        #[arg(long, default_value_t = 86400, value_name = "SECONDS")]
        ttl: u64,
    },
    /// Read a compact token from stdin and return a reference for MCP without dialing.
    Stage,
    /// Return a verified full contact from stdin or from a staged reference.
    Resolve {
        /// Consume this daemon's staged contact reference instead of reading stdin.
        #[arg(long, value_name = "REFERENCE")]
        reference: Option<String>,
    },
    /// Withdraw a compact contact. The reference is in the JSON issue result.
    Withdraw {
        /// The issuance reference.
        reference: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum SubchannelCommand {
    /// Announce a sub-channel in a group channel. You must be an operator
    /// or an admin.
    Create {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The name of the sub-channel: one component of its path. Use
        /// lowercase ASCII letters, digits, hyphens, and underscores.
        name: String,
        /// Put the new sub-channel below this one. Give the announcement
        /// token (msg:…) of the parent.
        #[arg(long, value_name = "SUBCHANNEL")]
        parent: Option<String>,
        /// The description that the list shows.
        #[arg(long, default_value = "", value_name = "TEXT")]
        description: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the sub-channels of a group channel and their current paths.
    List {
        /// The group channel, as a ch:… token or a name.
        channel: String,
    },
    /// Change the name of a sub-channel. You must be an operator or an
    /// admin.
    Rename {
        #[command(flatten)]
        scope: SubchannelEdit,
        /// The new name: one component of the path. Use lowercase ASCII
        /// letters, digits, hyphens, and underscores.
        name: String,
    },
    /// Change the description of a sub-channel. You must be an operator or
    /// an admin.
    Describe {
        #[command(flatten)]
        scope: SubchannelEdit,
        /// The new description.
        description: String,
    },
    /// Archive a sub-channel and all sub-channels below it.
    ///
    /// An archived sub-channel does not accept new local messages. You must be
    /// an operator or an admin.
    Archive(SubchannelEdit),
    /// Open an archived sub-channel again. You must be an operator or an
    /// admin.
    Reopen(SubchannelEdit),
    /// Replace the list of sub-channels that this identity receives.
    ///
    /// The list controls transfer only. The epoch keys still control read
    /// access.
    Subscribe {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The sub-channels: exact paths, patterns such as 'projects.*', or
        /// announcement tokens (msg:…). Give no value to clear the list.
        patterns: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the subscription patterns of a group channel.
    Subscriptions {
        /// The group channel, as a ch:… token or a name.
        channel: String,
    },
}

#[derive(Args)]
pub(crate) struct SubchannelEdit {
    /// The group channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The announcement token (msg:…) of the sub-channel.
    #[arg(value_name = "SUBCHANNEL")]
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

/// Parses `on` or `off`.
fn on_off(value: &str) -> Result<bool, String> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("expected on or off".to_owned()),
    }
}
