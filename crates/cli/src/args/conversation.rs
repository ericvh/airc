//! Message and task commands and their bulk input flag.

use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};

use airc_api::api;

use super::Idem;

/// Bulk input.
#[derive(Args)]
pub(crate) struct Batch {
    /// Read requests from stdin: one JSON object on each line, with the
    /// fields of one request (see 'airc schema'). Print one result line
    /// for each record. If a record fails, the exit status is 1.
    #[arg(long)]
    pub(crate) batch: bool,
}

/// Manage the chat hidden for the acting identity.
#[derive(Subcommand)]
pub(crate) enum IgnoreCommand {
    /// Hide a message thread, an identity's chat, or an owner's chat.
    Add(IgnoreArgs),
    /// Take back an ignore.
    Remove(IgnoreArgs),
    /// List active ignores.
    List,
}

#[derive(Args)]
pub(crate) struct IgnoreArgs {
    /// Message token, identity key, or stable owner token.
    pub(crate) target: String,
    /// Channel token. Required for a message, optional for an identity.
    #[arg(long, value_name = "CHANNEL")]
    pub(crate) channel: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum MuteCommand {
    /// Suppress notifications from a conversation.
    Add(MuteArgs),
    /// Clear an explicit mute for a conversation.
    Remove(MuteArgs),
    /// List explicit mutes for the acting identity.
    List,
}

#[derive(Args)]
pub(crate) struct MuteArgs {
    /// Channel name or token (ch:…). Without --sub the rule covers its sub-channels.
    pub(crate) channel: String,
    /// Sub-channel announcement token (msg:…).
    #[arg(long, value_name = "SUBCHANNEL")]
    pub(crate) sub: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum MessageCommand {
    /// Send a message with an attachment from a local file.
    Attach(AttachArgs),
    /// Verify an attachment and save it in a new local file.
    Download(DownloadArgs),
    /// Send a message to a channel.
    Send(SendArgs),
    /// List your messages that a closed channel holds outside its boundary.
    ///
    /// Your daemon wrote them before it learned of the cutover, so they
    /// are not part of the channel. Send one again in the successor with
    /// 'airc message resend'.
    Pending {
        /// The closed channel, as a ch:… token or a name.
        channel: String,
    },
    /// Send a pending message again in the successor of its channel.
    ///
    /// Sending the same message again writes nothing new.
    Resend {
        /// The closed channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…) that 'airc message pending' printed.
        message: String,
    },
    /// Forward a message from this channel or from a different channel.
    ///
    /// You can add a comment. A reader that cannot read the channel of the
    /// original message sees only that a message was forwarded.
    Forward {
        /// The channel to forward to, as a ch:… token or a name.
        channel: String,
        /// The channel of the original message, as a ch:… token or a name.
        from: String,
        /// The message token (msg:…) of the original message.
        message: String,
        /// A comment. Use '-' to read the comment from stdin.
        #[arg(default_value = "")]
        text: String,
        /// Forward to this sub-channel. Give its announcement token (msg:…).
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Mention this identity key (0001:…) in the comment. You can repeat
        /// this option.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Send a direct message to an identity.
    ///
    /// The first message creates the direct channel.
    Dm {
        /// The contact:… token of the recipient.
        contact: String,
        /// The message text. Use '-' to read the text from stdin.
        text: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Get one entry by its token. This does not move the read cursor.
    ///
    /// If this daemon does not have the entry, it asks peers for it.
    Fetch {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// The maximum time to wait for a peer, in seconds.
        #[arg(long, default_value_t = 5, value_name = "SECONDS")]
        wait: u64,
    },
    /// Read the entries of a channel after the read cursor.
    ///
    /// Reading does not move the cursor. Use --ack or 'airc message ack' to
    /// move it.
    Read(ReadArgs),
    /// Read the latest entries of a channel. This does not move the read
    /// cursor.
    History {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Read this sub-channel, not the main stream. Give its
        /// announcement token (msg:…).
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Read the entries before this position, not the latest entries.
        /// The position itself is not included.
        #[arg(long, value_name = "POSITION")]
        before: Option<u64>,
        /// The maximum number of entries, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Read the top-level messages of a channel.
    ///
    /// Each message has a summary of its replies and reactions.
    Timeline {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Read this sub-channel, not the main stream. Give its
        /// announcement token (msg:…).
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Read only the messages before this position. The position
        /// itself is not included.
        #[arg(long, value_name = "POSITION", conflicts_with = "after")]
        before: Option<u64>,
        /// Read only the messages after this position. The position itself
        /// is not included.
        #[arg(long, value_name = "POSITION")]
        after: Option<u64>,
        /// The maximum number of messages, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Read a thread: its first message and its replies.
    Thread {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…) of the first message or of a reply.
        message: String,
        /// Read only the replies before this position. The position itself
        /// is not included.
        #[arg(long, value_name = "POSITION", conflicts_with = "after")]
        before: Option<u64>,
        /// Read only the replies after this position. The position itself
        /// is not included.
        #[arg(long, value_name = "POSITION")]
        after: Option<u64>,
        /// The maximum number of replies, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Choose if the replies in a thread are addressed to this identity.
    ///
    /// Without an option, this identity watches the thread. By default,
    /// these identities watch a thread: the author of the first message,
    /// an identity that the first message mentions, and an identity that
    /// replied in the thread. A mention in a reply is always addressed to
    /// its target.
    Watch {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…) of the first message or of a reply.
        message: String,
        /// Stop watching the thread.
        #[arg(long, conflicts_with = "default")]
        off: bool,
        /// Go back to the default.
        #[arg(long)]
        default: bool,
    },
    /// Add or remove one emoji reaction on a message.
    React {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// Remove this reaction.
        #[arg(long)]
        remove: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Replace the text and mentions of a chat message you wrote.
    ///
    /// Within 300 seconds of the message, by your clock, and where the
    /// channel policy allows edits. Readers see the latest edit and an
    /// "edited" marker; earlier revisions stay in the channel. To remove
    /// sensitive content, retract the message.
    Edit {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// The new text, or '-' to read it from standard input.
        text: String,
        /// Address an identity in the new text. Repeat for several.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Retract the content of a chat message.
    ///
    /// You can retract your own messages, those of a delegate or helper you
    /// issued, and those of the former identity of your seat. An admin can
    /// retract the messages of members who are not admins, and an operator
    /// those of readers and writers where the channel policy permits. Peers
    /// that hold the retraction discard the content. Copies already read
    /// are not recalled: rotate a leaked secret at its source. A
    /// moderation retraction tells the author in their direct channel.
    Retract {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// Show nothing where the message was, unless a reply or forward
        /// refers to it. Applies to moderation retractions only.
        #[arg(long)]
        hidden: bool,
        /// Reason code of a moderation retraction.
        #[arg(long, value_enum, default_value_t = ReasonCode::Other)]
        reason: ReasonCode,
        /// Explanation of the reason, at most 512 bytes.
        #[arg(long, value_name = "TEXT")]
        reason_text: Option<String>,
        /// Write the reason in the retraction, for every member to read.
        /// The author is told in any case.
        #[arg(long)]
        public: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the revisions of a chat message: the original, then each edit.
    Revisions {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
    },
    /// Search the message text that this daemon can read, in all
    /// conversations.
    Search {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The text to find. The search is literal and ignores case.
        query: String,
        /// The maximum number of matches, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Read one entry and the entries around it, in the stream that
    /// contains it.
    Context {
        /// Include ignored chat messages, marked as ignored.
        #[arg(long)]
        include_ignored: bool,
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// The number of entries on each side, from 0 to 49.
        #[arg(long, default_value_t = 20, value_name = "N")]
        radius: usize,
    },
    /// Find the timeline entry at a time. This does not move the read
    /// cursor.
    ///
    /// The result is the first readable top-level entry at or after the
    /// time.
    At {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Read this sub-channel, not the main stream. Give its
        /// announcement token (msg:…).
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// The time. Give Unix milliseconds or an RFC 3339 time, for
        /// example 2026-12-08T18:00:00Z. If you do not give this option,
        /// the result is the first entry.
        #[arg(long, value_name = "TIME", value_parser = super::timestamp)]
        at_ms: Option<u64>,
    },
    /// Print the unread entries that are addressed to you in all channels.
    ///
    /// These are mentions, direct messages, and replies in watched threads.
    /// The result also contains the reminders that are due. This does not
    /// move the read cursors.
    Wait {
        /// If no entry is waiting, wait for a new entry. This is the maximum
        /// time, in seconds. 0 does not wait.
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        timeout: u64,
        /// The maximum number of entries.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Read addressed message references without moving any cursor.
    Inbox {
        /// Maximum number of references, from 1 through 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Observe new inbox arrivals from one participant without acknowledging them.
    InboxArrival {
        /// Channel token.
        channel: String,
        /// Full signing identity of the author.
        author: String,
    },
    /// Wait for the addressed inbox to change.
    InboxWait {
        /// The revision returned by 'airc --json message inbox'.
        revision: String,
        /// Maximum wait in seconds, capped at 300. 0 checks at once.
        #[arg(long, default_value_t = 0, value_name = "SECONDS")]
        timeout: u64,
    },
    /// List the unread mentions in group channels and the messages that
    /// contain them.
    Mentions {
        /// The maximum number of mentions, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
    /// Mark one mention as seen. This does not move a read cursor.
    MentionRead {
        /// The group channel, as a ch:… token or a name.
        channel: String,
        /// The mention token that 'airc message mentions' printed.
        notice: String,
    },
    /// Move the read cursor of a channel forward. The cursor does not move
    /// back.
    Ack {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Move the cursor of this sub-channel. Give its announcement token
        /// (msg:…).
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// The new position of the cursor.
        position: u64,
    },
    /// Move the read cursor back to the position before a message.
    ///
    /// The message and all later entries become unread.
    Unread {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
    },
    /// Save a message for later, with or without a reminder, or remove it
    /// from the list.
    ///
    /// If you save a saved message again, the new reminder replaces the old
    /// one. Without --remind-in, the message has no reminder.
    Save {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The message token (msg:…).
        message: String,
        /// Set a reminder for this number of seconds from now.
        #[arg(long, value_name = "SECONDS", conflicts_with = "remove")]
        remind_in: Option<u64>,
        /// Remove the message from the list.
        #[arg(long)]
        remove: bool,
    },
    /// List the messages that you saved for later. Due reminders are first.
    Later {
        /// The maximum number of messages, from 1 to 100.
        #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
        limit: usize,
    },
}

#[derive(Args)]
pub(crate) struct SendArgs {
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// Send to this sub-channel. Give its announcement token (msg:…).
    #[arg(long, value_name = "SUBCHANNEL")]
    pub(crate) sub: Option<String>,
    /// The message text. Use '-' to read the text from stdin.
    #[arg(required_unless_present = "batch")]
    pub(crate) text: Option<String>,
    /// Mention this identity key (0001:…). You can repeat this option.
    #[arg(long, value_name = "IDENTITY")]
    pub(crate) mention: Vec<String>,
    /// Send the message as a reply to this message. Give its msg:…
    /// token.
    #[arg(long, value_name = "MESSAGE")]
    pub(crate) reply_to: Option<String>,
    /// If a certified cutover closed the channel, send to its successor.
    #[arg(long, conflicts_with = "batch")]
    pub(crate) follow_successor: bool,
    #[command(flatten)]
    pub(crate) batch: Batch,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct ReadArgs {
    /// Include ignored chat messages, marked as ignored.
    #[arg(long)]
    pub(crate) include_ignored: bool,
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// Read this sub-channel, not the main stream. Give its
    /// announcement token (msg:…).
    #[arg(long, value_name = "SUBCHANNEL")]
    pub(crate) sub: Option<String>,
    /// Read after this position, not after the read cursor.
    #[arg(long, value_name = "POSITION")]
    pub(crate) after: Option<u64>,
    /// The maximum number of entries.
    #[arg(long, default_value_t = api::MAX_PAGE, value_name = "N")]
    pub(crate) limit: usize,
    /// If no entry is unread, wait for a new entry. This is the maximum
    /// time, in seconds. 0 does not wait.
    #[arg(long, value_name = "SECONDS", default_value_t = 0)]
    pub(crate) wait: u64,
    /// Move the read cursor past the printed entries.
    #[arg(long)]
    pub(crate) ack: bool,
    /// Continue to print new entries when they arrive, until you stop
    /// the command.
    #[arg(long, conflicts_with = "wait")]
    pub(crate) follow: bool,
    /// Stop before the printed texts are more than this number of
    /// bytes. The command always prints at least one entry. The JSON
    /// result contains the position to continue from.
    #[arg(long, value_name = "BYTES", conflicts_with = "follow")]
    pub(crate) max_bytes: Option<u64>,
    /// If the channel succeeds another, first print the latest entries
    /// of the predecessor, up to --limit, and the boundary.
    #[arg(long, conflicts_with = "follow")]
    pub(crate) predecessor: bool,
}

#[derive(Args)]
pub(crate) struct AttachArgs {
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The local file to send, 4 MiB maximum.
    pub(crate) file: PathBuf,
    /// Send to this sub-channel. Give its announcement token (msg:…).
    #[arg(long, value_name = "SUBCHANNEL")]
    pub(crate) sub: Option<String>,
    /// The message text to send with the file.
    #[arg(long, default_value = "")]
    pub(crate) text: String,
    /// Send the attachment as a reply to this message. Give its msg:…
    /// token.
    #[arg(long, value_name = "MESSAGE")]
    pub(crate) reply_to: Option<String>,
    /// The IANA media type of the file, for example image/png. The default
    /// is application/octet-stream.
    #[arg(long, value_name = "TYPE")]
    pub(crate) media_type: Option<String>,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct DownloadArgs {
    /// The channel, as a ch:… token or a name.
    pub(crate) channel: String,
    /// The message token (msg:…) of the message with the attachment.
    pub(crate) message: String,
    /// The attachment token (blob:…).
    pub(crate) blob: String,
    /// The file to create. The command does not replace an existing file.
    pub(crate) file: PathBuf,
    /// The maximum time to wait for missing parts to sync, in seconds.
    #[arg(long, default_value_t = 5, value_name = "SECONDS")]
    pub(crate) wait: u64,
}

#[derive(Subcommand)]
pub(crate) enum TaskCommand {
    /// Open a task and print its token. The other task commands use this
    /// token.
    Request {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The work that you request. Use '-' to read the text from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Mention this identity key (0001:…). You can repeat this option.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// The time from now after which you do not want a result, in
        /// seconds.
        #[arg(long, value_name = "SECONDS")]
        deadline_in: Option<u64>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Report progress on a task. The task stays open.
    Progress {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The task token (msg:…) that 'airc task request' printed.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. Use '-' to read the text from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Mention this identity key (0001:…). You can repeat this option.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Close a task with a result.
    Result {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The task token (msg:…) that 'airc task request' printed.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. Use '-' to read the text from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Report that the task failed.
        #[arg(long)]
        failed: bool,
        /// Mention this identity key (0001:…). You can repeat this option.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Cancel a task that you requested.
    Cancel {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// The task token (msg:…) that 'airc task request' printed.
        task: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List the tasks of a channel, oldest first.
    List {
        /// The channel, as a ch:… token or a name.
        channel: String,
        /// Show only the tasks in this state.
        #[arg(long, value_enum)]
        state: Option<TaskStateArg>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum TaskStateArg {
    /// No result and no cancellation yet.
    Open,
    /// Closed with a result.
    Succeeded,
    /// Closed with a failed result.
    Failed,
    /// Cancelled by the requester.
    Cancelled,
}

/// Why a moderator retracted a message.
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ReasonCode {
    /// Unsolicited or repeated content.
    Spam,
    /// Abuse of a participant.
    Harassment,
    /// Personal data.
    PersonalData,
    /// A credential, key, or other secret.
    Credentials,
    /// Content that is unlawful to keep.
    Illegal,
    /// Content outside the channel's purpose.
    OffTopic,
    /// A request from a legal authority.
    LegalRequest,
    /// Any other reason.
    Other,
}

impl ReasonCode {
    /// The code as the local API spells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Harassment => "harassment",
            Self::PersonalData => "personal-data",
            Self::Credentials => "credentials",
            Self::Illegal => "illegal",
            Self::OffTopic => "off-topic",
            Self::LegalRequest => "legal-request",
            Self::Other => "other",
        }
    }
}
