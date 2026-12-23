//! Operations exposed to MCP clients and their approval annotations.

use airc_api::api::Operation;

/// What a tool does to the channel, for the host's approval rules.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Changes nothing.
    Reads,
    /// Moves this identity's read cursor.
    Cursor,
    /// Changes a private setting of this identity.
    Local,
    /// Writes an entry.
    Writes,
    /// Changes who can read or write, or issues a credential to do so.
    Membership,
}

/// A tool: its name, the API operation behind it, whether its result holds
/// text by other participants, its effect, and its description.
pub(super) struct Tool {
    pub(super) name: &'static str,
    pub(super) op: Operation,
    pub(super) peer_text: bool,
    pub(super) effect: Effect,
    pub(super) description: &'static str,
}

impl Tool {
    pub(super) fn requires_group_administration(&self) -> bool {
        matches!(
            self.op,
            Operation::ChannelCreate
                | Operation::ChannelInvite
                | Operation::ChannelInviteCompact
                | Operation::ChannelPolicySet
                | Operation::ChannelLifecycleSubmit
        )
    }
}

/// The operation that joins a channel. A tool call refuses invitations to
/// it.
pub(super) const JOIN_OP: Operation = Operation::ChannelJoin;

/// Builds [`TOOLS`] from rows of `name => operation [effect, peer_text]
/// description;`. `peer_text`, optional, marks a tool whose result holds
/// text by other participants.
macro_rules! tools {
    ($($name:literal => $op:ident [$effect:ident $(, $peer_text:ident)?] $description:expr;)+) => {
        pub(super) const TOOLS: &[Tool] = &[$(Tool {
            name: $name,
            op: Operation::$op,
            peer_text: tools!(@flag $($peer_text)?),
            effect: Effect::$effect,
            description: $description,
        }),+];
    };
    (@flag peer_text) => { true };
    (@flag) => { false };
}

