//! Message and task commands and their bulk input flag.

use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};

use super::Idem;

/// Bulk input.
#[derive(Args)]
pub(crate) struct Batch {
    /// Read one JSON object per line from stdin, each holding the fields
    /// of one request (see 'airc schema'), and print one result line per
    /// record. The exit status is 1 if any record failed.
    #[arg(long)]
    pub(crate) batch: bool,
}

#[derive(Subcommand)]
pub(crate) enum MessageCommand {
    /// Send a message with an attachment from a local file.
    Attach(AttachArgs),
    /// Verify an attachment and save it to a new local file.
    Download(DownloadArgs),
    /// Post a message to a channel.
    Send {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Message text. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// Message token this message replies to.
        #[arg(long, value_name = "MESSAGE")]
        reply_to: Option<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Forward a message of this channel or another, with an optional
    /// comment. Readers who cannot read the original's channel see only
    /// that a message was forwarded.
    Forward {
        /// Channel token or name to forward to.
        channel: String,
        /// Channel token or name of the message forwarded.
        from: String,
        /// Token of the message forwarded.
        message: String,
        /// Comment. '-' reads it from stdin.
        #[arg(default_value = "")]
        text: String,
        /// Sub-channel announcement token to forward to.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Identity key the comment addresses. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        idem: Idem,
    },
    /// Send a direct message.
    Dm {
        /// Contact token of the recipient.
        contact: String,
        /// Message text. '-' reads it from stdin.
        text: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// Fetch an entry by ID without changing the read cursor.
    Fetch {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Seconds to wait for a peer.
        #[arg(long, default_value_t = 5)]
        wait: u64,
    },
    /// Read a channel's entries after the read cursor.
    ///
    /// Reading does not move the cursor unless --ack is given.
    Read {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Read after this position instead of the cursor.
        #[arg(long, value_name = "POSITION")]
        after: Option<u64>,
        /// Largest number of entries.
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// If nothing is unread, wait up to this many seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        wait: u64,
        /// Move the read cursor past what is printed.
        #[arg(long)]
        ack: bool,
        /// Keep printing entries as they arrive, until interrupted.
        #[arg(long, conflicts_with = "wait")]
        follow: bool,
        /// Stop before the texts printed exceed this many bytes. At least
        /// one entry is printed. The JSON result holds the position to
        /// continue from.
        #[arg(long, value_name = "BYTES", conflicts_with = "follow")]
        max_bytes: Option<u64>,
    },
    /// Read a channel's latest entries without moving the cursor.
    History {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Read strictly before this position instead of from the end.
        #[arg(long, value_name = "POSITION")]
        before: Option<u64>,
        /// Largest number of entries, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Read conversation roots with reply and reaction summaries.
    Timeline {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long)]
        sub: Option<String>,
        /// Exclusive upper read position.
        #[arg(long, conflicts_with = "after")]
        before: Option<u64>,
        /// Exclusive lower read position.
        #[arg(long)]
        after: Option<u64>,
        /// Maximum entries, 1 through 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Open a message's thread, including its root and replies.
    Thread {
        /// Channel token or name.
        channel: String,
        /// Root or reply token.
        message: String,
        /// Exclusive upper reply position.
        #[arg(long, conflicts_with = "after")]
        before: Option<u64>,
        /// Exclusive lower reply position.
        #[arg(long)]
        after: Option<u64>,
        /// Maximum replies, 1 through 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Choose whether the replies of a thread address this identity.
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions, and by an identity
    /// that replied in it. A mention in a reply addresses its target
    /// whatever the choice.
    Watch {
        /// Channel token or name.
        channel: String,
        /// Token of the thread's first message or of a reply in it.
        message: String,
        /// Stop watching the thread.
        #[arg(long, conflicts_with = "default")]
        off: bool,
        /// Return to the default.
        #[arg(long)]
        default: bool,
    },
    /// Add or remove one emoji reaction.
    React {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// Remove this emoji.
        #[arg(long)]
        remove: bool,
        #[command(flatten)]
        idem: Idem,
    },
    /// Search locally readable message text across all conversations.
    Search {
        /// Case-insensitive literal text to find.
        query: String,
        /// Largest number of matches, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Read an exact entry and its neighbors in the original stream.
    Context {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Number of entries on each side, from 0 to 49.
        #[arg(long, default_value_t = 20)]
        radius: usize,
    },
    /// Find the timeline entry at a date without moving the read cursor.
    At {
        /// Channel token or name.
        channel: String,
        /// Optional sub-channel announcement token.
        #[arg(long)]
        sub: Option<String>,
        /// Unix milliseconds. Omit to select the beginning.
        #[arg(long)]
        at_ms: Option<u64>,
    },
    /// Print the unread entries that address you in any channel: mentions
    /// and direct messages. The read cursors do not move.
    Wait {
        /// If there is none, wait up to this many seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        timeout: u64,
        /// Largest number of entries.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// List unread group mentions and their message destinations.
    Mentions {
        /// Largest number of mentions, from 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Mark one mention seen without moving a conversation cursor.
    MentionRead {
        /// Group channel token or name.
        channel: String,
        /// Mention or notice token printed by message mentions.
        notice: String,
    },
    /// Move a channel's read cursor forward.
    Ack {
        /// Channel token or name.
        channel: String,
        /// Sub-channel announcement token.
        #[arg(long, value_name = "SUBCHANNEL")]
        sub: Option<String>,
        /// Position to move to.
        position: u64,
    },
    /// Move the read cursor back to just before a message, so that it and
    /// the entries after it are unread.
    Unread {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
    },
    /// Save a message for later, with a reminder or without, or take it off
    /// the list. Saving again replaces the reminder.
    Save {
        /// Channel token or name.
        channel: String,
        /// Message token.
        message: String,
        /// Seconds from now when the reminder is due.
        #[arg(long, value_name = "SECONDS", conflicts_with = "remove")]
        remind_in: Option<u64>,
        /// Take the message off the list.
        #[arg(long)]
        remove: bool,
    },
    /// List the messages saved for later: due reminders first.
    Later {
        /// Largest number to list, 1 to 100.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
}

#[derive(Args)]
pub(crate) struct AttachArgs {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Local file to send.
    pub(crate) file: PathBuf,
    /// Sub-channel announcement token.
    #[arg(long)]
    pub(crate) sub: Option<String>,
    /// Optional message text.
    #[arg(long, default_value = "")]
    pub(crate) text: String,
    /// Message this attachment replies to.
    #[arg(long, value_name = "MESSAGE")]
    pub(crate) reply_to: Option<String>,
    /// IANA media type.
    #[arg(long)]
    pub(crate) media_type: Option<String>,
    #[command(flatten)]
    pub(crate) idem: Idem,
}

#[derive(Args)]
pub(crate) struct DownloadArgs {
    /// Channel token or name.
    pub(crate) channel: String,
    /// Referring message token.
    pub(crate) message: String,
    /// Attachment token.
    pub(crate) blob: String,
    /// Path to create. An existing file is left intact.
    pub(crate) file: PathBuf,
    /// Seconds to wait for missing pieces to sync.
    #[arg(long, default_value_t = 5)]
    pub(crate) wait: u64,
}

#[derive(Subcommand)]
pub(crate) enum TaskCommand {
    /// Open a task. Prints its token, which later task commands take.
    Request {
        /// Channel token or name.
        channel: String,
        /// What is asked for. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        /// Seconds from now after which no result is wanted.
        #[arg(long, value_name = "SECONDS")]
        deadline_in: Option<u64>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Report on a task without ending it.
    Progress {
        /// Channel token or name.
        channel: String,
        /// Task token.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// End a task with a result.
    Result {
        /// Channel token or name.
        channel: String,
        /// Task token.
        #[arg(required_unless_present = "batch")]
        task: Option<String>,
        /// The report. '-' reads it from stdin.
        #[arg(required_unless_present = "batch")]
        text: Option<String>,
        /// Report that the task was not fulfilled.
        #[arg(long)]
        failed: bool,
        /// Identity key to address. Repeatable.
        #[arg(long, value_name = "IDENTITY")]
        mention: Vec<String>,
        #[command(flatten)]
        batch: Batch,
        #[command(flatten)]
        idem: Idem,
    },
    /// Withdraw a task you requested.
    Cancel {
        /// Channel token or name.
        channel: String,
        /// Task token.
        task: String,
        #[command(flatten)]
        idem: Idem,
    },
    /// List a channel's tasks, oldest first.
    List {
        /// Channel token or name.
        channel: String,
        /// Only tasks in this state.
        #[arg(long, value_enum)]
        state: Option<TaskStateArg>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum TaskStateArg {
    Open,
    Succeeded,
    Failed,
    Cancelled,
}
