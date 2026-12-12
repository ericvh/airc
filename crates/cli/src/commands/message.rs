//! Conversation commands and streamed reads.

use std::io::Write;
use std::process::ExitCode;

use airc_api::api::{self, Request};
use airc_api::client::Client;
use serde_json::Value;

use super::Session;
use super::batch::{self, BatchCommand};
use crate::args::{Batch, Idem, MessageCommand};
use crate::attachments;
use crate::output::{
    CommandOutput, Failure, Mode, Output, field, label, list, now_ms, optional, optional_num,
    printable, records, short, text_argument, typed, utc, written, yes,
};

pub(super) fn execute(
    command: MessageCommand,
    session: &Session,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let call = |request| session.call(request);
    let output = match command {
        MessageCommand::Attach(args) => attachments::attach(args, call),
        MessageCommand::Download(args) => attachments::download(args, call),
        MessageCommand::Send {
            channel,
            sub,
            batch: Batch { batch: true },
            ..
        } => return batch::run(BatchCommand::Send { sub }, channel, session, mode),
        MessageCommand::Send {
            channel,
            sub,
            text,
            mention,
            reply_to,
            follow_successor,
            idem,
            ..
        } => send(
            session,
            channel,
            sub,
            text,
            mention,
            reply_to,
            follow_successor,
            idem,
        ),
        MessageCommand::Pending { channel } => pending(call(Request::MessagePending { channel })?),
        MessageCommand::Resend { channel, message } => {
            resend(call(Request::MessageResend { channel, message })?)
        }
        MessageCommand::Forward {
            channel,
            from,
            message,
            text,
            sub,
            mention,
            idem,
        } => written(
            "Forwarded",
            call(Request::MessageForward {
                channel,
                sub,
                from,
                message,
                text: text_argument(text)?,
                mentions: mention,
                idem: idem.idem,
            })?,
        ),
        MessageCommand::Dm {
            contact,
            text,
            idem,
        } => dm(call(Request::MessageDm {
            contact,
            text: text_argument(text)?,
            idem: idem.idem,
        })?),
        MessageCommand::Fetch {
            include_ignored,
            channel,
            message,
            wait,
        } => fetch(call(Request::MessageFetch {
            include_ignored,
            channel,
            message,
            wait_ms: Some(wait.saturating_mul(1000)),
        })?),
        MessageCommand::Read {
            include_ignored,
            channel,
            sub,
            after,
            limit,
            ack,
            follow: true,
            ..
        } => {
            return follow(
                &mut session.connect()?,
                channel,
                sub,
                after,
                limit,
                ack,
                include_ignored,
                mode,
            );
        }
        MessageCommand::Read {
            include_ignored,
            channel,
            sub,
            after,
            limit,
            wait,
            ack,
            follow: false,
            max_bytes,
            predecessor,
        } => read(
            session,
            channel,
            sub,
            after,
            limit,
            wait,
            ack,
            max_bytes,
            predecessor,
            include_ignored,
        ),
        MessageCommand::History {
            include_ignored,
            channel,
            sub,
            before,
            limit,
        } => history(call(Request::MessageHistory {
            include_ignored,
            channel,
            sub,
            before,
            limit: Some(limit),
        })?),
        MessageCommand::Timeline {
            include_ignored,
            channel,
            sub,
            before,
            after,
            limit,
        } => timeline(call(Request::MessageTimeline {
            include_ignored,
            channel,
            sub,
            before,
            after,
            limit: Some(limit),
        })?),
        MessageCommand::Thread {
            include_ignored,
            channel,
            message,
            before,
            after,
            limit,
        } => thread(call(Request::MessageThread {
            include_ignored,
            channel,
            message,
            before,
            after,
            limit: Some(limit),
        })?),
        MessageCommand::Watch {
            channel,
            message,
            off,
            default,
        } => watch(call(Request::MessageWatch {
            channel,
            message,
            watch: (!default).then_some(!off),
        })?),
        MessageCommand::React {
            channel,
            message,
            emoji,
            remove,
            idem,
        } => written(
            "Reaction updated",
            call(Request::MessageReact {
                channel,
                message,
                emoji,
                active: !remove,
                idem: idem.idem,
            })?,
        ),
        MessageCommand::Edit {
            channel,
            message,
            text,
            mention,
            idem,
        } => written(
            "Edited with",
            call(Request::MessageEdit {
                channel,
                message,
                text: text_argument(text)?,
                mentions: mention,
                idem: idem.idem,
            })?,
        ),
        MessageCommand::Retract {
            channel,
            message,
            hidden,
            reason,
            reason_text,
            public,
            idem,
        } => retract(call(Request::MessageRetract {
            channel,
            message,
            visibility: if hidden {
                api::Visibility::Hidden
            } else {
                api::Visibility::Shown
            },
            reason: Some(reason.name().to_owned()),
            reason_text,
            public,
            idem: idem.idem,
        })?),
        MessageCommand::Revisions { channel, message } => {
            revisions(call(Request::MessageRevisions { channel, message })?)
        }
        MessageCommand::Search {
            query,
            limit,
            include_ignored,
        } => search(call(Request::MessageSearch {
            include_ignored,
            query,
            limit: Some(limit),
        })?),
        MessageCommand::Context {
            include_ignored,
            channel,
            message,
            radius,
        } => context(call(Request::MessageContext {
            include_ignored,
            channel,
            message,
            radius: Some(radius),
        })?),
        MessageCommand::At {
            channel,
            sub,
            at_ms,
        } => at(call(Request::MessageAt {
            channel,
            sub,
            at_ms,
        })?),
        MessageCommand::Wait { timeout, limit } => wait(call(Request::MessageWait {
            wait_ms: timeout.saturating_mul(1000),
            limit: Some(limit),
        })?),
        MessageCommand::Inbox { limit } => inbox(call(Request::InboxRead { limit: Some(limit) })?),
        MessageCommand::InboxArrival { channel, author } => {
            let value = call(Request::InboxArrival { channel, author })?;
            let sample: api::InboxArrival = typed(&value)?;
            let message = sample
                .entry
                .as_ref()
                .map_or("-", |entry| entry.message.as_str());
            let plain = format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                sample.identity,
                sample.owner,
                sample.channel,
                sample.author,
                sample.epoch,
                sample.sequence,
                message,
                sample.revision
            );
            let text = format!(
                "Inbox arrival {} for {} from {} in {}  {}\nEpoch {}  Revision {}",
                sample.sequence,
                sample.identity,
                sample.author,
                sample.channel,
                message,
                sample.epoch,
                sample.revision
            );
            Ok(Output::single(value, plain, text))
        }
        MessageCommand::InboxWait { revision, timeout } => inbox_wait(call(Request::InboxWait {
            revision,
            wait_ms: timeout.saturating_mul(1000),
        })?),
        MessageCommand::Mentions { limit } => {
            mentions(call(Request::MessageMentions { limit: Some(limit) })?)
        }
        MessageCommand::MentionRead { channel, notice } => Ok(Output {
            plain: None,
            text: "Mention marked read".to_owned(),
            value: call(Request::MessageMentionRead { channel, notice })?,
        }),
        MessageCommand::Ack {
            channel,
            sub,
            position,
        } => ack(call(Request::MessageAck {
            channel,
            sub,
            position,
        })?),
        MessageCommand::Save {
            channel,
            message,
            remind_in,
            remove,
        } => save(call(Request::MessageSave {
            channel,
            message,
            remind_ms: remind_in
                .map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000))),
            remove,
        })?),
        MessageCommand::Later { limit } => {
            later(call(Request::MessageLater { limit: Some(limit) })?)
        }
        MessageCommand::Unread { channel, message } => {
            unread(call(Request::MessageUnread { channel, message })?)
        }
    }?;
    Ok(CommandOutput::Buffered(output))
}