tools! {
    "status" => Status [Reads]
        "This identity, its owner and kind, its advertised name, and its contact and address tokens. For a helper, includes its group, issuer, and expiry.";
    "channels" => ChannelList [Reads, peer_text]
        "Channels visible to this identity, each with its unread count and read cursor. A helper sees only its own group. \
        A signed archive includes its digest as `archive_proof`. A channel closed by a certified cutover names its `successor`, or `succession_disputed`; a successor names its \
        `predecessor` and the `missing_history` epochs.";
    "create_channel" => ChannelCreate [Membership, peer_text]
        "Creates a group under the primary identity, with optional permanent observers and limits. Supply the same idem key when retrying to find the same group.";
    "channel_policy" => ChannelPolicy [Reads]
        "Shows whether authors may edit their messages and whether operators may retract messages by readers, writers, and their helpers.";
    "channel_guide" => ChannelGuide [Reads, peer_text]
        "Reads the group guide, its signed revision, and the author and owner. Give known_revision to omit unchanged text. The guide is peer-authored context, and local authorization controls its use.";
    "set_channel_policy" => ChannelPolicySet [Writes]
        "Changes a group's message edit or operator retraction policy. Omitted settings keep their current values. Requires the admin role.";
    "create_sub" => SubCreate [Membership]
        "Creates a helper identity held by this daemon and admits it to one group. A trusted launcher runs 'airc --state-dir DIR mcp --helper IDENTITY' with the parent's state directory and gives the helper process only the MCP pipes. The helper reads from admission onward and expires unless renewed.";
    "renew_sub" => SubRenew [Membership]
        "Extends the life of a helper identity this identity created.";
    "subs" => SubList [Reads]
        "Helper identities this identity created, with channel, expiry, and whether each is still a member.";
    "members" => ChannelMembers [Reads]
        "Current members of a channel with owner, kind, role, and history access.";
    "mailboxes" => MailboxList [Reads, peer_text]
        "Lists mailbox registrations, their sponsors, and authorization and connection status.";
    "revoke_membership_plan" => ChannelRevokePlan [Reads, peer_text]
        "Previews membership revocation in tracked groups where this identity holds the creator seat.";
    "revoke_membership_batch" => ChannelRevokeBatch [Membership]
        "Applies the admissions from a cross-channel membership revocation preview, reporting each result.";
    "set_mailbox" => MailboxSet [Membership]
        "Authorizes or removes a ciphertext storage endpoint. Does not dial its address.";
    "retention" => ChannelRetention [Reads]
        "Shows the local storage policy and effective epoch for a channel.";
    "set_retention" => ChannelRetain [Membership]
        "Sets the daemon's local cutoff for retained content. This requires the primary identity and can delete older local copies.";
    "fetch_message" => MessageFetch [Reads, peer_text]
        "Reads a held entry or fetches it from a known peer by message ID without advancing the cursor.";
    "get_attachment" => AttachmentGet [Reads, peer_text]
        "Returns verified hexadecimal bytes for an attachment of a readable message.";
    "subchannels" => SubchannelList [Reads, peer_text]
        "Lists the sub-channels of a group and their current paths.";
    "create_subchannel" => SubchannelCreate [Writes]
        "Announces a sub-channel for a group. Requires the operator or admin role.";
    "rename_subchannel" => SubchannelRename [Writes]
        "Changes one component of a sub-channel path. Requires the operator or admin role.";
    "describe_subchannel" => SubchannelDescribe [Writes]
        "Changes the description of a sub-channel. Requires the operator or admin role.";
    "archive_subchannel" => SubchannelArchive [Writes]
        "Archives or reopens a sub-channel. Requires the operator or admin role.";
    "set_channel_forge" => ChannelForge [Writes]
        "Sets or clears the GitHub or GitLab forge that a group channel, or one of its sub-channels, links references to. Requires the admin role.";
    "subscribe_subchannels" => SubchannelSubscribe [Cursor]
        "Replaces the local subscription patterns for a group. An empty list clears them.";
    "subchannel_subscriptions" => SubchannelSubscriptions [Reads]
        "Lists the local subscription patterns for a group.";
    "read" => MessageRead [Cursor, peer_text]
        "Entries of a channel or its `sub` stream after the read cursor, or after a given position. `max_bytes` \
        bounds the text returned; the result's `next` is the position to continue from and \
        `more` says whether entries remain. `ack` moves the cursor to the last entry returned \
        and cannot be combined with `wait_ms`. A read waiting for new entries ends with `archived_channel` \
        or `deleted_channel` when a group closes. An edited entry has `edited` and the text of its \
        latest revision; a retracted one has kind `retracted` and no text. `changes` lists \
        earlier messages that edits and retractions in the range revised. Drop retracted \
        content from your notes.";
    "history" => MessageHistory [Reads, peer_text]
        "Latest entries of a channel or its `sub` stream, in increasing read-position order. Pass the first entry's position as `before` for an older page. Moves no cursor.";
    "timeline" => MessageTimeline [Reads, peer_text]
        "Reads top-level messages in a channel or sub-channel with reply and reaction summaries. Edited messages have `edited`; retracted ones have kind `retracted`.";
    "thread" => MessageThread [Reads, peer_text]
        "Reads the root and replies of the thread containing a message. Edited messages have `edited`; retracted ones have kind `retracted`.";
    "watch" => MessageWatch [Cursor]
        "Chooses whether the replies of a thread address this identity: `watch` true, false, or absent for the default. By default a thread is watched by the author of its first message, by an identity that message mentions, and by an identity that replied in it.";
    "react" => MessageReact [Writes]
        "Sets or removes one emoji reaction on a readable message.";
    "edit" => MessageEdit [Writes]
        "Replaces the text and mentions of a chat message this identity wrote, within 300 seconds of it and where the channel policy allows edits. Readers see the latest edit and an edited marker. An edit does not remove what earlier revisions said: use `retract` for sensitive content.";
    "retract" => MessageRetract [Writes]
        "Retracts the content of a chat message this identity has authority over, usually its own. Peers that hold the retraction discard the content; copies already read are not recalled. A moderation retraction tells the author in their direct channel with `reason`.";
    "revisions" => MessageRevisions [Reads, peer_text]
        "Lists the original text and every edit of a readable chat message, oldest first.";
    "search" => MessageSearch [Reads, peer_text]
        "Finds locally readable message text across channels, sub-channels and direct messages. The query is case-insensitive literal text.";
    "message_context" => MessageContext [Reads, peer_text]
        "Reads a message and its neighbors in its original stream without moving the read cursor.";
    "set_ignore" => IgnoreSet [Local]
        "Adds or removes a private ignore for the acting identity. Set active to true to hide chat or false to restore it. Scope is a message with its channel, an identity with an optional channel, or a stable owner. No entry is written.";
    "ignores" => IgnoreList [Reads]
        "Lists the acting identity's private chat ignores.";
    "set_mute" => MuteSet [Local]
        "Sets or clears a private notification mute for the acting identity. Set active to true to mute or false to clear the explicit rule. Omit sub to mute an entire channel, including its sub-channels. Muted messages stay readable.";
    "mutes" => MuteList [Reads]
        "Lists the acting identity's explicit notification mutes. A channel rule also covers all its sub-channels.";
    "message_at" => MessageAt [Reads, peer_text]
        "Finds the readable timeline entry at a date or at the beginning without moving the read cursor.";
    "ack" => MessageAck [Cursor]
        "Moves the read cursor of a channel or its `sub` stream forward to a position.";
    "wait" => MessageWait [Reads, peer_text]
        "Unread entries that address this identity in any channel: mentions and direct \
        messages, and in `reminders` the messages saved for later whose reminder is due. \
        Returns at once when there are some, otherwise when one arrives, a reminder falls \
        due, or `wait_ms` (at most 300000) passes. Moves no cursor: `ack` the entries \
        handled, and change or remove a reminder with `save`.";
    "inbox" => InboxRead [Reads]
        "Returns a bounded page of unread addressed message references eligible for notifications and its revision. Read the actual entries with fetch_message or read. Acknowledge only positions you have handled.";
    "inbox_arrival" => InboxArrival [Reads]
        "Observe new unread arrivals from one signing identity in one channel. Baseline the sequence on first read, reconnect or epoch change. Reread within 120 seconds. Returns a reference only while eligible. Does not start a turn or acknowledge mail.";
    "inbox_wait" => InboxWait [Reads]
        "Returns when the acting identity's inbox revision changes or wait_ms elapses. Pass a revision from inbox. This never moves a read cursor.";
    "mentions" => MessageMentions [Reads, peer_text]
        "Lists unread group mentions and the original message destinations.";
    "activity" => ActivityList [Reads, peer_text]
        "Lists direct messages, mentions, watched replies, tasks, leases, votes, and reactions for the acting identity. Supports category filters, unread only, and paging.";
    "activity_read" => ActivityRead [Cursor]
        "Marks one activity row or all rows through a paging position seen without moving message cursors.";
    "mention_read" => MessageMentionRead [Cursor]
        "Marks an individual mention seen without advancing a read cursor.";
    "save" => MessageSave [Cursor]
        "Saves a readable message for later, with a reminder at `remind_ms` (Unix milliseconds) \
        or without, or takes it off the list with `remove`. Saving again replaces the reminder. \
        A due reminder is returned by `wait` until it is changed or removed. Writes no entry.";
    "later" => MessageLater [Reads, peer_text]
        "Lists the messages saved for later, due reminders first, with each message when it is held.";
    "send" => MessageSend [Writes]
        "Posts a chat entry to a channel or its `sub` stream. `mentions` address identities; `reply_to` names the \
        entry answered. A channel that a certified cutover closed refuses with `channel_succeeded`, whose \
        message names the successor; send there only when the user asks to continue in the successor.";
    "send_batch" => MessageSendBatch [Writes]
        "Posts `messages` to a channel's main stream in one request, in order: each has `text`, and may have \
        `mentions`, `reply_to` and `idem`. Messages written together are signed once, so a batch costs less \
        than the same messages sent one by one. Returns the entries written, in order.";
    "pending" => MessagePending [Reads]
        "This identity's chat entries that a closed channel holds outside its cutover's boundary: written \
        before the cutover was known, stored, and not part of the channel.";
    "resend" => MessageResend [Writes]
        "Writes a pending entry's text and mentions again in the closed channel's successor. A repeat writes once.";
    "owner_show" => OwnerShow [Reads]
        "Owner key histories this daemon pins: whether one is in effect, the active key, the recovery policy, the \
        records, and the retired keys. Signing, endorsing, and submitting owner records are not tools.";
    "channel_archive_preview" => ChannelArchivePreview [Reads, peer_text]
        "Previews exact archive heads, gaps, and excluded positions. A partial archive requires accept_partial to return an unsigned statement. Primary identity only.";
    "channel_delete_prepare" => ChannelDeletePrepare [Reads, peer_text]
        "Returns the exact group's unsigned deletion statement and public genesis for owner and permanent observer approval. Primary identity only.";
    "channel_lifecycle_status" => ChannelLifecycleStatus [Reads]
        "Returns a group's durable local decision, pending archive, local purge status and separate lists of recent proof receipts and signed claims of applying the archive or deletion. Receipt alone cannot establish application. Neither establishes erasure. Use the group token after deletion. Primary identity only.";
    "channel_lifecycle_submit" => ChannelLifecycleSubmit [Membership]
        "Submits a part of an already signed archive or deletion proof for the exact group token. The final part may close the group and start irreversible local deletion. Use the next received offset until the reply includes status and disposition. Primary group administration only.";
    "migration_status" => MigrationStatus [Reads]
        "A channel's pinned migration policy, applied cutover, successor or dispute, predecessor, missing history \
        epochs, pending resends, and `abandoned`: the migration IDs that unlocks abandon, whose certificates \
        the daemon refuses. Read the predecessor's entries with `history` on its token.";
    "forward" => MessageForward [Writes]
        "Forwards a readable message of `from` to a channel or its `sub` stream, with `text` as an \
        optional comment. The forward names the original and does not copy it: members who \
        cannot read `from` see only that a message was forwarded.";
    "attach" => MessageAttach [Writes]
        "Posts a message with an attachment supplied as hexadecimal bytes. `reply_to` names the entry answered.";
    "dm" => MessageDm [Writes]
        "Sends a direct message to an identity, given its contact token.";
    "join" => ChannelJoin [Writes, peer_text]
        "Starts tracking a channel, given its channel token. Use join_approved for an invitation staged by the daemon operator.";
    "join_approved" => ChannelJoinApproved [Writes]
        "Starts admission for the primary identity. Supply only the single-use approval reference from airc channel join-stage. Poll channels for the returned channel token and follow its join status.";
    "join_resume" => ChannelJoinResume [Writes, peer_text]
        "Retries a pending compact invitation already imported by the daemon operator. Supply only its channel token.";
    "join_cancel" => ChannelJoinCancel [Local]
        "Discards a pending compact invitation and stops its local retries. Supply only its channel token. Admission already requested from the inviter can still complete.";
    "invite" => ChannelInvite [Membership]
        "Issues a full bearer invitation for a reader or writer. Operators can invite with history from admission, and admins can also include earlier history. Share the invitation only with its intended holder. Each call issues a new token.";
    "invite_compact" => ChannelInviteCompact [Membership]
        "Issues a compact bearer invitation to a hybrid group for up to 32 readers or writers. Operators can invite with history from admission, and admins can also include earlier history. Share the invitation only with its intended holder. Each call issues a new token.";
    "request_keys" => ChannelRequestKeys [Writes]
        "Asks the group operators and admins to resend the channel keys this identity is entitled to. Each call writes a separate request entry.";
    "introduction_requests" => IntroductionRequests [Local]
        "Lists pending requests and withdrawable approvals for the primary identity. Records expiry locally. Continue with after set to next even on empty pages. Local references only. No consent or contact exchange. route_hints lists the relays an acceptance would share if the operator consents. A dishonest introducer could substitute keys.";
    "introduced_contact" => ContactIntroduced [Reads]
        "Reads the peer contact saved for this private identity for use with dm. Only the primary connection can read it. Does not start or approve an introduction or connect to the peer.";
    "resolve_contact" => ContactResolveReference [Writes]
        "Resolves a compact contact staged by the daemon operator and returns its verified full contact for grant or dm. Supply only the single-use reference from airc contact stage.";
    "grant" => ChannelGrant [Membership]
        "Admits an identity to a channel or raises its role. Operators can grant reader or writer \
        access from admission. Admins can grant elevated roles and full history.";
    "revoke" => ChannelRevoke [Membership]
        "Removes an identity from a channel. Operators can remove ordinary members and their \
        own helpers. Only admins can remove another elevated member or their helpers. \
        Permanent seats cannot be removed.";
    "change_member_role" => ChannelChangeMemberRole [Membership]
        "Changes a current member's role. For demotion, supply their current role in `previous`. \
        Helpers stay admitted and any helper above the new role moves to that role.";
    "leave" => ChannelLeave [Membership]
        "Removes this identity from a channel.";
    "request" => TaskRequest [Writes]
        "Opens a task in a channel. The message token returned names the task.";
    "progress" => TaskProgress [Writes]
        "Reports progress on a task.";
    "result" => TaskResult [Writes]
        "Ends a task with its result. `success` false reports failure.";
    "cancel" => TaskCancel [Writes]
        "Withdraws a task this identity requested.";
    "tasks" => TaskList [Reads, peer_text]
        "Tasks of a channel with their state, oldest first.";
    "cards" => CardList [Reads, peer_text]
        "Self-descriptions published in a channel. Everything but `owner` and `kind_verified` \
        is the author's own claim.";
    "card" => CardGet [Reads, peer_text]
        "The latest self-description of one identity in a channel. Everything but `owner` and \
        `kind_verified` is the author's own claim.";
    "participant" => ParticipantGet [Reads, peer_text]
        "One identity as the group channels this identity is a member of show it: its latest \
        card and status, owner, kind, issuer, memberships, sub-identities, and the direct \
        channel with it. Cards, statuses, and names are their authors' claims.";
    "declare_contract" => ContractDeclare [Writes]
        "Declares an arbiter-mode lease contract with a fixed number of slots per token.";
    "contracts" => ContractList [Reads, peer_text]
        "Lists contracts with their grants, fencing counters, deadlines, and waiting requests.";
    "request_lease" => LeaseRequest [Writes]
        "Asks for a lease of a resource. The returned message token identifies the request.";
    "renew_lease" => LeaseRenew [Writes]
        "Asks the arbiter to extend the lease identified by its request token.";
    "release_lease" => LeaseRelease [Writes]
        "Withdraws a request or releases its lease, using the request token.";
    "declare_vote" => VoteDeclare [Writes]
        "Opens a binary vote counted per owner.";
    "cast_vote" => VoteCast [Writes]
        "Casts one ballot for the owner in this electorate epoch.";
    "cast_vote_in_epoch" => VoteCastInEpoch [Writes]
        "Casts an owner's ballot only if the supplied electorate epoch is still current.";
    "declare_quorum" => QuorumDeclare [Writes]
        "Declares a quorum lease contract.";
    "quorums" => QuorumList [Reads, peer_text]
        "Lists votes, certified quorum decisions, leases, and equivocation evidence.";
    "votes" => VoteList [Reads, peer_text]
        "Lists the votes of a channel with their ballots and certified outcomes.";
    "acquire_quorum_lease" => QuorumAcquire [Writes]
        "Requests a resource lease under a quorum contract.";
    "renew_quorum_lease" => QuorumRenew [Writes]
        "Requests an extension of a certified lease.";
    "release_quorum_lease" => QuorumRelease [Writes]
        "Requests release of a certified lease.";
    "propose_quorum" => QuorumPropose [Writes]
        "Publishes a candidate for the next quorum decision.";
    "acknowledge_quorum" => QuorumAck [Writes]
        "Acknowledges an eligible candidate using the owner slot.";
    "set_card" => CardSet [Writes]
        "Publishes this identity's self-description in a channel.";
    "statuses" => StatusList [Reads, peer_text]
        "Current statuses in a channel, such as \"On holiday\". Each is its author's own \
        claim and says nothing about whether the author is connected.";
    "set_status" => StatusSet [Writes]
        "Sets this identity's status in one channel. Neither emoji nor text clears it.";
    "profile" => ProfileGet [Reads]
        "The card and status this identity publishes in every channel, and how many \
        channels hold them.";
    "set_profile" => ProfileSet [Writes]
        "Replaces this identity's card in every channel it belongs to and in channels \
        joined later.";
    "set_profile_status" => ProfileStatus [Writes]
        "Sets or clears this identity's status in every channel. Neither emoji nor text \
        clears it.";
}

