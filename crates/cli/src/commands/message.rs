//! Conversation commands and streamed reads.

use std::io::Write;
use std::process::ExitCode;

use airc_api::api::{self, Request};
use airc_api::client::Client;

use super::Session;
use super::batch::{self, BatchCommand};
use crate::args::{Batch, MessageCommand};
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
        } => {
            let channel = if follow_successor {
                successor_or_self(session, channel)?
            } else {
                channel
            };
            let value = call(Request::MessageSend {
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
            Ok(Output {
                plain: Some(entry.id),
                text,
                value,
            })
        }
        MessageCommand::Pending { channel } => {
            let value = call(Request::MessagePending { channel })?;
            let items: Vec<api::Message> = list(&value, "items")?;
            Ok(Output::listing(
                value,
                &items,
                message_fields,
                message_line,
                Some("No messages wait to be resent"),
            ))
        }
        MessageCommand::Resend { channel, message } => {
            let value = call(Request::MessageResend { channel, message })?;
            let entry: api::Written = typed(&value)?;
            Ok(Output {
                plain: Some(entry.id.clone()),
                text: format!("Resent as {} in {}", entry.id, entry.channel),
                value,
            })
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
        } => {
            let value = call(Request::MessageDm {
                contact,
                text: text_argument(text)?,
                idem: idem.idem,
            })?;
            let entry: api::Written = typed(&value)?;
            Ok(Output {
                plain: None,
                text: format!("Sent {} in {}", entry.id, entry.channel),
                value,
            })
        }
        MessageCommand::Fetch {
            channel,
            message,
            wait,
        } => {
            let value = call(Request::MessageFetch {
                channel,
                message,
                wait_ms: Some(wait.saturating_mul(1000)),
            })?;
            let item: api::Message = typed(&value)?;
            Ok(Output {
                plain: records([message_fields(&item)]),
                text: message_line(&item),
                value,
            })
        }
        MessageCommand::Read {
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
                mode,
            );
        }
        MessageCommand::Read {
            channel,
            sub,
            after,
            limit,
            wait,
            ack,
            follow: false,
            max_bytes,
            predecessor,
        } => {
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
            let mut output = changed_page(value, &messages.items, &messages.changes);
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
            Ok(output)
        }
        MessageCommand::History {
            channel,
            sub,
            before,
            limit,
        } => {
            let value = call(Request::MessageHistory {
                channel,
                sub,
                before,
                limit: Some(limit),
            })?;
            let page: api::HistoryPage = typed(&value)?;
            Ok(message_page(value, &page.items))
        }
        MessageCommand::Timeline {
            channel,
            sub,
            before,
            after,
            limit,
        } => {
            let value = call(Request::MessageTimeline {
                channel,
                sub,
                before,
                after,
                limit: Some(limit),
            })?;
            let timeline: api::TimelinePage = typed(&value)?;
            Ok(changed_page(value, &timeline.page.items, &timeline.changes))
        }
        MessageCommand::Thread {
            channel,
            message,
            before,
            after,
            limit,
        } => {
            let value = call(Request::MessageThread {
                channel,
                message,
                before,
                after,
                limit: Some(limit),
            })?;
            let thread: api::ThreadPage = typed(&value)?;
            let items = std::iter::once(thread.root)
                .chain(thread.replies)
                .collect::<Vec<_>>();
            Ok(changed_page(value, &items, &thread.changes))
        }
        MessageCommand::Watch {
            channel,
            message,
            off,
            default,
        } => {
            let value = call(Request::MessageWatch {
                channel,
                message,
                watch: (!default).then_some(!off),
            })?;
            let watch: api::ThreadWatch = typed(&value)?;
            let state = if watch.watched {
                "Watching"
            } else {
                "Not watching"
            };
            Ok(Output {
                plain: Some(format!("{}\t{}", watch.root, watch.watched)),
                text: format!("{state} thread {}", watch.root),
                value,
            })
        }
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
        } => {
            let value = call(Request::MessageRetract {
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
            })?;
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
            Ok(Output {
                plain: Some(format!(
                    "{}\t{}\t{}",
                    retracted.id,
                    api::name(&retracted.kind),
                    retracted
                        .notice
                        .as_ref()
                        .and_then(|notice| notice.sent.clone())
                        .unwrap_or_else(|| "-".to_owned())
                )),
                text,
                value,
            })
        }
        MessageCommand::Revisions { channel, message } => {
            let value = call(Request::MessageRevisions { channel, message })?;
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
        MessageCommand::Search { query, limit } => {
            let value = call(Request::MessageSearch {
                query,
                limit: Some(limit),
            })?;
            let found: api::SearchResults = typed(&value)?;
            Ok(Output::listing(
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
                |hit| format!("{}  {}  {}", hit.channel, hit.message, label(&hit.preview)),
                None,
            ))
        }
        MessageCommand::Context {
            channel,
            message,
            radius,
        } => {
            let value = call(Request::MessageContext {
                channel,
                message,
                radius: Some(radius),
            })?;
            let page: api::MessageContext = typed(&value)?;
            Ok(message_page(value, &page.page.items))
        }
        MessageCommand::At {
            channel,
            sub,
            at_ms,
        } => {
            let value = call(Request::MessageAt {
                channel,
                sub,
                at_ms,
            })?;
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
        MessageCommand::Wait { timeout, limit } => {
            let value = call(Request::MessageWait {
                wait_ms: timeout.saturating_mul(1000),
                limit: Some(limit),
            })?;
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
        MessageCommand::Mentions { limit } => {
            let value = call(Request::MessageMentions { limit: Some(limit) })?;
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
        MessageCommand::MentionRead { channel, notice } => {
            let value = call(Request::MessageMentionRead { channel, notice })?;
            Ok(Output {
                plain: None,
                text: "Mention marked read".to_owned(),
                value,
            })
        }
        MessageCommand::Ack {
            channel,
            sub,
            position,
        } => {
            let value = call(Request::MessageAck {
                channel,
                sub,
                position,
            })?;
            Ok(Output {
                plain: Some(value["cursor"].to_string()),
                text: format!("Read cursor at {}", value["cursor"]),
                value,
            })
        }
        MessageCommand::Save {
            channel,
            message,
            remind_in,
            remove,
        } => {
            let remind_ms =
                remind_in.map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000)));
            let value = call(Request::MessageSave {
                channel,
                message,
                remind_ms,
                remove,
            })?;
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
        MessageCommand::Later { limit } => {
            let value = call(Request::MessageLater { limit: Some(limit) })?;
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
        MessageCommand::Unread { channel, message } => {
            let value = call(Request::MessageUnread { channel, message })?;
            let sub = value["sub"].as_str();
            Ok(Output {
                plain: Some(format!("{}\t{}", value["cursor"], sub.unwrap_or("-"))),
                text: match sub {
                    Some(sub) => format!("Read cursor of {sub} at {}", value["cursor"]),
                    None => format!("Read cursor at {}", value["cursor"]),
                },
                value,
            })
        }
    }?;
    Ok(CommandOutput::Buffered(output))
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

/// A page whose text marks edited messages and shows a placeholder for a
/// retracted one.
fn changed_page(
    value: serde_json::Value,
    messages: &[api::Message],
    changes: &[api::MessageChange],
) -> Output {
    Output::listing(
        value,
        messages,
        message_fields,
        |message| changed_line(message, changes.iter().find(|c| c.message == message.id)),
        None,
    )
}

/// [`message_line`], with an "(edited)" marker for an edited message and a
/// placeholder naming the retracting identity for a retracted one.
fn changed_line(message: &api::Message, change: Option<&api::MessageChange>) -> String {
    let Some(change) = change else {
        return message_line(message);
    };
    if let Some(retraction) = &change.retraction {
        let mut placeholder = format!("[retracted by {}]", short(&retraction.by));
        if let Some(reason) = &retraction.reason {
            placeholder.push_str(&format!(" ({}", printable(&reason.code)));
            if let Some(text) = &reason.text {
                placeholder.push_str(&format!(": {}", printable(text)));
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
    let mut line = message_line(message);
    if change.edited.is_some() {
        let end = line.find('\n').unwrap_or(line.len());
        line.insert_str(end, " (edited)");
    }
    line
}

fn follow(
    client: &mut Client,
    channel: String,
    sub: Option<String>,
    mut after: Option<u64>,
    limit: usize,
    ack: bool,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let mut out = std::io::stdout().lock();
    loop {
        let messages: api::Messages = client.call_as(&Request::MessageRead {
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
        if let Some(last) = messages.items.last() {
            after = Some(last.position);
        } else if after.is_none() {
            after = Some(messages.cursor);
        }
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

fn message_line(message: &api::Message) -> String {
    use std::fmt::Write as _;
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
        "{:>5}  {}  {}{marker}  {text}",
        message.position,
        utc(message.timestamp_ms),
        short(&message.author),
    );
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