/// `message send`: sends `text`, in the successor of `channel` when
/// `follow_successor`.
#[allow(
    clippy::too_many_arguments,
    reason = "one parameter for each option of the command"
)]
fn send(
    session: &Session,
    channel: String,
    sub: Option<String>,
    text: Option<String>,
    mention: Vec<String>,
    reply_to: Option<String>,
    follow_successor: bool,
    idem: Idem,
) -> Result<Output, Failure> {
    let channel = if follow_successor {
        successor_or_self(session, channel)?
    } else {
        channel
    };
    let value = session.call(Request::MessageSend {
        channel,
        sub,
        text: text_argument(text.unwrap_or_default())?,
        mentions: mention,
        reply_to,
        idem: idem.idem,
    })?;
    let entry: api::Written = typed(&value)?;
    let text = if follow_successor {
        format!("Sent {} in {}", entry.id, entry.channel)
    } else {
        format!("Sent {}", entry.id)
    };
    Ok(Output::single(value, entry.id, text))
}

/// `message pending`: the daemon's answer `value`.
fn pending(value: Value) -> Result<Output, Failure> {
    let items: Vec<api::Message> = list(&value, "items")?;
    Ok(Output::listing(
        value,
        &items,
        message_fields,
        message_line,
        Some("No messages wait to be resent"),
    ))
}

