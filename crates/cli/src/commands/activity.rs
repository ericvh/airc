//! Activity list and seen-state commands.

use airc_api::api::{self, Request};

use super::Session;
use crate::args::{ActivityArgs, ActivityCommand};
use crate::output::{Failure, Output, failure, field, printable, typed, utc};

pub(super) fn execute(args: ActivityArgs, session: &Session) -> Result<Output, Failure> {
    if let Some(ActivityCommand::Read { event, through }) = args.operation {
        let value = session.call(Request::ActivityRead(api::op::ActivityRead {
            event,
            through: through.map(|cursor| parse(&cursor)).transpose()?,
        }))?;
        let result: api::ActivityRead = typed(&value)?;
        return Ok(Output::single(
            value,
            result.marked.to_string(),
            format!("Marked {} seen", result.marked),
        ));
    }
    let value = session.call(Request::ActivityList(api::op::ActivityList {
        include_mutes: args.include_mutes,
        kind: args.kind.map(Into::into),
        unread_only: args.unread,
        query: args.query,
        before: args.before.map(|cursor| parse(&cursor)).transpose()?,
        limit: args.limit,
    }))?;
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
    Ok(Output::single(value, plain.join("\n"), lines.join("\n")))
}

fn encode(cursor: &api::ActivityCursor) -> String {
    cursor.token()
}

fn parse(cursor: &str) -> Result<api::ActivityCursor, Failure> {
    api::ActivityCursor::parse(cursor)
        .ok_or_else(|| failure("invalid_argument", "invalid activity cursor"))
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
