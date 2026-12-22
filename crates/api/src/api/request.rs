//! Request grammar and identity selection.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

mod channels;
mod contacts;
mod coordination;
mod daemon;
mod mailboxes;
mod messages;
mod profiles;
mod subchannels;
mod subs;

/// The arguments of each [`Request`] operation that takes any, one struct
/// per operation, named as its variant.
pub mod op {
    pub use super::channels::*;
    pub use super::contacts::*;
    pub use super::coordination::*;
    pub use super::daemon::*;
    pub use super::mailboxes::*;
    pub use super::messages::*;
    pub use super::profiles::*;
    pub use super::subchannels::*;
    pub use super::subs::*;
}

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
    WebIssue(op::WebIssue),
    /// Invalidate a browser login.
    WebRevoke(op::WebRevoke),
    /// Offer anonymous reader admission for one group.
    WebOffer(op::WebOffer),
    /// Withdraw anonymous reader admission and invalidate its guests.
    WebWithdraw(op::WebWithdraw),
    /// List browser registrations and offers without verification keys.
    WebList,
    /// Reports [`Status`].
    Status,
    /// Read recent daemon activity metadata as the primary identity.
    /// Result: [`DaemonActivity`].
    DaemonActivity(op::DaemonActivity),
    /// Waits until what clients read changes: entries stored, or local
    /// state such as read cursors. Answers at once when the daemon's change
    /// counter differs from `after`, else when it changes or `wait_ms`
    /// passes. Result: [`Changes`].
    Changes(op::Changes),
    /// Stops the daemon. Result: `{}`.
    Stop,
    /// Copies a consistent state snapshot. Primary identity only. Result: [`Backup`].
    DaemonBackup(op::DaemonBackup),
    /// Releases the signing hold (ADR 0037) after the owner established
    /// that the state directory holds the latest entries and votes it
    /// signed: for `channel` alone, or the whole hold, migration votes
    /// included. Primary identity only. Result: [`SigningRelease`].
    SigningRelease(op::SigningRelease),
    /// Reads the identity's delegation chain from the state directory
    /// again. Result: [`Status`].
    IdentityReload,
    /// Verifies and stores the daemon identity's delegation. Result: [`Status`].
    IdentityAdopt(op::IdentityAdopt),
    /// Consents to replacing a member of a group. Result: [`RotationOffer`].
    IdentityRotationProof(op::IdentityRotationProof),
    /// Records how to reach a peer and starts syncing with it. Result:
    /// [`Peer`].
    PeerAdd(op::PeerAdd),
    /// Lists known peers. Result: `{"peers":[Peer]}`.
    PeerList,
    /// Requests direct peer addresses from a bootstrap endpoint.
    /// Result: `{"peers":[PeerHint]}`.
    PeerDiscover(op::PeerDiscover),
    /// Looks up an endpoint through the configured address services.
    /// Result: [`PeerHint`].
    PeerLookup(op::PeerLookup),
    /// Pins a peer authentication key for an endpoint, in place of an
    /// earlier pin for it. Result: [`PeerPin`].
    PeerPin(op::PeerPin),
    /// Removes the pin of an endpoint that `peer_pin` or an invitation
    /// stored. Pins of `owner-contacts.yaml` stay. Result:
    /// `{peer: string, removed: boolean}`.
    PeerUnpin(op::PeerUnpin),
    /// Reports this daemon's peer authentication key. Result:
    /// [`PeerAuthKey`].
    PeerAuthShow,
    /// Replaces this daemon's peer authentication key with a fresh one.
    /// Pins of the former key on other daemons then fail. Result:
    /// [`PeerAuthKey`].
    PeerAuthRotate,
    /// Creates a group channel. Result: [`Channel`].
    ChannelCreate(op::ChannelCreate),
    /// Starts tracking a group channel. Given an invitation token, also
    /// reaches the inviter and asks to be admitted. Result: [`Channel`].
    ChannelJoin(op::ChannelJoin),
    /// Approves an exact invitation for the daemon's primary identity.
    /// Does not contact the inviter. Result: [`InvitationApproval`].
    ChannelJoinStage(op::ChannelJoinStage),
    /// Consumes a local invitation approval and starts admission.
    /// Result: [`ApprovedJoin`].
    ChannelJoinApproved(op::ChannelJoinApproved),
    /// Applies a certified cutover of a channel this daemon holds: closes
    /// the source at the certified boundary and names its successor. The
    /// evidence is verified against the source's pinned migration policy,
    /// or the first policy in `bootstrap`, and against this replica. Each
    /// part is the hexadecimal encoding of its detached format. Result:
    /// [`Channel`], the source.
    ChannelMigrate(op::ChannelMigrate),
    /// Exports the source epoch keys this identity holds as a history
    /// archive: the keys sealed to `recipient`'s KEM key, with the source
    /// envelopes that check them. Without `recipient`, the keys are sealed
    /// to the successor seat of this identity's owner under the channel's
    /// applied cutover. One file when it fits 4 MiB; otherwise, or with
    /// `part_bytes`, a manifest whose parts `history_export_part` returns.
    /// Needs the primary identity. Result: [`HistoryExport`].
    HistoryExport(op::HistoryExport),
    /// One part of the latest multi-part archive this daemon exported.
    /// Needs the primary identity. Result: [`HistoryArchivePart`].
    HistoryExportPart(op::HistoryExportPart),
    /// Imports a history archive sealed to the KEM key of an identity this
    /// daemon holds: a single file, or the manifest of a multi-part
    /// archive, whose parts follow with `history_import_part`. Stores its
    /// source envelopes and installs each epoch key that opens a held
    /// source envelope of its epoch. The daemon keeps the archive and
    /// imports it again on start. Result: [`HistoryImport`].
    HistoryImport(op::HistoryImport),
    /// Imports one part of a multi-part archive whose manifest this daemon
    /// imported: checks it against the manifest, stores its envelopes, and
    /// installs the keys they check. The daemon keeps the part and imports
    /// it again on start. Result: [`HistoryImport`].
    HistoryImportPart(op::HistoryImportPart),
    /// Submits an owner statement with its endorsements: assembles the
    /// record, verifies the whole path against the owner ID, pins it, and
    /// journals it. Retirement takes effect at once. Needs the primary
    /// identity. Result: [`OwnerHistory`].
    OwnerSubmit(op::OwnerSubmit),
    /// Lists the owner key histories this daemon pins. Result:
    /// `{"owners":[OwnerHistory]}`.
    OwnerShow(op::OwnerShow),
    /// Drafts a first migration policy of a channel: one voter per owner
    /// of its original anchors. Needs the primary identity. Result:
    /// [`MigrationPolicy`].
    MigrationPolicy(op::MigrationPolicy),
    /// Approves a first migration policy for each original anchor whose
    /// current signer is the primary identity, after committing the
    /// source's bootstrap lock. Result: [`MigrationApprovals`].
    MigrationApprove(op::MigrationApprove),
    /// Pins a channel's migration policy: from bootstrap evidence, which
    /// is verified against this replica's original anchors, or from a
    /// policy file and the policy ID the caller authenticated over a
    /// trusted route. Give `bootstrap`, or `policy` and `id`. Needs the
    /// primary identity. Result: [`MigrationStatus`].
    MigrationPin(op::MigrationPin),
    /// Proposes a successor of a channel at what this replica holds: the
    /// proposal, its history evidence, and its roster, checked as a voter's
    /// replica checks them. Needs the primary identity and a pinned policy.
    /// Result: [`MigrationProposal`].
    MigrationPropose(op::MigrationPropose),
    /// Checks a proposal's history evidence and roster against this
    /// replica, as a voter does before voting. Result:
    /// [`MigrationProposal`] without its files.
    MigrationCheck(op::MigrationCheck),
    /// Assembles votes into a migration certificate and verifies it
    /// against the source's pinned policy. Result:
    /// [`MigrationCertificate`].
    MigrationCertify(op::MigrationCertify),
    /// Writes, as the creator seat of a group successor, the successor's
    /// genesis and the grants of its member seats once its migration is
    /// certified, before the cutover applies, and returns them as an
    /// activation file that any daemon which applied the cutover can start
    /// the successor from. The certificate must verify against the pinned
    /// policy. Needs the primary identity. Result: [`MigrationActivation`].
    MigrationActivation(op::MigrationActivation),
    /// Starts the successor of a cutover this daemon applied from the
    /// activation its creator seat wrote. Result: [`Channel`], the
    /// successor.
    MigrationActivate(op::MigrationActivate),
    /// Assembles the abandonment of migration proposals of a channel from
    /// the signatures of every voter of its pinned policy, verifies it, and
    /// journals the unlock: no certificate of an abandoned proposal is
    /// accepted from then on, and vote locks that name one are freed.
    /// Result: [`MigrationStatus`].
    MigrationUnlock(op::MigrationUnlock),
    /// Reports a channel's pinned migration policy, applied cutover, and
    /// continuity. Result: [`MigrationStatus`].
    MigrationStatus(op::MigrationStatus),
    /// Previews an archive of the exact group. Primary identity only.
    /// Result: [`ChannelArchivePreview`].
    ChannelArchivePreview(op::ChannelArchivePreview),
    /// Prepares the statement to take to the creator and permanent observer
    /// authorities for approval. Primary identity only. Result: [`LifecycleStatement`].
    ChannelDeletePrepare(op::ChannelDeletePrepare),
    /// Queries a known group's durable decision, including a purged tombstone.
    /// Primary identity only. Result: [`ChannelLifecycle`].
    ChannelLifecycleStatus(op::ChannelLifecycleStatus),
    /// Submits successive parts of a signed proof for a known group. The
    /// final part triggers authority verification and journal commit.
    /// Primary identity only. Result: [`LifecycleSubmission`].
    ChannelLifecycleSubmit(op::ChannelLifecycleSubmit),
    /// Issues an invitation: a token whose holder this daemon admits to
    /// the channel while it runs. Requires the operator or admin role.
    /// Only an admin can invite with full history. Result:
    /// [`Invite`].
    ChannelInvite(op::ChannelInvite),
    /// Issues a compact invitation to a hybrid group. Result: [`Invite`].
    ChannelInviteCompact(op::ChannelInviteCompact),
    /// Ask the first participant before contacting the second.
    IntroductionStart(op::IntroductionStart),
    /// Remember Just mention for this unordered pair only.
    IntroductionSuppress(op::IntroductionSuppress),
    /// Local outgoing exchanges and contact handoffs.
    IntroductionActivity(op::IntroductionActivity),
    /// List the primary identity's pending introduction requests.
    IntroductionRequests(op::IntroductionRequests),
    /// Get the signed request for owner review.
    IntroductionEvidence(op::IntroductionEvidence),
    /// Explicitly permit one agent to disclose a chosen contact.
    IntroductionPermit(op::IntroductionPermit),
    /// Manage a separate private identity for one introduction.
    IntroductionPrivate(op::IntroductionPrivate),
    /// Choose the primary identity and explicitly trust this introducer for one request.
    IntroductionAccept(op::IntroductionAccept),
    /// Decline or withdraw one local decision before contact release.
    IntroductionDecline(op::IntroductionDecline),
    /// Close a pending request without a reply.
    IntroductionDismiss(op::IntroductionDismiss),
    /// Block the introducer of this verified request for the local identity.
    IntroductionBlock(op::IntroductionBlock),
    /// Read the peer contact installed on this independent private identity.
    /// Does not release a contact, dial a peer or start an introduction.
    ContactIntroduced,
    /// Explicitly issues a compact contact for the primary hybrid identity.
    ContactIssue(op::ContactIssue),
    /// Retrieves and checks the signing and KEM keys named by a compact contact.
    ContactResolve(op::ContactResolve),
    /// Stages an operator-supplied compact contact in memory for resolution using a
    /// daemon-local reference. Does not connect to the issuer. Result: [`ContactReference`].
    ContactStage(op::ContactStage),
    /// Consumes a staged reference and checks the signing and KEM keys of its contact.
    /// Result: [`CompactContactResolved`].
    ContactResolveReference(op::ContactResolveReference),
    /// Withdraws an issued compact contact by its private issuer's reference.
    ContactWithdraw(op::ContactWithdraw),
    /// Retries an already imported compact invitation for this channel.
    ChannelJoinResume(op::ChannelJoinResume),
    /// Discards a pending compact invitation and stops its local retries.
    ChannelJoinCancel(op::ChannelJoinCancel),
    /// Lists tracked channels. Result: `{"channels":[Channel]}`.
    ChannelList,
    /// Lists current members. Result: `{"members":[Member]}`.
    ChannelMembers(op::ChannelMembers),
    /// Opens the direct channel with an identity and tracks it. Writes
    /// nothing: the first message sent in the channel creates its key. The
    /// identity is the other member of a direct channel this daemon tracks,
    /// or a member of a group channel it tracks that has confirmed its KEM
    /// key there by writing an entry since its admission; any other is
    /// refused with `no_key`. Result: [`Channel`].
    ChannelDirect(op::ChannelDirect),
    /// Admits an identity, or raises its role or history access. Result:
    /// [`Written`].
    ChannelGrant(op::ChannelGrant),
    /// Changes a current member's role in place. Result: [`Written`].
    ChannelChangeMemberRole(op::ChannelChangeMemberRole),
    /// Transfers this identity's membership to a consenting replacement.
    /// Result: [`Written`].
    ChannelRotate(op::ChannelRotate),
    /// Asks the channel's admins to deliver again the keys this identity
    /// is entitled to. Result: [`Written`].
    ChannelRequestKeys(op::ChannelRequestKeys),
    /// Removes a member. Result: [`Written`].
    ChannelRevoke(op::ChannelRevoke),
    /// Leaves a channel. Result: [`Written`].
    ChannelLeave(op::ChannelLeave),
    /// Grants or removes ciphertext storage authorization. Result: [`Written`].
    MailboxSet(op::MailboxSet),
    /// Registers a sponsored mailbox or withdraws the registration.
    MailboxRegister(op::MailboxRegister),
    /// Lists mailbox registrations. Result: [`MailboxRegistrations`].
    MailboxList,
    /// Starts another sync with this identity's sponsored mailbox.
    MailboxRetry(op::MailboxRetry),
    /// Asks the mailboxes of this daemon's group channels to push to this
    /// device while it is away, or withdraws that.
    PushRegister(op::PushRegister),
    /// Plans cross-channel membership revocation. Result: [`MembershipRevocationPlan`].
    ChannelRevokePlan(op::ChannelRevokePlan),
    /// Applies a cross-channel membership revocation preview. Result: [`MembershipRevocations`].
    ChannelRevokeBatch(op::ChannelRevokeBatch),
    /// Reads this peer's storage policy. Result: [`Retention`].
    ChannelRetention(op::ChannelRetention),
    /// Sets this peer's storage policy. Result: [`Retention`].
    ChannelRetain(op::ChannelRetain),
    /// Announces a sub-channel. Result: [`Written`].
    SubchannelCreate(op::SubchannelCreate),
    /// Lists sub-channels. Result: `{"subchannels":[Subchannel]}`.
    SubchannelList(op::SubchannelList),
    /// Renames a sub-channel. Result: [`Written`].
    SubchannelRename(op::SubchannelRename),
    /// Updates the description of a sub-channel. Result: [`Written`].
    SubchannelDescribe(op::SubchannelDescribe),
    /// Archives or reopens a sub-channel. Result: [`Written`].
    SubchannelArchive(op::SubchannelArchive),
    /// Sets or clears the forge of a group channel or one of its
    /// sub-channels. Requires the admin role. Result: [`Written`].
    ChannelForge(op::ChannelForge),
    /// Reads a group's guide and its provenance. Result: [`ChannelGuide`].
    ChannelGuide(op::ChannelGuide),
    /// Publishes or clears the guide as a group admin. Result: [`Written`].
    ChannelGuideSet(op::ChannelGuideSet),
    /// Replaces subscriptions. Result: [`Subscriptions`].
    SubchannelSubscribe(op::SubchannelSubscribe),
    /// Lists subscriptions. Result: [`Subscriptions`].
    SubchannelSubscriptions(op::SubchannelSubscriptions),
    /// Posts a message. Result: [`Written`].
    MessageSend(op::MessageSend),
    /// Posts messages in order in one request, each run of them signed
    /// once (ADR 0090). Result: `{"written":[Written]}`, in the order of
    /// the messages.
    MessageSendBatch(op::MessageSendBatch),
    /// Lists this identity's chat entries that a closed channel holds
    /// outside its cutover's boundary: written before the writer learned
    /// the cutover, stored, and not valid. Their position is 0. Result:
    /// `{"items":[Message]}`.
    MessagePending(op::MessagePending),
    /// Writes the text and mentions of a pending entry in the channel's
    /// undisputed successor. A retry key derived from the entry makes a
    /// repeat write once. Result: [`Written`], in the successor.
    MessageResend(op::MessageResend),
    /// Forwards a readable message with content, of this channel or of
    /// another, with an optional comment. The forward names the original
    /// and does not copy it: a reader that cannot read the original's
    /// channel sees only that a message was forwarded. It is carried in an
    /// envelope of version 16, which builds that read only version 15
    /// refuse. Result: [`Written`].
    MessageForward(op::MessageForward),
    /// Publishes a message with a content-addressed attachment. Result: [`Written`].
    MessageAttach(op::MessageAttach),
    /// Reads a verified attachment of a readable message. Result: [`AttachmentData`].
    AttachmentGet(op::AttachmentGet),
    /// Sends a direct message. Result: [`Written`].
    MessageDm(op::MessageDm),
    /// Reads an entry by ID, fetching it if needed. Result: [`Message`].
    MessageFetch(op::MessageFetch),
    /// Adds or removes one private ignore. Result: [`Ignores`].
    IgnoreSet(op::IgnoreSet),
    /// Lists the private ignores of the acting identity. Result: [`Ignores`].
    IgnoreList,
    /// Sets or clears a private notification mute. Result: [`Mutes`].
    MuteSet(op::MuteSet),
    /// Lists the acting identity's private notification mutes. Result: [`Mutes`].
    MuteList,
    /// Reads entries of a channel in read-position order. Result:
    /// [`Messages`].
    MessageRead(op::MessageRead),
    /// Reads the newest entries before a position without moving the read cursor.
    /// Result: [`HistoryPage`].
    MessageHistory(op::MessageHistory),
    /// Reads top-level messages and their summaries. Result: [`TimelinePage`].
    MessageTimeline(op::MessageTimeline),
    /// Reads the thread containing a message. Result: [`ThreadPage`].
    MessageThread(op::MessageThread),
    /// Sets whether the replies of a thread address this identity, as a
    /// mention does. Result: [`ThreadWatch`].
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions, and by an identity
    /// that replied in it. The choice is local: no entry is written.
    MessageWatch(op::MessageWatch),
    /// Adds or removes one emoji on a readable message. Result: [`Written`].
    MessageReact(op::MessageReact),
    /// Replaces the text and mentions of a chat message this identity
    /// wrote, within 300 000 ms of the message by the author's clock, where
    /// the channel policy allows edits. Readers see the edit with the
    /// highest log position. Result: [`Written`].
    MessageEdit(op::MessageEdit),
    /// Retracts the content of a chat message: this identity's own, one of
    /// a delegate or helper it issued, one of the former identity of its
    /// seat, or, as an admin or a permitted operator, one of a member below
    /// it. Replicas that hold the retraction discard the message's body,
    /// edits, attachment pieces, and reactions. Copies already read are not
    /// recalled. A moderation retraction tells the author in their direct
    /// channel, with the reason. Result: [`Retracted`].
    MessageRetract(op::MessageRetract),
    /// Lists the revisions of a readable chat message: the original, then
    /// each edit. Result: [`Revisions`].
    MessageRevisions(op::MessageRevisions),
    /// Reads the channel policy of a group channel: whether authors may
    /// edit their messages and whether operators may retract. Result:
    /// [`ChannelPolicy`].
    ChannelPolicy(op::ChannelPolicy),
    /// Sets the channel policy of a group channel. Requires the admin role.
    /// A field left absent keeps its current value. Result: [`Written`].
    ChannelPolicySet(op::ChannelPolicySet),
    /// Searches locally readable message text in all streams. Result: [`SearchResults`].
    MessageSearch(op::MessageSearch),
    /// Finds the top-level entry closest to a requested timeline date.
    /// Result: [`MessageAt`]. The read cursor stays in place.
    MessageAt(op::MessageAt),
    /// Reads an exact entry and its neighbors without moving a cursor. Result: [`MessageContext`].
    MessageContext(op::MessageContext),
    /// Returns the unread entries that address this identity, in every
    /// channel: mentions of it, of its owner, or of everyone, and direct
    /// messages. Reminders of messages saved for later that are due come
    /// in `reminders`, until they are changed or taken off the list.
    /// Result: `{"items":[Addressed], "reminders":[LaterItem]}`, without
    /// `reminders` when none is due.
    MessageWait(op::MessageWait),
    /// Reads a bounded page of unread addressed references. Result: [`Inbox`].
    InboxRead(op::InboxRead),
    /// Observe fresh eligible arrivals without reading content. Result: [`InboxArrival`].
    InboxArrival(op::InboxArrival),
    /// Waits until the acting identity's inbox changes. Result: [`InboxChange`].
    InboxWait(op::InboxWait),
    /// Lists activity for the acting identity. Result: [`ActivityPage`].
    ActivityList(op::ActivityList),
    /// Marks one event or every event through a position seen. Result: [`ActivityRead`].
    ActivityRead(op::ActivityRead),
    /// Lists unread group mentions, including original sub-channel destinations. Result: [`MentionResults`].
    MessageMentions(op::MessageMentions),
    /// Marks one mention seen without advancing a conversation cursor. Result: `{}`.
    MessageMentionRead(op::MessageMentionRead),
    /// Opens a task. The entry's message token is the task. Result:
    /// [`Written`].
    TaskRequest(op::TaskRequest),
    /// Reports on a task without ending it. Result: [`Written`].
    TaskProgress(op::TaskProgress),
    /// Ends a task with a result. Result: [`Written`].
    TaskResult(op::TaskResult),
    /// Withdraws a task this identity requested. Result: [`Written`].
    TaskCancel(op::TaskCancel),
    /// Lists the tasks of a channel this identity can read. Result:
    /// `{"tasks":[Task]}`.
    TaskList(op::TaskList),
    /// Declares an arbiter-mode lease contract. Result: [`Written`].
    ContractDeclare(op::ContractDeclare),
    /// Lists the derived lease contracts. Result: `{"contracts":[Contract]}`.
    ContractList(op::ContractList),
    /// Asks for a slot of a named token. Result: [`Written`].
    LeaseRequest(op::LeaseRequest),
    /// Asks to extend a held lease. Result: [`Written`].
    LeaseRenew(op::LeaseRenew),
    /// Withdraws a request or releases its lease. Result: [`Written`].
    LeaseRelease(op::LeaseRelease),
    /// Publishes this identity's card in a channel, replacing an earlier
    /// one. Result: [`Written`].
    CardSet(op::CardSet),
    /// Lists the latest card of each identity in a channel. Result:
    /// `{"cards":[Card]}`.
    CardList(op::CardList),
    /// Reads the latest card of one identity in a channel. Result:
    /// [`Card`]. Refused with `not_found` when the identity has no card
    /// there.
    CardGet(op::CardGet),
    /// Reads what the group channels this identity is a member of hold
    /// about one identity: its latest card and status, owner, kind, issuer,
    /// memberships, and sub-identities, and the direct channel with it.
    /// Result: [`Participant`]. An identity no shared channel names has no
    /// card, channels, or subs.
    ParticipantGet(op::ParticipantGet),
    /// Reads the avatar of an identity's latest card. Result: [`AvatarData`].
    AvatarGet(op::AvatarGet),
    /// Sets or clears this identity's status in a channel. A status with
    /// neither emoji nor text clears it. Result: [`Written`].
    StatusSet(op::StatusSet),
    /// Lists the current status of each identity in a channel. Cleared
    /// statuses and those past `until_ms` by the daemon's clock are left
    /// out. Result: `{"statuses":[MemberStatus]}`.
    StatusList(op::StatusList),
    /// Reports the profile: the card and status this daemon publishes in
    /// every channel it is a member of. Result: [`ProfileState`].
    ProfileGet,
    /// Replaces the profile's card and publishes it in every channel,
    /// replacing cards set there with `card_set`. Channels joined later
    /// receive it when the identity becomes a member. Result:
    /// [`ProfileState`].
    ProfileSet(op::ProfileSet),
    /// Sets or clears the profile's status and publishes it in every
    /// channel, as for `profile_set`. Result: [`ProfileState`].
    ProfileStatus(op::ProfileStatus),
    /// Opens a binary vote. Result: [`Written`].
    VoteDeclare(op::VoteDeclare),
    /// Submits the owner's ballot. Result: [`Written`].
    VoteCast(op::VoteCast),
    /// Submits the owner's ballot in the reviewed electorate epoch. Result: [`Written`].
    VoteCastInEpoch(op::VoteCastInEpoch),
    /// Declares a quorum lease contract. Result: [`Written`].
    QuorumDeclare(op::QuorumDeclare),
    /// Lists votes and quorum lease contracts. Result: `{"quorums":[Quorum]}`.
    QuorumList(op::QuorumList),
    /// Lists the votes of a channel: the quorums of `quorum_list` whose
    /// kind is `vote`. Result: `{"quorums":[Quorum]}`.
    VoteList(op::VoteList),
    /// Requests a quorum lease. Result: [`Written`].
    QuorumAcquire(op::QuorumAcquire),
    /// Requests a lease extension. Result: [`Written`].
    QuorumRenew(op::QuorumRenew),
    /// Requests release of a quorum lease. Result: [`Written`].
    QuorumRelease(op::QuorumRelease),
    /// Publishes the next eligible candidate. Result: [`Written`].
    QuorumPropose(op::QuorumPropose),
    /// Acknowledges a candidate. Result: [`Written`].
    QuorumAck(op::QuorumAck),
    /// Moves the read cursor forward. Result: `{"cursor":…}`.
    MessageAck(op::MessageAck),
    /// Moves the read cursor back to just before a message, in the stream
    /// that holds it, so that the message and the entries after it are
    /// unread. A cursor already before the message stays. Result:
    /// `{"cursor":…}`, with `"sub"` when the message is in a sub-channel.
    MessageUnread(op::MessageUnread),
    /// Saves a readable message for later, with a reminder or without, or
    /// takes it off the list. Writes no entry, so other members do not
    /// learn it. Saving a saved message keeps the time it was first saved
    /// and replaces its reminder. Result: [`LaterState`].
    MessageSave(op::MessageSave),
    /// The messages saved for later: reminders that are due first, then
    /// those that are not, by time, then the rest, the most recently saved
    /// first. Result: [`LaterList`].
    MessageLater(op::MessageLater),
    /// Creates a sub-identity of the acting identity, held by this daemon,
    /// and admits it to a channel the acting identity is a member of.
    /// Result: [`Sub`].
    ///
    /// The sub-identity reads what is written from its admission on. It is
    /// removed with its issuer, and when its lifetime ends without a
    /// renewal. A sub-identity creates none.
    SubCreate(op::SubCreate),
    /// Extends the life of a sub-identity the acting identity created.
    /// Result: [`Sub`].
    SubRenew(op::SubRenew),
    /// Permanently binds this trusted connection to a currently admitted
    /// sub-identity. Requires a call without `as`. Subsequent calls derive
    /// their identity from the connection. The connection closes when the
    /// helper expires or is removed. Result: [`Sub`].
    SubBind(op::SubBind),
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

/// The most items a paged list returns, and the number any page returns
/// when the request names no `limit`. A limit of 0 is refused, and so is a
/// limit above this, except in `message_read` and `message_wait` on a
/// connection that is not a helper's.
pub const MAX_PAGE: usize = 100;

/// How long `message_fetch` and `attachment_get` wait for a peer when the
/// request names no `wait_ms`.
pub const DEFAULT_FETCH_WAIT_MS: u64 = 5_000;

impl Request {
    /// Whether the request may wait for an entry to arrive or for the
    /// daemon's state to change.
    pub fn waits(&self) -> bool {
        match self {
            Self::Changes(op::Changes { wait_ms, .. }) => *wait_ms > 0,
            Self::MessageWait(op::MessageWait { wait_ms, .. })
            | Self::MessageRead(op::MessageRead { wait_ms, .. })
            | Self::ChannelArchivePreview(op::ChannelArchivePreview { wait_ms, .. })
            | Self::InboxWait(op::InboxWait { wait_ms, .. }) => *wait_ms > 0,
            Self::MessageFetch(op::MessageFetch { wait_ms, .. })
            | Self::AttachmentGet(op::AttachmentGet { wait_ms, .. }) => {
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