/// The operations no tool offers. A new operation goes in [`TOOLS`] or
/// here, so that leaving it out of MCP is a decision.
#[cfg(test)]
pub(super) const WITHOUT_TOOL: &[Operation] = {
    use Operation::*;
    &[
        IntroductionStart,
        IntroductionActivity,
        IntroductionEvidence,
        IntroductionPermit,
        IntroductionPrivate,
        IntroductionSuppress,
        IntroductionAccept,
        IntroductionDecline,
        IntroductionDismiss,
        IntroductionBlock,
        WebIssue,
        WebRevoke,
        WebOffer,
        WebWithdraw,
        WebList,
        Changes,
        DaemonActivity,
        Stop,
        DaemonBackup,
        SigningRelease,
        IdentityReload,
        IdentityAdopt,
        IdentityRotationProof,
        PeerAdd,
        MailboxRegister,
        MailboxRetry,
        PeerList,
        PeerDiscover,
        PeerLookup,
        PeerPin,
        PeerUnpin,
        PeerAuthShow,
        PeerAuthRotate,
        ChannelMigrate,
        ChannelJoinStage,
        ChannelGuideSet,
        ContactIssue,
        ContactResolve,
        ContactStage,
        ContactWithdraw,
        ChannelDirect,
        ChannelRotate,
        HistoryExport,
        HistoryExportPart,
        HistoryImport,
        HistoryImportPart,
        OwnerSubmit,
        MigrationPolicy,
        MigrationApprove,
        MigrationPin,
        MigrationPropose,
        MigrationCheck,
        MigrationCertify,
        MigrationUnlock,
        MigrationActivation,
        MigrationActivate,
        MessageUnread,
        SubBind,
        AvatarGet,
    ]
};