/// `message resend`: the daemon's answer `value`.
fn resend(value: Value) -> Result<Output, Failure> {
    let entry: api::Written = typed(&value)?;
    let text = format!("Resent as {} in {}", entry.id, entry.channel);
    Ok(Output::single(value, entry.id, text))
}

/// `message dm`: the daemon's answer `value`.
fn dm(value: Value) -> Result<Output, Failure> {
    let entry: api::Written = typed(&value)?;
    Ok(Output {
        plain: None,
        text: format!("Sent {} in {}", entry.id, entry.channel),
        value,
    })
}

/// `message fetch`: the daemon's answer `value`.
fn fetch(value: Value) -> Result<Output, Failure> {
    let item: api::Message = typed(&value)?;
    Ok(Output {
        plain: records([message_fields(&item)]),
        text: message_line(&item),
        value,
    })
}

/// `message read` without `--follow`. With `predecessor`, the entries of
/// the channel's predecessor come first.
#[allow(
    clippy::too_many_arguments,
    reason = "one parameter for each option of the command"
)]
fn read(
    session: &Session,
    channel: String,
    sub: Option<String>,
    after: Option<u64>,
    limit: usize,
    wait: u64,
    ack: bool,
    max_bytes: Option<u64>,
    predecessor: bool,
    include_ignored: bool,
) -> Result<Output, Failure> {
    let call = |request| session.call(request);
    // The predecessor's entries inside the boundary are the latest
    // valid entries of the source: a read of the source keeps only
    // valid entries.
    let earlier = if predecessor {
        let status: api::MigrationStatus = typed(&call(Request::MigrationStatus {
            channel: channel.clone(),
        })?)?;
        match status.predecessor {
            Some(source) => {
                let page: api::HistoryPage = typed(&call(Request::MessageHistory {
                    include_ignored,
                    channel: source.clone(),
                    sub: None,
                    before: None,
                    limit: Some(limit.min(100)),
                })?)?;
                Some((source, page))
            }
            None => None,
        }
    } else {
        None
    };
    let mut value = call(Request::MessageRead {
        include_ignored,
        channel,
        sub,
        after,
        limit: Some(limit),
        wait_ms: wait.saturating_mul(1000),
        ack,
        max_bytes,
    })?;
    let messages: api::Messages = typed(&value)?;
    if let Some((source, page)) = &earlier {
        value["predecessor"] = serde_json::json!({
            "channel": source,
            "items": page.items,
            "older": page.older,
        });
    }
    let mut output = message_page(value, &messages.items);
    if let Some(earlier) = &earlier {
        // The predecessor's entries come first, then a line that
        // marks the certified boundary. Plain output keeps one
        // record per entry of the read channel.
        let mut lines: Vec<String> = earlier.1.items.iter().map(message_line).collect();
        lines.push(format!(
            "----- {} continues here: certified boundary -----",
            earlier.0
        ));
        if !messages.items.is_empty() {
            lines.push(output.text);
        }
        output.text = lines.join("\n");
    }
    Ok(with_omitted(output, messages.omitted))
}

/// `message history`: the daemon's answer `value`.
fn history(value: Value) -> Result<Output, Failure> {
    let page: api::HistoryPage = typed(&value)?;
    Ok(with_omitted(message_page(value, &page.items), page.omitted))
}

/// `message timeline`: the daemon's answer `value`.
fn timeline(value: Value) -> Result<Output, Failure> {
    let timeline: api::TimelinePage = typed(&value)?;
    Ok(with_omitted(
        message_page(value, &timeline.page.items),
        timeline.page.omitted,
    ))
}

/// `message thread`: the daemon's answer `value`, root first.
fn thread(value: Value) -> Result<Output, Failure> {
    let thread: api::ThreadPage = typed(&value)?;
    let items = std::iter::once(thread.root)
        .chain(thread.replies)
        .collect::<Vec<_>>();
    Ok(with_omitted(message_page(value, &items), thread.omitted))
}

