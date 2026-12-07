//! Activity list and seen-state commands.

use airc_daemon::api::{self, Request};

use super::Session;
use crate::args::{ActivityArgs, ActivityCommand};
use crate::output::{Failure, Output, failure, field, printable, typed, utc};

pub(super) fn execute(args: ActivityArgs, session: &Session) -> Result<Output, Failure> {
    if let Some(ActivityCommand::Read { event, through }) = args.operation {
        let value = session.call(Request::ActivityRead {
            event,
            through: through.map(|cursor| parse(&cursor)).transpose()?,
        })?;
        let result: api::ActivityRead = typed(&value)?;
        return Ok(Output {
            plain: Some(result.marked.to_string()),
            text: format!("Marked {} seen", result.marked),
            value,
        });
    }
    let value = session.call(Request::ActivityList {
        kind: args.kind.map(Into::into),
        unread_only: args.unread,
        query: args.query,
        before: args.before.map(|cursor| parse(&cursor)).transpose()?,
        limit: args.limit,
    })?;
    let page: api::ActivityPage = typed(&value)?;
    let mut plain = Vec::with_capacity(page.items.len());
    let mut lines = Vec::with_capacity(page.items.len() + 1);
    for row in &page.items {
        let category = category(row.kind);
        let target = &row.target;
        let cursor = encode(&row.cursor);
        let unread = if row.unread { "unread" } else { "seen" };
        plain.push(format!(
            "{}\t{category}\t{}\t{}\t{}\t{}\t{}\t{unread}\t{}",
            field(&cursor),
            field(&target.channel),
            field(target.sub.as_deref().unwrap_or_default()),
            field(&target.message),
            field(&target.author),
            target.timestamp_ms,
            field(&target.preview)
        ));
        lines.push(format!(
            "{}  {category}  {unread}  {}  {}\n  {}",
            utc(target.timestamp_ms),
            printable(&target.channel),
            printable(&target.message),
            printable(&target.preview)
        ));
    }
    if lines.is_empty() {
        lines.push("No activity".to_owned());
    }
    if let Some(next) = &page.next {
        lines.push(format!(
            "Next page with --before {}",
            printable(&encode(next))
        ));
    }
    Ok(Output {
        plain: Some(plain.join("\n")),
        text: lines.join("\n"),
        value,
    })
}

fn encode(cursor: &api::ActivityCursor) -> String {
    format!(
        "{}:{}:{}",
        u8::from(cursor.local),
        cursor.timestamp_ms,
        cursor.event
    )
}

fn parse(cursor: &str) -> Result<api::ActivityCursor, Failure> {
    let mut parts = cursor.splitn(3, ':');
    let invalid = || failure("invalid_argument", "invalid activity cursor");
    let local = match parts.next() {
        Some("1") => true,
        Some("0") => false,
        _ => return Err(invalid()),
    };
    let timestamp_ms = parts
        .next()
        .and_then(|time| time.parse().ok())
        .ok_or_else(invalid)?;
    let event = parts
        .next()
        .filter(|token| airc_daemon::text::parse_message(token).is_some())
        .ok_or_else(invalid)?;
    Ok(api::ActivityCursor {
        local,
        timestamp_ms,
        event: event.to_owned(),
    })
}

fn category(kind: api::ActivityKind) -> &'static str {
    match kind {
        api::ActivityKind::Direct => "direct",
        api::ActivityKind::Mention => "mention",
        api::ActivityKind::Thread => "thread",
        api::ActivityKind::Task => "task",
        api::ActivityKind::Reaction => "reaction",
    }
}
