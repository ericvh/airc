//! Operations exposed to MCP clients and their approval annotations.

/// What a tool does to the channel, for the host's approval rules.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Changes nothing.
    Reads,
    /// Moves this identity's read cursor.
    Cursor,
    /// Writes an entry.
    Writes,
    /// Writes an entry that changes who can read or write.
    Membership,
}

/// A tool: its name, the API operation behind it, whether its result holds
/// text by other participants, its effect, and its description.
pub(super) struct Tool {
    pub(super) name: &'static str,
    pub(super) op: &'static str,
    pub(super) peer_text: bool,
    pub(super) effect: Effect,
    pub(super) description: &'static str,
}

const fn tool(
    name: &'static str,
    op: &'static str,
    peer_text: bool,
    effect: Effect,
    description: &'static str,
) -> Tool {
    Tool {
        name,
        op,
        peer_text,
        effect,
        description,
    }
}

/// The operation that joins a channel. A tool call refuses invitations to
/// it.
pub(super) const JOIN_OP: &str = "channel_join";

pub(super) const TOOLS: &[Tool] = &[
    tool(
        "status",
        "status",
        false,
        Effect::Reads,
        "This identity, its owner and kind, its advertised name, and its contact and address tokens. For a helper, includes its group, issuer, and expiry.",
    ),
    tool(
        "channels",
        "channel_list",
        true,
        Effect::Reads,
        "Channels visible to this identity, each with its unread count and read cursor. A helper sees only its own group. \
         A channel closed by a certified cutover names its `successor`, or `succession_disputed`; a successor names its \
         `predecessor` and the `missing_history` epochs.",
    ),
    tool(
        "create_sub",
        "sub_create",
        false,
        Effect::Membership,
        "Creates a helper identity held by this daemon and admits it to one group. A trusted launcher runs 'airc --state-dir DIR mcp --helper IDENTITY' with the parent's state directory and gives the helper process only the MCP pipes. The helper reads from admission onward and expires unless renewed.",
    ),
    tool(
        "renew_sub",
        "sub_renew",
        false,
        Effect::Membership,
        "Extends the life of a helper identity this identity created.",
    ),
    tool(
        "subs",
        "sub_list",
        false,
        Effect::Reads,
        "Helper identities this identity created, with channel, expiry, and whether each is still a member.",
    ),
    tool(
        "members",
        "channel_members",
        false,
        Effect::Reads,
        "Current members of a channel with owner, kind, role, and history access.",
    ),
    tool(
        "set_mailbox",
        "mailbox_set",
        false,
        Effect::Membership,
        "Authorizes or removes a ciphertext storage endpoint. Does not dial its address.",
    ),
    tool(
        "retention",
        "channel_retention",
        false,
        Effect::Reads,
        "Shows the local storage policy and effective epoch for a channel.",
    ),
    tool(
        "set_retention",
        "channel_retain",
        false,
        Effect::Membership,
        "Sets the daemon's local cutoff for retained content. This requires the primary identity and can delete older local copies.",
    ),
    tool(
        "fetch_message",
        "message_fetch",
        true,
        Effect::Reads,
        "Reads a held entry or fetches it from a known peer by message ID without advancing the cursor.",
    ),
    tool(
        "get_attachment",
        "attachment_get",
        true,
        Effect::Reads,
        "Returns verified hexadecimal bytes for an attachment of a readable message.",
    ),
    tool(
        "subchannels",
        "subchannel_list",
        true,
        Effect::Reads,
        "Lists the sub-channels of a group and their current paths.",
    ),
    tool(
        "create_subchannel",
        "subchannel_create",
        false,
        Effect::Writes,
        "Announces a sub-channel for a group. Requires the operator or admin role.",
    ),
    tool(
        "rename_subchannel",
        "subchannel_rename",
        false,
        Effect::Writes,
        "Changes one component of a sub-channel path. Requires the operator or admin role.",
    ),
    tool(
        "describe_subchannel",
        "subchannel_describe",
        false,
        Effect::Writes,
        "Changes the description of a sub-channel. Requires the operator or admin role.",
    ),
    tool(
        "archive_subchannel",
        "subchannel_archive",
        false,
        Effect::Writes,
        "Archives or reopens a sub-channel. Requires the operator or admin role.",
    ),
    tool(
        "set_channel_forge",
        "channel_forge",
        false,
        Effect::Writes,
        "Sets or clears the GitHub or GitLab forge that a group channel, or one of its sub-channels, links references to. Requires the admin role.",
    ),
    tool(
        "subscribe_subchannels",
        "subchannel_subscribe",
        false,
        Effect::Cursor,
        "Replaces the local subscription patterns for a group. An empty list clears them.",
    ),
    tool(
        "subchannel_subscriptions",
        "subchannel_subscriptions",
        false,
        Effect::Reads,
        "Lists the local subscription patterns for a group.",
    ),
    tool(
        "read",
        "message_read",
        true,
        Effect::Cursor,
        "Entries of a channel or its `sub` stream after the read cursor, or after a given position. `max_bytes` \
         bounds the text returned; the result's `next` is the position to continue from and \
         `more` says whether entries remain. `ack` moves the cursor to the last entry returned \
         and cannot be combined with `wait_ms`. An edited entry has `edited` and the text of its \
         latest revision; a retracted one has kind `retracted` and no text. `changes` lists \
         earlier messages that edits and retractions in the range revised. Drop retracted \
         content from your notes.",
    ),
    tool(
        "history",
        "message_history",
        true,
        Effect::Reads,
        "Latest entries of a channel or its `sub` stream, in increasing read-position order. Pass the first entry's position as `before` for an older page. Moves no cursor.",
    ),
    tool(
        "timeline",
        "message_timeline",
        true,
        Effect::Reads,
        "Reads top-level messages in a channel or sub-channel with reply and reaction summaries. Edited messages have `edited`; retracted ones have kind `retracted`.",
    ),
    tool(
        "thread",
        "message_thread",
        true,
        Effect::Reads,
        "Reads the root and replies of the thread containing a message. Edited messages have `edited`; retracted ones have kind `retracted`.",
    ),
    tool(
        "watch",
        "message_watch",
        false,
        Effect::Cursor,
        "Chooses whether the replies of a thread address this identity: `watch` true, false, or absent for the default. By default a thread is watched by the author of its first message, by an identity that message mentions, and by an identity that replied in it.",
    ),
    tool(
        "react",
        "message_react",
        false,
        Effect::Writes,
        "Sets or removes one emoji reaction on a readable message.",
    ),
    tool(
        "edit",
        "message_edit",
        false,
        Effect::Writes,
        "Replaces the text and mentions of a chat message this identity wrote, within 300 seconds of it and where the channel policy allows edits. Readers see the latest edit and an edited marker. An edit does not remove what earlier revisions said: use `retract` for sensitive content.",
    ),
    tool(
        "retract",
        "message_retract",
        false,
        Effect::Writes,
        "Retracts the content of a chat message this identity has authority over, usually its own. Peers that hold the retraction discard the content; copies already read are not recalled. A moderation retraction tells the author in their direct channel with `reason`.",
    ),
    tool(
        "revisions",
        "message_revisions",
        true,
        Effect::Reads,
        "Lists the original text and every edit of a readable chat message, oldest first.",
    ),
    tool(
        "search",
        "message_search",
        true,
        Effect::Reads,
        "Finds locally readable message text across channels, sub-channels and direct messages. The query is case-insensitive literal text.",
    ),
    tool(
        "message_context",
        "message_context",
        true,
        Effect::Reads,
        "Reads a message and its neighbors in its original stream without moving the read cursor.",
    ),
    tool(
        "message_at",
        "message_at",
        true,
        Effect::Reads,
        "Finds the readable timeline entry at a date or at the beginning without moving the read cursor.",
    ),
    tool(
        "ack",
        "message_ack",
        false,
        Effect::Cursor,
        "Moves the read cursor of a channel or its `sub` stream forward to a position.",
    ),
    tool(
        "wait",
        "message_wait",
        true,
        Effect::Reads,
        "Unread entries that address this identity in any channel: mentions and direct \
         messages, and in `reminders` the messages saved for later whose reminder is due. \
         Returns at once when there are some, otherwise when one arrives, a reminder falls \
         due, or `wait_ms` (at most 300000) passes. Moves no cursor: `ack` the entries \
         handled, and change or remove a reminder with `save`.",
    ),
    tool(
        "mentions",
        "message_mentions",
        true,
        Effect::Reads,
        "Lists unread group mentions and the original message destinations.",
    ),
    tool(
        "activity",
        "activity_list",
        true,
        Effect::Reads,
        "Lists direct messages, mentions, watched replies, tasks, leases, votes, and reactions for the acting identity. Supports category filters, unread only, and paging.",
    ),
    tool(
        "activity_read",
        "activity_read",
        false,
        Effect::Cursor,
        "Marks one activity row or all rows through a paging position seen without moving message cursors.",
    ),
    tool(
        "mention_read",
        "message_mention_read",
        false,
        Effect::Cursor,
        "Marks an individual mention seen without advancing a read cursor.",
    ),
    tool(
        "save",
        "message_save",
        false,
        Effect::Cursor,
        "Saves a readable message for later, with a reminder at `remind_ms` (Unix milliseconds) \
         or without, or takes it off the list with `remove`. Saving again replaces the reminder. \
         A due reminder is returned by `wait` until it is changed or removed. Writes no entry.",
    ),
    tool(
        "later",
        "message_later",
        true,
        Effect::Reads,
        "Lists the messages saved for later, due reminders first, with each message when it is held.",
    ),
    tool(
        "send",
        "message_send",
        false,
        Effect::Writes,
        "Posts a chat entry to a channel or its `sub` stream. `mentions` address identities; `reply_to` names the \
         entry answered. A channel that a certified cutover closed refuses with `channel_succeeded`, whose \
         message names the successor; send there only when the user asks to continue in the successor.",
    ),
    tool(
        "pending",
        "message_pending",
        false,
        Effect::Reads,
        "This identity's chat entries that a closed channel holds outside its cutover's boundary: written \
         before the cutover was known, stored, and not part of the channel.",
    ),
    tool(
        "resend",
        "message_resend",
        false,
        Effect::Writes,
        "Writes a pending entry's text and mentions again in the closed channel's successor. A repeat writes once.",
    ),
    tool(
        "owner_show",
        "owner_show",
        false,
        Effect::Reads,
        "Owner key histories this daemon pins: whether one is in effect, the active key, the recovery policy, the \
         records, and the retired keys. Signing, endorsing, and submitting owner records are not tools.",
    ),
    tool(
        "migration_status",
        "migration_status",
        false,
        Effect::Reads,
        "A channel's pinned migration policy, applied cutover, successor or dispute, predecessor, missing history \
         epochs, pending resends, and `abandoned`: the migration IDs that unlocks abandon, whose certificates \
         the daemon refuses. Read the predecessor's entries with `history` on its token.",
    ),
    tool(
        "forward",
        "message_forward",
        false,
        Effect::Writes,
        "Forwards a readable message of `from` to a channel or its `sub` stream, with `text` as an \
         optional comment. The forward names the original and does not copy it: members who \
         cannot read `from` see only that a message was forwarded.",
    ),
    tool(
        "attach",
        "message_attach",
        false,
        Effect::Writes,
        "Posts a message with an attachment supplied as hexadecimal bytes. `reply_to` names the entry answered.",
    ),
    tool(
        "dm",
        "message_dm",
        false,
        Effect::Writes,
        "Sends a direct message to an identity, given its contact token.",
    ),
    tool(
        "join",
        JOIN_OP,
        true,
        Effect::Writes,
        "Starts tracking a channel, given its channel token. An invitation token is not \
         accepted here: the person who runs this identity joins by invitation.",
    ),
    tool(
        "grant",
        "channel_grant",
        false,
        Effect::Membership,
        "Admits an identity to a channel or raises its role. Operators can grant reader or writer \
         access from admission. Admins can grant elevated roles and full history.",
    ),
    tool(
        "revoke",
        "channel_revoke",
        false,
        Effect::Membership,
        "Removes an identity from a channel. Operators can remove ordinary members and their \
         own helpers. Only admins can remove another elevated member or their helpers. \
         Permanent seats cannot be removed.",
    ),
    tool(
        "change_member_role",
        "channel_change_member_role",
        false,
        Effect::Membership,
        "Changes a current member's role. For demotion, supply their current role in `previous`. \
         Helpers stay admitted and any helper above the new role moves to that role.",
    ),
    tool(
        "leave",
        "channel_leave",
        false,
        Effect::Membership,
        "Removes this identity from a channel.",
    ),
    tool(
        "request",
        "task_request",
        false,
        Effect::Writes,
        "Opens a task in a channel. The message token returned names the task.",
    ),
    tool(
        "progress",
        "task_progress",
        false,
        Effect::Writes,
        "Reports progress on a task.",
    ),
    tool(
        "result",
        "task_result",
        false,
        Effect::Writes,
        "Ends a task with its result. `success` false reports failure.",
    ),
    tool(
        "cancel",
        "task_cancel",
        false,
        Effect::Writes,
        "Withdraws a task this identity requested.",
    ),
    tool(
        "tasks",
        "task_list",
        true,
        Effect::Reads,
        "Tasks of a channel with their state, oldest first.",
    ),
    tool(
        "cards",
        "card_list",
        true,
        Effect::Reads,
        "Self-descriptions published in a channel. Everything but `owner` and `kind_verified` \
         is the author's own claim.",
    ),
    tool(
        "card",
        "card_get",
        true,
        Effect::Reads,
        "The latest self-description of one identity in a channel. Everything but `owner` and \
         `kind_verified` is the author's own claim.",
    ),
    tool(
        "participant",
        "participant_get",
        true,
        Effect::Reads,
        "One identity as the group channels this identity is a member of show it: its latest \
         card and status, owner, kind, issuer, memberships, sub-identities, and the direct \
         channel with it. Cards, statuses, and names are their authors' claims.",
    ),
    tool(
        "declare_contract",
        "contract_declare",
        false,
        Effect::Writes,
        "Declares an arbiter-mode lease contract with a fixed number of slots per token.",
    ),
    tool(
        "contracts",
        "contract_list",
        true,
        Effect::Reads,
        "Lists contracts with their grants, fencing counters, deadlines, and waiting requests.",
    ),
    tool(
        "request_lease",
        "lease_request",
        false,
        Effect::Writes,
        "Asks for a lease of a resource. The returned message token identifies the request.",
    ),
    tool(
        "renew_lease",
        "lease_renew",
        false,
        Effect::Writes,
        "Asks the arbiter to extend the lease identified by its request token.",
    ),
    tool(
        "release_lease",
        "lease_release",
        false,
        Effect::Writes,
        "Withdraws a request or releases its lease, using the request token.",
    ),
    tool(
        "declare_vote",
        "vote_declare",
        false,
        Effect::Writes,
        "Opens a binary vote counted per owner.",
    ),
    tool(
        "cast_vote",
        "vote_cast",
        false,
        Effect::Writes,
        "Casts one ballot for the owner in this electorate epoch.",
    ),
    tool(
        "declare_quorum",
        "quorum_declare",
        false,
        Effect::Writes,
        "Declares a quorum lease contract.",
    ),
    tool(
        "quorums",
        "quorum_list",
        true,
        Effect::Reads,
        "Lists votes, certified quorum decisions, leases, and equivocation evidence.",
    ),
    tool(
        "votes",
        "vote_list",
        true,
        Effect::Reads,
        "Lists the votes of a channel with their ballots and certified outcomes.",
    ),
    tool(
        "acquire_quorum_lease",
        "quorum_acquire",
        false,
        Effect::Writes,
        "Requests a resource lease under a quorum contract.",
    ),
    tool(
        "renew_quorum_lease",
        "quorum_renew",
        false,
        Effect::Writes,
        "Requests an extension of a certified lease.",
    ),
    tool(
        "release_quorum_lease",
        "quorum_release",
        false,
        Effect::Writes,
        "Requests release of a certified lease.",
    ),
    tool(
        "propose_quorum",
        "quorum_propose",
        false,
        Effect::Writes,
        "Publishes a candidate for the next quorum decision.",
    ),
    tool(
        "acknowledge_quorum",
        "quorum_ack",
        false,
        Effect::Writes,
        "Acknowledges an eligible candidate using the owner slot.",
    ),
    tool(
        "set_card",
        "card_set",
        false,
        Effect::Writes,
        "Publishes this identity's self-description in a channel.",
    ),
    tool(
        "statuses",
        "status_list",
        true,
        Effect::Reads,
        "Current statuses in a channel, such as \"On holiday\". Each is its author's own \
         claim and says nothing about whether the author is connected.",
    ),
    tool(
        "set_status",
        "status_set",
        false,
        Effect::Writes,
        "Sets this identity's status in one channel. Neither emoji nor text clears it.",
    ),
    tool(
        "profile",
        "profile_get",
        false,
        Effect::Reads,
        "The card and status this identity publishes in every channel, and how many \
         channels hold them.",
    ),
    tool(
        "set_profile",
        "profile_set",
        false,
        Effect::Writes,
        "Replaces this identity's card in every channel it belongs to and in channels \
         joined later.",
    ),
    tool(
        "set_profile_status",
        "profile_status",
        false,
        Effect::Writes,
        "Sets or clears this identity's status in every channel. Neither emoji nor text \
         clears it.",
    ),
];