/// `message watch`: the daemon's answer `value`.
fn watch(value: Value) -> Result<Output, Failure> {
    let watch: api::ThreadWatch = typed(&value)?;
    let state = if watch.watched {
        "Watching"
    } else {
        "Not watching"
    };
    let text = format!("{state} thread {}", watch.root);
    Ok(Output::single(
        value,
        format!("{}\t{}", watch.root, watch.watched),
        text,
    ))
}

/// `message retract`: the daemon's answer `value`.
fn retract(value: Value) -> Result<Output, Failure> {
    let retracted: api::Retracted = typed(&value)?;
    let mut text = format!("Retracted with {}", retracted.id);
    if let Some(notice) = &retracted.notice {
        match &notice.sent {
            Some(sent) => {
                text.push_str(&format!("; told {} with {sent}", short(&notice.recipient)));
            }
            None => text.push_str(&format!(
                "; the notice to {} waits until their direct channel opens",
                short(&notice.recipient)
            )),
        }
    }
    let plain = format!(
        "{}\t{}\t{}",
        retracted.id,
        api::name(&retracted.kind),
        retracted
            .notice
            .as_ref()
            .and_then(|notice| notice.sent.clone())
            .unwrap_or_else(|| "-".to_owned())
    );
    Ok(Output::single(value, plain, text))
}

/// `message revisions`: the daemon's answer `value`.
fn revisions(value: Value) -> Result<Output, Failure> {
    let revisions: api::Revisions = typed(&value)?;
    Ok(Output::listing(
        value,
        &revisions.items,
        |revision| {
            vec![
                revision.id.clone(),
                revision.timestamp_ms.to_string(),
                field(&revision.text),
            ]
        },
        |revision| {
            format!(
                "{}  {}  {}",
                utc(revision.timestamp_ms),
                revision.id,
                printable(&revision.text)
            )
        },
        None,
    ))
}

/// `message search`: the daemon's answer `value`.
fn search(value: Value) -> Result<Output, Failure> {
    let found: api::SearchResults = typed(&value)?;
    Ok(with_omitted(
        Output::listing(
            value,
            &found.items,
            |hit| {
                vec![
                    hit.channel.clone(),
                    hit.sub.clone().unwrap_or_default(),
                    hit.message.clone(),
                    field(&hit.preview),
                ]
            },
            |hit| {
                format!(
                    "{}  {}  {}{}",
                    hit.channel,
                    hit.message,
                    ignored_marker(hit.ignored),
                    label(&hit.preview)
                )
            },
            None,
        ),
        found.omitted,
    ))
}

/// `message context`: the daemon's answer `value`.
fn context(value: Value) -> Result<Output, Failure> {
    let page: api::MessageContext = typed(&value)?;
    Ok(with_omitted(
        message_page(value, &page.page.items),
        page.page.omitted,
    ))
}

/// `message at`: the daemon's answer `value`.
fn at(value: Value) -> Result<Output, Failure> {
    let result: api::MessageAt = typed(&value)?;
    let plain = records(result.anchor.iter().map(|anchor| {
        vec![
            anchor.message.clone(),
            anchor.position.to_string(),
            anchor.timestamp_ms.to_string(),
        ]
    }));
    let text = result.anchor.map_or_else(
        || "The stream has no readable entries".to_owned(),
        |anchor| {
            format!(
                "{}  {}  {}",
                anchor.message,
                anchor.position,
                utc(anchor.timestamp_ms)
            )
        },
    );
    Ok(Output { plain, text, value })
}

/// `message wait`: the daemon's answer `value`.
fn wait(value: Value) -> Result<Output, Failure> {
    let items: Vec<api::Addressed> = list(&value, "items")?;
    let reminders: Vec<api::LaterItem> = if value.get("reminders").is_some() {
        list(&value, "reminders")?
    } else {
        Vec::new()
    };
    let lines: Vec<String> = items
        .iter()
        .map(|item| format!("{}  {}", item.channel, message_line(&item.message)))
        .chain(reminders.iter().map(later_line))
        .collect();
    Ok(Output {
        plain: records(items.iter().map(|item| {
            let mut row = vec![item.channel.clone(), api::name(&item.channel_kind)];
            row.extend(message_fields(&item.message));
            row
        })),
        text: lines.join("\n"),
        value,
    })
}

