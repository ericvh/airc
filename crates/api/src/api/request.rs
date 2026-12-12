//! Request grammar and identity selection.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// One request line: a [`Request`] and the identity it acts as.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Call {
    /// Identity token of the daemon's own identity or of a sub-identity it
    /// holds. The daemon's own identity when absent on a trusted connection.
    /// A connection bound with `sub_bind` refuses identity overrides.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<String>,
    /// The request.
    #[serde(flatten)]
    pub request: Request,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("identity_override", &self.acting.is_some())
            .field("request", &self.request)
            .finish()
    }
}

/// A request. `idem` is a retry key of 32 hexadecimal digits: a repeated
/// request with the same key takes effect once. The daemon picks a random
/// key when it is absent.
///
/// `channel` takes a channel token or, except in `channel_join`, the name of
/// a tracked channel. A name that no tracked channel has is refused with
/// `unknown_channel`, and one that several have with `ambiguous_channel`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Register a browser verification key for a held helper.
    WebIssue {
        /// Exact helper.
        identity: String,
        /// Approved HTTPS origin.
        origin: String,
        /// Login verification key.
        public_key: String,
        /// Optional shorter lifetime.
        ttl_ms: Option<u64>,
        /// Replace this login of the same helper atomically.
        replace: Option<String>,
    },
    /// Invalidate a browser login.
    WebRevoke {
        /// Login identifier.
        id: String,
    },
    /// Offer anonymous reader admission for one group.
    WebOffer {
        /// Group channel.
        channel: String,
        /// Approved HTTPS origin.
        origin: String,
        /// Maximum duration of each admission.
        ttl_ms: u64,
    },
    /// Withdraw anonymous reader admission and invalidate its guests.
    WebWithdraw {
        /// Group channel.
        channel: String,
    },
    /// List browser registrations and offers without verification keys.
    WebList,
    /// Reports [`Status`].
    Status,
    /// Read recent daemon activity metadata as the primary identity.
    /// Result: [`DaemonActivity`].
    DaemonActivity {
        /// Return observations after this sequence, starting at zero by default.
        after: Option<u64>,
    },
    /// Waits until what clients read changes: entries stored, or local
    /// state such as read cursors. Answers at once when the daemon's change
    /// counter differs from `after`, else when it changes or `wait_ms`
    /// passes. Result: [`Changes`].
    Changes {
        /// The counter from an earlier answer; 0 for none.
        #[serde(default)]
        after: u64,
        /// Longest wait in milliseconds, at most 300 000.
        #[serde(default)]
        wait_ms: u64,
    },
    /// Stops the daemon. Result: `{}`.
    Stop,
    /// Copies a consistent state snapshot. Primary identity only. Result: [`Backup`].
    DaemonBackup {
        /// Absolute destination in the daemon's filesystem, absent or empty.
        to: BackupPath,
    },
    /// Releases the signing hold (ADR 0037) after the owner established
    /// that the state directory holds the latest entries and votes it
    /// signed: for `channel` alone, or the whole hold, migration votes
    /// included. Primary identity only. Result: [`SigningRelease`].
    SigningRelease {
        /// Channel token or name; absent releases the whole hold.
        #[serde(default)]
        channel: Option<String>,
    },
    /// Reads the identity's delegation chain from the state directory
    /// again. Result: [`Status`].
    IdentityReload,
    /// Verifies and stores the daemon identity's delegation. Result: [`Status`].
    IdentityAdopt {
        /// Signed delegation-chain token for this daemon's identity.
        delegation: String,
    },
    /// Consents to replacing a member of a group. Result: [`RotationOffer`].
    IdentityRotationProof {
        /// Group channel token.
        channel: String,
        /// Former member's public identity.
        former: String,
    },
    /// Records how to reach a peer and starts syncing with it. Result:
    /// [`Peer`].
    PeerAdd {
        /// Address token of the peer.
        addr: String,
    },
    /// Lists known peers. Result: `{"peers":[Peer]}`.
    PeerList,
    /// Requests direct peer addresses from a bootstrap endpoint.
    /// Result: `{"peers":[PeerHint]}`.
    PeerDiscover {
        /// Address token of the bootstrap endpoint.
        addr: String,
    },
    /// Looks up an endpoint through the configured address services.
    /// Result: [`PeerHint`].
    PeerLookup {
        /// Endpoint ID in hexadecimal.
        peer: String,
    },
    /// Pins a peer authentication key for an endpoint, in place of an
    /// earlier pin for it. Result: [`PeerPin`].
    PeerPin {
        /// Endpoint ID in hexadecimal.
        peer: String,
        /// Peer authentication key as `0003:<hex>`.
        key: String,
    },
    /// Removes the pin of an endpoint that `peer_pin` or an invitation
    /// stored. Pins of `owner-contacts.yaml` stay. Result:
    /// `{peer: string, removed: boolean}`.
    PeerUnpin {
        /// Endpoint ID in hexadecimal.
        peer: String,
    },
    /// Reports this daemon's peer authentication key. Result:
    /// [`PeerAuthKey`].
    PeerAuthShow,
    /// Replaces this daemon's peer authentication key with a fresh one.
    /// Pins of the former key on other daemons then fail. Result:
    /// [`PeerAuthKey`].
    PeerAuthRotate,
    /// Creates a group channel. Result: [`Channel`].
    ChannelCreate {
        /// Display name.
        name: String,
        /// Contact tokens of permanent readers.
        #[serde(default)]
        observers: Vec<String>,
        /// Longest chain of agent-authored replies delivered to agents. 8
        /// when absent.
        #[serde(default)]
        max_hops: Option<u8>,
        /// Longest life of a sub-identity before it needs a renewal, in
        /// milliseconds. One hour when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_ttl_ms: Option<u64>,
        /// Sub-identities one member may have at a time. 8 when absent; 0
        /// admits none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_subs: Option<u8>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Starts tracking a group channel. Given an invitation token, also
    /// reaches the inviter and asks to be admitted. Result: [`Channel`].
    ChannelJoin {
        /// Channel token or invitation token.
        channel: String,
    },
    /// Approves an exact invitation for the daemon's primary identity.
    /// Does not contact the inviter. Result: [`InvitationApproval`].
    ChannelJoinStage {
        /// Full or compact invitation provided by the local operator.
        token: String,
    },
    /// Consumes a local invitation approval and starts admission.
    /// Result: [`ApprovedJoin`].
    ChannelJoinApproved {
        /// Single-use reference returned by `channel_join_stage`.
        approval: String,
    },
    /// Applies a certified cutover of a channel this daemon holds: closes
    /// the source at the certified boundary and names its successor. The
    /// evidence is verified against the source's pinned migration policy,
    /// or the first policy in `bootstrap`, and against this replica. Each
    /// part is the hexadecimal encoding of its detached format. Result:
    /// [`Channel`], the source.
    ChannelMigrate {
        /// Migration certificate.
        certificate: String,
        /// History evidence of the certified boundary.
        history: String,
        /// Successor roster.
        roster: String,
        /// Bootstrap evidence of the source's first migration policy.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bootstrap: Option<String>,
    },
    /// Exports the source epoch keys this identity holds as a history
    /// archive: the keys sealed to `recipient`'s KEM key, with the source
    /// envelopes that check them. Without `recipient`, the keys are sealed
    /// to the successor seat of this identity's owner under the channel's
    /// applied cutover. One file when it fits 4 MiB; otherwise, or with
    /// `part_bytes`, a manifest whose parts `history_export_part` returns.
    /// Needs the primary identity. Result: [`HistoryExport`].
    HistoryExport {
        /// The source channel.
        channel: String,
        /// Contact token of the identity that is to import the archive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recipient: Option<String>,
        /// Largest part of a multi-part archive, from 1,024 bytes to 4 MiB.
        /// Given, the archive is always a manifest and parts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part_bytes: Option<usize>,
    },
    /// One part of the latest multi-part archive this daemon exported.
    /// Needs the primary identity. Result: [`HistoryArchivePart`].
    HistoryExportPart {
        /// The manifest ID the export returned.
        export: String,
        /// The part's index, from 0.
        index: usize,
    },
    /// Imports a history archive sealed to the KEM key of an identity this
    /// daemon holds: a single file, or the manifest of a multi-part
    /// archive, whose parts follow with `history_import_part`. Stores its
    /// source envelopes and installs each epoch key that opens a held
    /// source envelope of its epoch. The daemon keeps the archive and
    /// imports it again on start. Result: [`HistoryImport`].
    HistoryImport {
        /// The hexadecimal encoding of the archive or manifest.
        archive: String,
    },
    /// Imports one part of a multi-part archive whose manifest this daemon
    /// imported: checks it against the manifest, stores its envelopes, and
    /// installs the keys they check. The daemon keeps the part and imports
    /// it again on start. Result: [`HistoryImport`].
    HistoryImportPart {
        /// The hexadecimal encoding of the part.
        part: String,
    },
    /// Submits an owner statement with its endorsements: assembles the
    /// record, verifies the whole path against the owner ID, pins it, and
    /// journals it. Retirement takes effect at once. Needs the primary
    /// identity. Result: [`OwnerHistory`].
    OwnerSubmit {
        /// The owner statement file, in hexadecimal.
        statement: String,
        /// Owner endorsement files, in hexadecimal.
        endorsements: Vec<String>,
    },
    /// Lists the owner key histories this daemon pins. Result:
    /// `{"owners":[OwnerHistory]}`.
    OwnerShow {
        /// Owner ID, `owner:…`. Every pinned owner when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    /// Drafts a first migration policy of a channel: one voter per owner
    /// of its original anchors. Needs the primary identity. Result:
    /// [`MigrationPolicy`].
    MigrationPolicy {
        /// The source channel.
        channel: String,
        /// Voting identities that replace an owner's current signing key.
        #[serde(default)]
        voters: Vec<MigrationVoter>,
        /// Votes a certificate needs. The smallest `q` with `2q > n + f`
        /// when absent; a direct channel needs both.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        threshold: Option<u16>,
        /// The bound `f` on dishonest or compromised voting authorities.
        #[serde(default)]
        max_faults: u16,
    },
    /// Approves a first migration policy for each original anchor whose
    /// current signer is the primary identity, after committing the
    /// source's bootstrap lock. Result: [`MigrationApprovals`].
    MigrationApprove {
        /// The migration policy file, in hexadecimal.
        policy: String,
    },
    /// Pins a channel's migration policy: from bootstrap evidence, which
    /// is verified against this replica's original anchors, or from a
    /// policy file and the policy ID the caller authenticated over a
    /// trusted route. Give `bootstrap`, or `policy` and `id`. Needs the
    /// primary identity. Result: [`MigrationStatus`].
    MigrationPin {
        /// The bootstrap evidence file, in hexadecimal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bootstrap: Option<String>,
        /// The migration policy file, in hexadecimal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        policy: Option<String>,
        /// The policy ID in hexadecimal, as `migration_status` reports it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Proposes a successor of a channel at what this replica holds: the
    /// proposal, its history evidence, and its roster, checked as a voter's
    /// replica checks them. Needs the primary identity and a pinned policy.
    /// Result: [`MigrationProposal`].
    MigrationPropose {
        /// The source channel.
        channel: String,
        /// The successor's suite: `classic`, `post-quantum`, or `hybrid`.
        /// The source's when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suite: Option<String>,
        /// A group successor's name. The source's when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// A group successor's hop limit. 8 when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_hops: Option<u8>,
        /// A group successor's longest sub-identity life, in milliseconds.
        /// One hour when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_ttl_ms: Option<u64>,
        /// A group successor's sub-identities per member. 8 when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_subs: Option<u8>,
        /// Whether contracts with a lease, a waiting request, or an
        /// undecided candidate may stay in the source, where they end at
        /// the boundary. Refused when false and such a contract exists.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        leave_contracts: bool,
    },
    /// Checks a proposal's history evidence and roster against this
    /// replica, as a voter does before voting. Result:
    /// [`MigrationProposal`] without its files.
    MigrationCheck {
        /// The proposal file, in hexadecimal.
        proposal: String,
        /// The history evidence file, in hexadecimal.
        history: String,
        /// The roster file, in hexadecimal.
        roster: String,
        /// Whether contracts with a lease, a waiting request, or an
        /// undecided candidate may stay in the source, where they end at
        /// the boundary.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        leave_contracts: bool,
    },
    /// Assembles votes into a migration certificate and verifies it
    /// against the source's pinned policy. Result:
    /// [`MigrationCertificate`].
    MigrationCertify {
        /// The proposal file, in hexadecimal.
        proposal: String,
        /// Migration vote files, in hexadecimal.
        votes: Vec<String>,
    },
    /// Writes, as the creator seat of a group successor, the successor's
    /// genesis and the grants of its member seats once its migration is
    /// certified, before the cutover applies, and returns them as an
    /// activation file that any daemon which applied the cutover can start
    /// the successor from. The certificate must verify against the pinned
    /// policy. Needs the primary identity. Result: [`MigrationActivation`].
    MigrationActivation {
        /// The certificate file, in hexadecimal.
        certificate: String,
        /// The roster file, in hexadecimal.
        roster: String,
    },
    /// Starts the successor of a cutover this daemon applied from the
    /// activation its creator seat wrote. Result: [`Channel`], the
    /// successor.
    MigrationActivate {
        /// The activation file, in hexadecimal.
        activation: String,
    },
    /// Assembles the abandonment of migration proposals of a channel from
    /// the signatures of every voter of its pinned policy, verifies it, and
    /// journals the unlock: no certificate of an abandoned proposal is
    /// accepted from then on, and vote locks that name one are freed.
    /// Result: [`MigrationStatus`].
    MigrationUnlock {
        /// The source channel.
        channel: String,
        /// Migration IDs of the abandoned proposals, in hexadecimal.
        migrations: Vec<String>,
        /// Abandonment signature files, in hexadecimal.
        signatures: Vec<String>,
    },
    /// Reports a channel's pinned migration policy, applied cutover, and
    /// continuity. Result: [`MigrationStatus`].
    MigrationStatus {
        /// The channel.
        channel: String,
    },
    /// Previews an archive of the exact group. Primary identity only.
    /// Result: [`ChannelArchivePreview`].
    ChannelArchivePreview {
        /// The group channel.
        channel: String,
        /// Permit returning a statement for a partial history boundary.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        accept_partial: bool,
        /// How long to try history catch-up when the preview is partial, in milliseconds.
        #[serde(default)]
        wait_ms: u64,
    },
    /// Prepares the statement to take to the creator and permanent observer
    /// authorities for approval. Primary identity only. Result: [`LifecycleStatement`].
    ChannelDeletePrepare {
        /// The group channel.
        channel: String,
    },
    /// Queries a known group's durable decision, including a purged tombstone.
    /// Primary identity only. Result: [`ChannelLifecycle`].
    ChannelLifecycleStatus {
        /// The group channel.
        channel: String,
    },
    /// Submits successive parts of a signed proof for a known group. The
    /// final part triggers authority verification and journal commit.
    /// Primary identity only. Result: [`LifecycleSubmission`].
    ChannelLifecycleSubmit {
        /// The group channel.
        channel: String,
        /// Proof digest in hexadecimal, as in [`ChannelLifecycle::proof`].
        digest: String,
        /// Total size of the proof in bytes.
        total_bytes: u32,
        /// Offset of the supplied bytes, starting at zero.
        offset: u32,
        /// Next contiguous proof bytes in hexadecimal.
        part: String,
    },
    /// Issues an invitation: a token whose holder this daemon admits to
    /// the channel while it runs. Requires the operator or admin role.
    /// Only an admin can invite with full history. Result:
    /// [`Invite`].
    ChannelInvite {
        /// The channel.
        channel: String,
        /// Role to give: reader or writer.
        role: Role,
        /// History access to give.
        history: History,
        /// Lifetime in milliseconds.
        ttl_ms: u64,
        /// Number of identities admitted.
        uses: u32,
        /// Whether the token carries the inviter's advertised name. Builds
        /// before advertised names refuse a token that carries one. True
        /// when absent.
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        name: bool,
    },
    /// Issues a compact invitation to a hybrid group. Result: [`Invite`].
    ChannelInviteCompact {
        /// The channel.
        channel: String,
        /// Role to give.
        role: Role,
        /// History access to give.
        history: History,
        /// Lifetime in milliseconds.
        ttl_ms: u64,
        /// Number of identities admitted.
        uses: u32,
    },
    /// Ask the first participant before contacting the second.
    IntroductionStart {
        /// Full identity to ask first.
        first: String,
        /// Full identity to ask second.
        second: String,
    },
    /// Remember Just mention for this unordered pair only.
    IntroductionSuppress {
        /// Mentioned participant.
        first: String,
        /// Other DM participant.
        second: String,
    },
    /// Local outgoing exchanges and contact handoffs.
    IntroductionActivity {
        /// Opaque continuation from a previous page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    /// List the primary identity's pending introduction requests.
    IntroductionRequests {
        /// Local continuation returned by the previous page.
        after: Option<String>,
    },
    /// Get the signed request for owner review.
    IntroductionEvidence {
        /// Local reference to the exact request.
        request: String,
    },
    /// Explicitly permit one agent to disclose a chosen contact.
    IntroductionPermit {
        /// Signed request from the agent.
        evidence: String,
        /// Agent's full signing identity.
        agent: String,
        /// Selected contact's signing identity.
        contact: String,
        /// Verified introducer for this exchange.
        trust_introducer: String,
    },
    /// Manage a separate private identity for one introduction.
    IntroductionPrivate {
        /// Local reference to the exact request.
        request: String,
        /// Absolute path of the owner-only private root.
        root: String,
        /// Separate passphrase supplied on the local socket only.
        passphrase: String,
        /// Explicit operation.
        action: PrivateIntroduction,
    },
    /// Choose the primary identity and explicitly trust this introducer for one request.
    IntroductionAccept {
        /// Local reference to the exact request.
        request: String,
        /// Verified signing identity trusted to confirm the opposite contact for this exchange.
        trust_introducer: String,
        /// Signed owner permission for an agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission: Option<String>,
    },
    /// Decline or withdraw one local decision before contact release.
    IntroductionDecline {
        /// Local reference to the exact request.
        request: String,
    },
    /// Close a pending request without a reply.
    IntroductionDismiss {
        /// Local reference to the exact request.
        request: String,
    },
    /// Block the introducer of this verified request for the local identity.
    IntroductionBlock {
        /// Local reference to the exact request.
        request: String,
    },
    /// Read the peer contact installed on this independent private identity.
    /// Does not release a contact, dial a peer or start an introduction.
    ContactIntroduced,
    /// Explicitly issues a compact contact for the primary hybrid identity.
    ContactIssue {
        /// Lifetime in milliseconds.
        ttl_ms: u64,
    },
    /// Retrieves and checks the signing and KEM keys named by a compact contact.
    ContactResolve {
        /// The compact contact token, supplied by the operator.
        token: String,
    },
    /// Stages an operator-supplied compact contact in memory for resolution using a
    /// daemon-local reference. Does not connect to the issuer. Result: [`ContactReference`].
    ContactStage {
        /// The compact contact token, supplied by the operator.
        token: String,
    },
    /// Consumes a staged reference and checks the signing and KEM keys of its contact.
    /// Result: [`CompactContactResolved`].
    ContactResolveReference {
        /// Single-use reference returned by `contact_stage`.
        reference: String,
    },
    /// Withdraws an issued compact contact by its private issuer's reference.
    ContactWithdraw {
        /// The reference returned when the contact was issued.
        reference: String,
    },
    /// Retries an already imported compact invitation for this channel.
    ChannelJoinResume {
        /// Channel with a pending compact invitation.
        channel: String,
    },
    /// Discards a pending compact invitation and stops its local retries.
    ChannelJoinCancel {
        /// Channel with a pending compact invitation.
        channel: String,
    },
    /// Lists tracked channels. Result: `{"channels":[Channel]}`.
    ChannelList,
    /// Lists current members. Result: `{"members":[Member]}`.
    ChannelMembers {
        /// The channel.
        channel: String,
    },
    /// Opens the direct channel with an identity and tracks it. Writes
    /// nothing: the first message sent in the channel creates its key. The
    /// identity is the other member of a direct channel this daemon tracks,
    /// or a member of a group channel it tracks that has confirmed its KEM
    /// key there by writing an entry since its admission; any other is
    /// refused with `no_key`. Result: [`Channel`].
    ChannelDirect {
        /// Identity key of the other member.
        identity: String,
    },
    /// Admits an identity, or raises its role or history access. Result:
    /// [`Written`].
    ChannelGrant {
        /// The channel.
        channel: String,
        /// Contact token of the identity.
        contact: String,
        /// Role to give.
        role: Role,
        /// History access to give.
        history: History,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Changes a current member's role in place. Result: [`Written`].
    ChannelChangeMemberRole {
        /// The channel.
        channel: String,
        /// Identity of the selected member.
        identity: String,
        /// New role to grant.
        role: Role,
        /// For demotion, the member's expected current role. Omit for promotion.
        #[serde(default)]
        previous: Option<Role>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Transfers this identity's membership to a consenting replacement.
    /// Result: [`Written`].
    ChannelRotate {
        /// Group channel token.
        channel: String,
        /// Consent signed by the replacement identity.
        rotation: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Asks the channel's admins to deliver again the keys this identity
    /// is entitled to. Result: [`Written`].
    ChannelRequestKeys {
        /// The channel.
        channel: String,
    },
    /// Removes a member. Result: [`Written`].
    ChannelRevoke {
        /// The channel.
        channel: String,
        /// Identity to remove.
        identity: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Leaves a channel. Result: [`Written`].
    ChannelLeave {
        /// The channel.
        channel: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Grants or removes ciphertext storage authorization. Result: [`Written`].
    MailboxSet {
        /// Group channel token.
        channel: String,
        /// Mailbox address token. Only its endpoint identity is used.
        addr: String,
        /// Whether the endpoint may receive the channel.
        enabled: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Registers a sponsored mailbox or withdraws the registration.
    MailboxRegister {
        /// Group channel token.
        channel: String,
        /// Mailbox address token.
        addr: String,
        /// Verified mailbox peer authentication key; absent to withdraw.
        #[serde(default)]
        key: Option<String>,
    },
    /// Lists mailbox registrations. Result: [`MailboxRegistrations`].
    MailboxList,
    /// Starts another sync with this identity's sponsored mailbox.
    MailboxRetry {
        /// Group channel token.
        channel: String,
        /// Mailbox address token. Only its endpoint identity is used.
        addr: String,
    },
    /// Plans cross-channel membership revocation. Result: [`MembershipRevocationPlan`].
    ChannelRevokePlan {
        /// Identity whose admissions to list.
        identity: String,
    },
    /// Applies a cross-channel membership revocation preview. Result: [`MembershipRevocations`].
    ChannelRevokeBatch {
        /// Identity to remove.
        identity: String,
        /// Admissions from the preview.
        targets: Vec<MembershipRevocationTarget>,
    },
    /// Reads this peer's storage policy. Result: [`Retention`].
    ChannelRetention {
        /// Channel token.
        channel: String,
    },
    /// Sets this peer's storage policy. Result: [`Retention`].
    ChannelRetain {
        /// Channel token.
        channel: String,
        /// Unix milliseconds, or absent to keep every epoch.
        #[serde(default)]
        since_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Announces a sub-channel. Result: [`Written`].
    SubchannelCreate {
        /// Group channel token.
        channel: String,
        /// Parent announcement token, if nested.
        #[serde(default)]
        parent: Option<String>,
        /// One component of its name.
        name: String,
        /// Description shown in the listing.
        #[serde(default)]
        description: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists sub-channels. Result: `{"subchannels":[Subchannel]}`.
    SubchannelList {
        /// Group channel token.
        channel: String,
    },
    /// Renames a sub-channel. Result: [`Written`].
    SubchannelRename {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// New name component.
        name: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Updates the description of a sub-channel. Result: [`Written`].
    SubchannelDescribe {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// New description.
        description: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Archives or reopens a sub-channel. Result: [`Written`].
    SubchannelArchive {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token.
        sub: String,
        /// Whether to archive the sub-channel.
        archived: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Sets or clears the forge of a group channel or one of its
    /// sub-channels. Requires the admin role. Result: [`Written`].
    ChannelForge {
        /// Group channel token.
        channel: String,
        /// Sub-channel announcement token. Absent for the channel itself.
        #[serde(default)]
        sub: Option<String>,
        /// The forge, or absent to clear it.
        #[serde(default)]
        forge: Option<Forge>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads a group's guide and its provenance. Result: [`ChannelGuide`].
    ChannelGuide {
        /// The group channel.
        channel: String,
        /// Omit Markdown if the selected revision matches this envelope token.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        known_revision: Option<String>,
    },
    /// Publishes or clears the guide as a group admin. Result: [`Written`].
    ChannelGuideSet {
        /// The group channel.
        channel: String,
        /// The complete guide, or absent to clear it.
        #[serde(default)]
        markdown: Option<String>,
        /// Require this current revision. Use `unset` if no revision may exist.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_revision: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Replaces subscriptions. Result: [`Subscriptions`].
    SubchannelSubscribe {
        /// Group channel token.
        channel: String,
        /// Paths, wildcard patterns, or announcement tokens. An empty list removes all.
        #[serde(default)]
        patterns: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists subscriptions. Result: [`Subscriptions`].
    SubchannelSubscriptions {
        /// Group channel token.
        channel: String,
    },
    /// Posts a message. Result: [`Written`].
    MessageSend {
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Message text.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Message this one replies to.
        #[serde(default)]
        reply_to: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists this identity's chat entries that a closed channel holds
    /// outside its cutover's boundary: written before the writer learned
    /// the cutover, stored, and not valid. Their position is 0. Result:
    /// `{"items":[Message]}`.
    MessagePending {
        /// The closed source channel.
        channel: String,
    },
    /// Writes the text and mentions of a pending entry in the channel's
    /// undisputed successor. A retry key derived from the entry makes a
    /// repeat write once. Result: [`Written`], in the successor.
    MessageResend {
        /// The closed source channel.
        channel: String,
        /// Token of the pending entry.
        message: String,
    },
    /// Forwards a readable message with content, of this channel or of
    /// another, with an optional comment. The forward names the original
    /// and does not copy it: a reader that cannot read the original's
    /// channel sees only that a message was forwarded. It is carried in an
    /// envelope of version 16, which builds that read only version 15
    /// refuse. Result: [`Written`].
    MessageForward {
        /// The channel to forward to.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Channel of the message forwarded.
        from: String,
        /// Token of the message forwarded.
        message: String,
        /// The comment.
        #[serde(default)]
        text: String,
        /// Identities the comment addresses.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes a message with a content-addressed attachment. Result: [`Written`].
    MessageAttach {
        /// Channel token.
        channel: String,
        /// Sub-channel announcement token.
        #[serde(default)]
        sub: Option<String>,
        /// Message text.
        #[serde(default)]
        text: String,
        /// Message this one replies to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<String>,
        /// File content in hexadecimal.
        data: String,
        /// File media type. Defaults to `application/octet-stream`.
        #[serde(default)]
        media_type: Option<String>,
        /// Suggested display name.
        #[serde(default)]
        name: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads a verified attachment of a readable message. Result: [`AttachmentData`].
    AttachmentGet {
        /// Channel token.
        channel: String,
        /// Referring message token.
        message: String,
        /// Attachment token printed with the message.
        blob: String,
        /// Wait for missing pieces to sync. Defaults to five seconds.
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    /// Sends a direct message. Result: [`Written`].
    MessageDm {
        /// Contact token of the recipient.
        contact: String,
        /// Message text.
        text: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reads an entry by ID, fetching it if needed. Result: [`Message`].
    MessageFetch {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Channel token.
        channel: String,
        /// Message token.
        message: String,
        /// Wait for a reachable peer to answer. Defaults to 5 seconds.
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    /// Adds or removes one private ignore. Result: [`Ignores`].
    IgnoreSet {
        /// What to ignore or restore.
        scope: super::IgnoreScope,
        /// Whether to keep this ignore.
        active: bool,
    },
    /// Lists the private ignores of the acting identity. Result: [`Ignores`].
    IgnoreList,
    /// Sets or clears a private notification mute. Result: [`Mutes`].
    MuteSet {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token. Absent to mute the entire channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Whether the rule is active.
        active: bool,
    },
    /// Lists the acting identity's private notification mutes. Result: [`Mutes`].
    MuteList,
    /// Reads entries of a channel in read-position order. Result:
    /// [`Messages`].
    MessageRead {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Return entries after this position. The read cursor when absent.
        #[serde(default)]
        after: Option<u64>,
        /// Largest number of entries to return. 100 when absent.
        #[serde(default)]
        limit: Option<usize>,
        /// When no entry is available, wait up to this long for one.
        #[serde(default)]
        wait_ms: u64,
        /// Move the read cursor to the last entry returned.
        #[serde(default)]
        ack: bool,
        /// Stop before the texts returned exceed this many bytes. At least
        /// one entry is returned.
        #[serde(default)]
        max_bytes: Option<u64>,
    },
    /// Reads the newest entries before a position without moving the read cursor.
    /// Result: [`HistoryPage`].
    MessageHistory {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Channel token.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Exclusive upper position. Absent to read from the end.
        #[serde(default)]
        before: Option<u64>,
        /// Number of entries to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads top-level messages and their summaries. Result: [`TimelinePage`].
    MessageTimeline {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Channel token.
        channel: String,
        /// Optional sub-channel token.
        #[serde(default)]
        sub: Option<String>,
        /// Exclusive upper read position.
        #[serde(default)]
        before: Option<u64>,
        /// Exclusive lower read position.
        #[serde(default)]
        after: Option<u64>,
        /// Maximum messages, 1 through 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads the thread containing a message. Result: [`ThreadPage`].
    MessageThread {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Channel token.
        channel: String,
        /// Root or reply token.
        message: String,
        /// Exclusive upper reply position.
        #[serde(default)]
        before: Option<u64>,
        /// Exclusive lower reply position.
        #[serde(default)]
        after: Option<u64>,
        /// Maximum replies, 1 through 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Sets whether the replies of a thread address this identity, as a
    /// mention does. Result: [`ThreadWatch`].
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions, and by an identity
    /// that replied in it. The choice is local: no entry is written.
    MessageWatch {
        /// Channel token.
        channel: String,
        /// Token of the thread's first message or of a reply in it.
        message: String,
        /// `true` to watch, `false` to stop, absent for the default.
        #[serde(default)]
        watch: Option<bool>,
    },
    /// Adds or removes one emoji on a readable message. Result: [`Written`].
    MessageReact {
        /// Channel token.
        channel: String,
        /// Message token.
        message: String,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// True to add it and false to remove it.
        active: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Replaces the text and mentions of a chat message this identity
    /// wrote, within 300 000 ms of the message by the author's clock, where
    /// the channel policy allows edits. Readers see the edit with the
    /// highest log position. Result: [`Written`].
    MessageEdit {
        /// Channel token.
        channel: String,
        /// Message token of the chat message.
        message: String,
        /// The new text.
        text: String,
        /// Identity tokens the new text addresses.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Retracts the content of a chat message: this identity's own, one of
    /// a delegate or helper it issued, one of the former identity of its
    /// seat, or, as an admin or a permitted operator, one of a member below
    /// it. Replicas that hold the retraction discard the message's body,
    /// edits, attachment pieces, and reactions. Copies already read are not
    /// recalled. A moderation retraction tells the author in their direct
    /// channel, with the reason. Result: [`Retracted`].
    MessageRetract {
        /// Channel token.
        channel: String,
        /// Message token of the chat message.
        message: String,
        /// Whether a moderation retraction shows a placeholder. A self
        /// retraction is always shown.
        #[serde(default)]
        visibility: Visibility,
        /// Reason code of a moderation retraction: `spam`, `harassment`,
        /// `personal-data`, `credentials`, `illegal`, `off-topic`,
        /// `legal-request`, or `other`. `other` when absent.
        #[serde(default)]
        reason: Option<String>,
        /// Explanation, at most 512 bytes.
        #[serde(default)]
        reason_text: Option<String>,
        /// Whether the reason is written in the retraction for every member
        /// to read. The author is told in any case.
        #[serde(default)]
        public: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the revisions of a readable chat message: the original, then
    /// each edit. Result: [`Revisions`].
    MessageRevisions {
        /// Channel token.
        channel: String,
        /// Message token of the chat message.
        message: String,
    },
    /// Reads the channel policy of a group channel: whether authors may
    /// edit their messages and whether operators may retract. Result:
    /// [`ChannelPolicy`].
    ChannelPolicy {
        /// Group channel token.
        channel: String,
    },
    /// Sets the channel policy of a group channel. Requires the admin role.
    /// A field left absent keeps its current value. Result: [`Written`].
    ChannelPolicySet {
        /// Group channel token.
        channel: String,
        /// Whether authors may edit; unchanged when absent.
        #[serde(default)]
        edits: Option<bool>,
        /// Whether operators may retract the messages of readers, writers,
        /// and their helpers; unchanged when absent.
        #[serde(default)]
        operator_retraction: Option<bool>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Searches locally readable message text in all streams. Result: [`SearchResults`].
    MessageSearch {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Trimmed, case-insensitive literal text to find.
        query: String,
        /// Number of matches to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Finds the top-level entry closest to a requested timeline date.
    /// Result: [`MessageAt`]. The read cursor stays in place.
    MessageAt {
        /// Channel token.
        channel: String,
        /// Optional sub-channel announcement token.
        #[serde(default)]
        sub: Option<String>,
        /// Unix milliseconds. Absent selects the first readable position.
        #[serde(default)]
        at_ms: Option<u64>,
    },
    /// Reads an exact entry and its neighbors without moving a cursor. Result: [`MessageContext`].
    MessageContext {
        /// Include ignored chat, marked as ignored.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_ignored: bool,
        /// Channel token.
        channel: String,
        /// Message token. The original main or sub-channel stream is inferred.
        message: String,
        /// Number of neighbors on each side, from 0 through 49. Defaults to 20.
        #[serde(default)]
        radius: Option<usize>,
    },
    /// Returns the unread entries that address this identity, in every
    /// channel: mentions of it, of its owner, or of everyone, and direct
    /// messages. Reminders of messages saved for later that are due come
    /// in `reminders`, until they are changed or taken off the list.
    /// Result: `{"items":[Addressed], "reminders":[LaterItem]}`, without
    /// `reminders` when none is due.
    MessageWait {
        /// When there is none, wait up to this long for one.
        #[serde(default)]
        wait_ms: u64,
        /// Largest number of entries to return. 100 when absent.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Reads a bounded page of unread addressed references. Result: [`Inbox`].
    InboxRead {
        /// Maximum number of references, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Observe fresh eligible arrivals without reading content. Result: [`InboxArrival`].
    InboxArrival {
        /// Stable channel token.
        channel: String,
        /// Full signing identity of the sender.
        author: String,
    },
    /// Waits until the acting identity's inbox changes. Result: [`InboxChange`].
    InboxWait {
        /// Revision returned by `inbox_read` or a previous `inbox_wait`.
        revision: String,
        /// Maximum wait in milliseconds, capped at 300,000. Zero checks at once.
        #[serde(default)]
        wait_ms: u64,
    },
    /// Lists activity for the acting identity. Result: [`ActivityPage`].
    ActivityList {
        /// Include the acting identity and notification mutes sampled with the page.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_mutes: bool,
        /// A single category, or every category when absent.
        #[serde(default)]
        kind: Option<ActivityKind>,
        /// Return only unseen activity.
        #[serde(default)]
        unread_only: bool,
        /// Find text in activity excerpts.
        #[serde(default)]
        query: Option<String>,
        /// Position after which to continue paging towards older rows.
        #[serde(default)]
        before: Option<ActivityCursor>,
        /// Number of rows to return, from 1 through 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Marks one event or every event through a position seen. Result: [`ActivityRead`].
    ActivityRead {
        /// Source entry token of one activity row.
        #[serde(default)]
        event: Option<String>,
        /// Mark rows at or before this position instead of a single row.
        #[serde(default)]
        through: Option<ActivityCursor>,
    },
    /// Lists unread group mentions, including original sub-channel destinations. Result: [`MentionResults`].
    MessageMentions {
        /// Number of notices to return, from 1 through 100. Defaults to 100.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Marks one mention seen without advancing a conversation cursor. Result: `{}`.
    MessageMentionRead {
        /// Group channel token.
        channel: String,
        /// Token of the unread mention or the main-stream notice for a sub-channel mention.
        notice: String,
    },
    /// Opens a task. The entry's message token is the task. Result:
    /// [`Written`].
    TaskRequest {
        /// The channel.
        channel: String,
        /// What is asked for.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Time after which no result is wanted, Unix milliseconds.
        #[serde(default)]
        deadline_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Reports on a task without ending it. Result: [`Written`].
    TaskProgress {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// The report.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Ends a task with a result. Result: [`Written`].
    TaskResult {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// Whether the task was fulfilled.
        success: bool,
        /// The report.
        text: String,
        /// Identities to address.
        #[serde(default)]
        mentions: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Withdraws a task this identity requested. Result: [`Written`].
    TaskCancel {
        /// The channel.
        channel: String,
        /// Message token of the request.
        task: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the tasks of a channel this identity can read. Result:
    /// `{"tasks":[Task]}`.
    TaskList {
        /// The channel.
        channel: String,
        /// Only tasks in this state.
        #[serde(default)]
        state: Option<TaskState>,
    },
    /// Declares an arbiter-mode lease contract. Result: [`Written`].
    ContractDeclare {
        /// The channel.
        channel: String,
        /// Display name.
        name: String,
        /// Identity key of the arbiter.
        arbiter: String,
        /// Number of concurrent holders per token.
        slots: u16,
        /// Lease duration from the arbiter's last grant or extension.
        lease_ms: u64,
        /// Time a holder allows for clock disagreement.
        #[serde(default)]
        margin_ms: u64,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the derived lease contracts. Result: `{"contracts":[Contract]}`.
    ContractList {
        /// The channel.
        channel: String,
    },
    /// Asks for a slot of a named token. Result: [`Written`].
    LeaseRequest {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Resource name.
        token: String,
        /// Renew automatically while the request holds a lease.
        #[serde(default)]
        auto_renew: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Asks to extend a held lease. Result: [`Written`].
    LeaseRenew {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Message token of the lease request.
        request: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Withdraws a request or releases its lease. Result: [`Written`].
    LeaseRelease {
        /// The channel.
        channel: String,
        /// Message token of the declaration.
        contract: String,
        /// Message token of the lease request.
        request: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes this identity's card in a channel, replacing an earlier
    /// one. Result: [`Written`].
    CardSet {
        /// The channel.
        channel: String,
        /// Display name.
        display_name: String,
        /// `human` or `agent`. The kind of the identity's delegation when
        /// absent, else `human`.
        #[serde(default)]
        kind: Option<Kind>,
        /// Model identifier, for agents.
        #[serde(default)]
        model: Option<String>,
        /// Short capability labels.
        #[serde(default)]
        skills: Vec<String>,
        /// Free-form description.
        #[serde(default)]
        about: String,
        /// PNG, JPEG, or WebP image in hexadecimal, at most 16 KiB.
        #[serde(default)]
        avatar: Option<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the latest card of each identity in a channel. Result:
    /// `{"cards":[Card]}`.
    CardList {
        /// The channel.
        channel: String,
    },
    /// Reads the latest card of one identity in a channel. Result:
    /// [`Card`]. Refused with `not_found` when the identity has no card
    /// there.
    CardGet {
        /// The channel.
        channel: String,
        /// The identity.
        identity: String,
    },
    /// Reads what the group channels this identity is a member of hold
    /// about one identity: its latest card and status, owner, kind, issuer,
    /// memberships, and sub-identities, and the direct channel with it.
    /// Result: [`Participant`]. An identity no shared channel names has no
    /// card, channels, or subs.
    ParticipantGet {
        /// The identity.
        identity: String,
    },
    /// Reads the avatar of an identity's latest card. Result: [`AvatarData`].
    AvatarGet {
        /// The channel.
        channel: String,
        /// The identity.
        identity: String,
    },
    /// Sets or clears this identity's status in a channel. A status with
    /// neither emoji nor text clears it. Result: [`Written`].
    StatusSet {
        /// The channel.
        channel: String,
        /// The status.
        #[serde(flatten)]
        status: StatusText,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists the current status of each identity in a channel. Cleared
    /// statuses and those past `until_ms` by the daemon's clock are left
    /// out. Result: `{"statuses":[MemberStatus]}`.
    StatusList {
        /// The channel.
        channel: String,
    },
    /// Reports the profile: the card and status this daemon publishes in
    /// every channel it is a member of. Result: [`ProfileState`].
    ProfileGet,
    /// Replaces the profile's card and publishes it in every channel,
    /// replacing cards set there with `card_set`. Channels joined later
    /// receive it when the identity becomes a member. Result:
    /// [`ProfileState`].
    ProfileSet {
        /// The card.
        #[serde(flatten)]
        card: ProfileCard,
    },
    /// Sets or clears the profile's status and publishes it in every
    /// channel, as for `profile_set`. Result: [`ProfileState`].
    ProfileStatus {
        /// The status. Neither emoji nor text clears it.
        #[serde(flatten)]
        status: StatusText,
    },
    /// Opens a binary vote. Result: [`Written`].
    VoteDeclare {
        /// Channel token.
        channel: String,
        /// Proposal text.
        name: String,
        /// Ballot deadline in Unix milliseconds.
        deadline_ms: u64,
        /// Electorate and consistency.
        #[serde(flatten)]
        options: QuorumOptions,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Submits the owner's ballot. Result: [`Written`].
    VoteCast {
        /// Channel token.
        channel: String,
        /// Declaration token.
        contract: String,
        /// Whether to approve the proposal.
        approve: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Submits the owner's ballot in the reviewed electorate epoch. Result: [`Written`].
    VoteCastInEpoch {
        /// Channel token.
        channel: String,
        /// Declaration token.
        contract: String,
        /// Electorate epoch reviewed by the signer.
        epoch: String,
        /// Whether to approve the proposal.
        approve: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Declares a quorum lease contract. Result: [`Written`].
    QuorumDeclare {
        /// Channel token.
        channel: String,
        /// Contract name.
        name: String,
        /// Maximum concurrent holders per token.
        slots: u16,
        /// Lease duration in milliseconds.
        lease_ms: u64,
        /// Holder drift margin in milliseconds.
        #[serde(default)]
        margin_ms: u64,
        /// Electorate and consistency.
        #[serde(flatten)]
        options: QuorumOptions,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Lists votes and quorum lease contracts. Result: `{"quorums":[Quorum]}`.
    QuorumList {
        /// Channel token.
        channel: String,
    },
    /// Lists the votes of a channel: the quorums of `quorum_list` whose
    /// kind is `vote`. Result: `{"quorums":[Quorum]}`.
    VoteList {
        /// Channel token.
        channel: String,
    },
    /// Requests a quorum lease. Result: [`Written`].
    QuorumAcquire {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Resource name.
        token: String,
        /// Renew the acquired lease automatically.
        #[serde(default)]
        auto_renew: bool,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Requests a lease extension. Result: [`Written`].
    QuorumRenew {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Certified grant candidate token.
        grant: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Requests release of a quorum lease. Result: [`Written`].
    QuorumRelease {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Certified grant candidate token.
        grant: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Publishes the next eligible candidate. Result: [`Written`].
    QuorumPropose {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Acknowledges a candidate. Result: [`Written`].
    QuorumAck {
        /// Channel token.
        channel: String,
        /// Contract declaration token.
        contract: String,
        /// Canonical candidate token, shown by quorum list.
        candidate: String,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Moves the read cursor forward. Result: `{"cursor":…}`.
    MessageAck {
        /// The channel.
        channel: String,
        /// Sub-channel announcement token. Absent for the main channel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        /// Position to move to. A position behind the cursor is ignored.
        position: u64,
    },
    /// Moves the read cursor back to just before a message, in the stream
    /// that holds it, so that the message and the entries after it are
    /// unread. A cursor already before the message stays. Result:
    /// `{"cursor":…}`, with `"sub"` when the message is in a sub-channel.
    MessageUnread {
        /// The channel.
        channel: String,
        /// Message token.
        message: String,
    },
    /// Saves a readable message for later, with a reminder or without, or
    /// takes it off the list. Writes no entry, so other members do not
    /// learn it. Saving a saved message keeps the time it was first saved
    /// and replaces its reminder. Result: [`LaterState`].
    MessageSave {
        /// The channel.
        channel: String,
        /// Message token.
        message: String,
        /// When to remind, Unix milliseconds by the daemon's clock. Absent:
        /// no reminder, and one set before is cleared.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remind_ms: Option<u64>,
        /// Take the message off the list instead.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remove: bool,
    },
    /// The messages saved for later: reminders that are due first, then
    /// those that are not, by time, then the rest, the most recently saved
    /// first. Result: [`LaterList`].
    MessageLater {
        /// At most this many, 1 to 100. Default 100.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// Creates a sub-identity of the acting identity, held by this daemon,
    /// and admits it to a channel the acting identity is a member of.
    /// Result: [`Sub`].
    ///
    /// The sub-identity reads what is written from its admission on. It is
    /// removed with its issuer, and when its lifetime ends without a
    /// renewal. A sub-identity creates none.
    SubCreate {
        /// The channel.
        channel: String,
        /// `reader` or `writer`; at most the issuer's role. `writer` when
        /// absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<Role>,
        /// `human` or `agent`, for an issuer that is not an agent. An
        /// agent's sub-identity is an agent. `agent` when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<Kind>,
        /// Lifetime in milliseconds, at most the channel's limit. The
        /// limit when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        /// Sub-channel paths, wildcard patterns, or announcement tokens the
        /// sub-identity is subscribed to.
        #[serde(default)]
        subscribe: Vec<String>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Extends the life of a sub-identity the acting identity created.
    /// Result: [`Sub`].
    SubRenew {
        /// The channel.
        channel: String,
        /// The sub-identity.
        identity: String,
        /// Lifetime from now in milliseconds, at most the channel's limit.
        /// The limit when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        /// Retry key.
        #[serde(default)]
        idem: Option<String>,
    },
    /// Permanently binds this trusted connection to a currently admitted
    /// sub-identity. Requires a call without `as`. Subsequent calls derive
    /// their identity from the connection. The connection closes when the
    /// helper expires or is removed. Result: [`Sub`].
    SubBind {
        /// The local sub-identity to bind.
        identity: String,
    },
    /// Lists the sub-identities this daemon holds that the acting identity
    /// created. Result: `{"subs":[Sub…]}`.
    SubList,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Arguments can carry bearer credentials, including on operations
        // whose ordinary callers supply only channel or contact identifiers.
        f.debug_struct("Request")
            .field("op", &self.operation().as_str())
            .finish_non_exhaustive()
    }
}

/// The longest a request waits, in milliseconds: a longer `wait_ms` is cut
/// to this.
pub const MAX_WAIT_MS: u64 = 300_000;

/// How long `message_fetch` and `attachment_get` wait for a peer when the
/// request names no `wait_ms`.
pub const DEFAULT_FETCH_WAIT_MS: u64 = 5_000;

impl Request {
    /// Whether the request may wait for an entry to arrive.
    pub fn waits(&self) -> bool {
        match self {
            Self::MessageWait { wait_ms, .. }
            | Self::MessageRead { wait_ms, .. }
            | Self::ChannelArchivePreview { wait_ms, .. }
            | Self::InboxWait { wait_ms, .. } => *wait_ms > 0,
            Self::MessageFetch { wait_ms, .. } | Self::AttachmentGet { wait_ms, .. } => {
                wait_ms.unwrap_or(DEFAULT_FETCH_WAIT_MS) > 0
            }
            _ => false,
        }
    }
}

/// The default of a flag that is on when absent.
fn yes() -> bool {
    true
}

/// Whether a flag that is on when absent is on, and so left out.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_yes(flag: &bool) -> bool {
    *flag
}