fn inbox(value: Value) -> Result<Output, Failure> {
    let inbox: api::Inbox = typed(&value)?;
    let plain = records(inbox.items.iter().map(|item| {
        let (sub, message) = item
            .origin
            .as_ref()
            .map_or((item.sub.as_deref().unwrap_or_default(), ""), |origin| {
                (origin.sub.as_str(), origin.message.as_str())
            });
        vec![
            item.channel.clone(),
            item.message.clone(),
            item.position.to_string(),
            sub.to_owned(),
            message.to_owned(),
        ]
    }));
    let mut lines: Vec<_> = inbox
        .items
        .iter()
        .map(|item| {
            let destination = item.sub.as_ref().map_or_else(
                || item.channel.clone(),
                |sub| format!("{} / {sub}", item.channel),
            );
            format!(
                "{}  {}  position {}",
                destination, item.message, item.position
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push("Inbox is empty".to_owned());
    }
    if inbox.more {
        lines.push("More unread references remain".to_owned());
    }
    lines.push(format!("Revision {}", inbox.revision));
    Ok(Output {
        plain,
        text: lines.join("\n"),
        value,
    })
}

fn inbox_wait(value: Value) -> Result<Output, Failure> {
    let change: api::InboxChange = typed(&value)?;
    let status = if change.changed {
        "changed to"
    } else {
        "unchanged at"
    };
    let plain = format!("{}\t{}", change.revision, change.changed);
    let text = format!("Inbox {status} {}", change.revision);
    Ok(Output::single(value, plain, text))
}

/// `message mentions`: the daemon's answer `value`.
fn mentions(value: Value) -> Result<Output, Failure> {
    let mentions: api::MentionResults = typed(&value)?;
    Ok(Output::listing(
        value,
        &mentions.items,
        |item| {
            vec![
                item.target.channel.clone(),
                item.target.sub.clone().unwrap_or_default(),
                item.notice.clone(),
                item.target.message.clone(),
                field(&item.target.preview),
            ]
        },
        |item| {
            format!(
                "{}  {}  {}  {}",
                item.target.channel,
                item.notice,
                item.target.message,
                label(&item.target.preview)
            )
        },
        None,
    ))
}

/// `message ack`: the daemon's answer `value`.
fn ack(value: Value) -> Result<Output, Failure> {
    let plain = value["cursor"].to_string();
    let text = format!("Read cursor at {}", value["cursor"]);
    Ok(Output::single(value, plain, text))
}

/// `message save`: the daemon's answer `value`.
fn save(value: Value) -> Result<Output, Failure> {
    let state: api::LaterState = typed(&value)?;
    let text = match (state.saved, state.remind_ms) {
        (false, _) => format!("Removed {} from later", state.message),
        (true, None) => format!("Saved {} for later", state.message),
        (true, Some(at)) => {
            format!("Saved {} for later, reminder at {}", state.message, utc(at))
        }
    };
    Ok(Output {
        plain: records([vec![
            state.message.clone(),
            yes(state.saved).to_owned(),
            optional_num(state.remind_ms),
        ]]),
        text,
        value,
    })
}

/// `message later`: the daemon's answer `value`.
fn later(value: Value) -> Result<Output, Failure> {
    let later: api::LaterList = typed(&value)?;
    Ok(Output::listing(
        value,
        &later.items,
        |item| {
            vec![
                item.channel.clone(),
                item.message.clone(),
                item.saved_ms.to_string(),
                optional_num(item.remind_ms),
                yes(item.due).to_owned(),
                item.entry
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), |entry| field(&entry.text)),
            ]
        },
        later_line,
        None,
    ))
}

/// `message unread`: the daemon's answer `value`.
fn unread(value: Value) -> Result<Output, Failure> {
    let sub = value["sub"].as_str();
    let plain = format!("{}\t{}", value["cursor"], sub.unwrap_or("-"));
    let text = match sub {
        Some(sub) => format!("Read cursor of {sub} at {}", value["cursor"]),
        None => format!("Read cursor at {}", value["cursor"]),
    };
    Ok(Output::single(value, plain, text))
}

/// The undisputed successor of `channel`, or `channel` when no certified
/// cutover closed it. A disputed succession is left to the send to refuse.
fn successor_or_self(session: &Session, channel: String) -> Result<String, Failure> {
    let status: api::MigrationStatus = typed(&session.call(Request::MigrationStatus {
        channel: channel.clone(),
    })?)?;
    Ok(status.successor.unwrap_or(channel))
}

fn message_page(value: serde_json::Value, messages: &[api::Message]) -> Output {
    Output::listing(value, messages, message_fields, message_line, None)
}

fn with_omitted(mut output: Output, omitted: usize) -> Output {
    if omitted != 0 {
        if !output.text.is_empty() {
            output.text.push('\n');
        }
        output
            .text
            .push_str(&format!("{omitted} ignored entries omitted"));
    }
    output
}

fn ignored_marker(ignored: bool) -> &'static str {
    if ignored { "[ignored] " } else { "" }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one parameter for each option of the command"
)]
fn follow(
    client: &mut Client,
    channel: String,
    sub: Option<String>,
    mut after: Option<u64>,
    limit: usize,
    ack: bool,
    include_ignored: bool,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let mut out = std::io::stdout().lock();
    loop {
        let messages: api::Messages = client.call_as(&Request::MessageRead {
            include_ignored,
            channel: channel.clone(),
            sub: sub.clone(),
            after,
            limit: Some(limit),
            wait_ms: 30_000,
            ack,
            max_bytes: None,
        })?;
        for message in &messages.items {
            let line = match mode {
                Mode::Json => serde_json::to_string(message).expect("message serializes"),
                Mode::Plain => message_fields(message).join("\t"),
                Mode::Text | Mode::Quiet => message_line(message),
            };
            // A closed pipe ends the stream.
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return Ok(CommandOutput::Streamed(ExitCode::SUCCESS));
            }
        }
        after = Some(messages.next);
    }
}

/// One message saved for later, as text: a due reminder is marked
/// `reminder`, one to come shows its time.
fn later_line(item: &api::LaterItem) -> String {
    let when = match item.remind_ms {
        Some(_) if item.due => "reminder".to_owned(),
        Some(at) => format!("remind {}", utc(at)),
        None => "saved".to_owned(),
    };
    let entry = item
        .entry
        .as_ref()
        .map_or_else(|| format!("{}  (not held)", item.message), message_line);
    format!("{}  {when}  {entry}", item.channel)
}

/// One entry as text: an "(edited)" marker for an edited message, and a
/// placeholder naming the retracting identity for a retracted one.
fn message_line(message: &api::Message) -> String {
    use std::fmt::Write as _;
    if let Some(retraction) = &message.retraction {
        let mut placeholder = format!("[retracted by {}]", short(&retraction.by));
        if let Some(reason) = &retraction.reason {
            let _ = write!(placeholder, " ({}", printable(&reason.code));
            if let Some(text) = &reason.text {
                let _ = write!(placeholder, ": {}", printable(text));
            }
            placeholder.push(')');
        }
        return format!(
            "{:>5}  {}  {}  {placeholder}",
            message.position,
            utc(message.timestamp_ms),
            short(&message.author),
        );
    }
    let marker = if message.addressed { " @you" } else { "" };
    let text = match (message.kind, &message.forwarded) {
        (api::MessageKind::Chat, _) => printable(&message.text),
        (_, Some(original)) => format!(
            "[forward of {} in {}] {}",
            original.message,
            original.channel,
            printable(&message.text)
        ),
        (kind, None) => format!("[{}] {}", api::name(&kind), printable(&message.text)),
    };
    let mut line = format!(
        "{:>5}  {}  {}{marker}  {}{text}",
        message.position,
        utc(message.timestamp_ms),
        short(&message.author),
        ignored_marker(message.ignored),
    );
    if message.edited.is_some() {
        // At the end of the first line, before any continuation.
        let end = line.find('\n').unwrap_or(line.len());
        line.insert_str(end, " (edited)");
    }
    for attachment in &message.attachments {
        let name = attachment.name.as_deref().unwrap_or("attachment");
        let _ = write!(
            line,
            "\n       {} ({} bytes)  {}  {}",
            printable(name),
            attachment.size,
            attachment.blob,
            message.id,
        );
    }
    line
}

fn message_fields(m: &api::Message) -> Vec<String> {
    vec![
        m.position.to_string(),
        m.id.clone(),
        m.author.clone(),
        m.owner.clone(),
        optional(m.author_kind.as_deref()),
        m.timestamp_ms.to_string(),
        api::name(&m.kind),
        m.hops.to_string(),
        yes(m.addressed).to_owned(),
        optional(m.refers_to.as_deref()),
        field(&m.text),
    ]
}
