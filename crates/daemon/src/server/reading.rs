//! Reading streams and waiting for local API changes.

use std::collections::BTreeMap;
use std::time::Duration;

use airc_proto::{ChannelId, MsgId};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::{Core, DEFAULT_LIMIT, MAX_WAIT, Shared, api, message_out, now, result, text};

/// Per channel, the last scanned position and entries addressing the identity.
pub(super) type Scan = BTreeMap<ChannelId, (u64, Vec<api::Addressed>)>;

pub(super) struct ReadOptions {
    pub(super) after: Option<u64>,
    pub(super) limit: Option<usize>,
    pub(super) wait_ms: u64,
    pub(super) ack: bool,
    pub(super) max_bytes: Option<u64>,
}

impl Shared {
    pub(super) async fn read_messages(
        &self,
        id: &ChannelId,
        sub: Option<&MsgId>,
        options: ReadOptions,
    ) -> Result<Value, api::Error> {
        let ReadOptions {
            after,
            limit,
            wait_ms,
            ack,
            max_bytes,
        } = options;
        let me = &self.me;
        if limit == Some(0) {
            return Err(api::Error::argument("limit"));
        }
        let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
        let deadline = Instant::now() + wait;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut core = self.core();
                let from = after.unwrap_or_else(|| core.node.cursor_in(me, id, sub));
                let mut items: Vec<_> = core
                    .node
                    .read_in(me, id, sub, from, limit.unwrap_or(DEFAULT_LIMIT))?
                    .iter()
                    .map(message_out)
                    .collect();
                if !items.is_empty() || Instant::now() >= deadline {
                    if let Some(budget) = max_bytes {
                        // The first entry is returned whatever its
                        // size, so that a reader always advances.
                        let mut used = 0u64;
                        let mut keep = 0;
                        for item in &items {
                            used = used.saturating_add(item.text.len() as u64);
                            if keep > 0 && used > budget {
                                break;
                            }
                            keep += 1;
                        }
                        items.truncate(keep);
                    }
                    let next = items.last().map_or(from, |last| last.position);
                    let cursor = match items.last() {
                        Some(last) if ack => self.ack(&mut core, id, sub, last.position)?,
                        _ => core.node.cursor_in(me, id, sub),
                    };
                    let more = !core.node.read_in(me, id, sub, next, 1)?.is_empty();
                    return result(api::Messages {
                        items,
                        cursor,
                        next,
                        more,
                    });
                }
            }
            let _ = tokio::time::timeout_at(deadline, changed).await;
        }
    }

    pub(super) fn message_history(
        &self,
        id: &ChannelId,
        sub: Option<&MsgId>,
        before: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=DEFAULT_LIMIT).contains(&limit) {
            return Err(api::Error::argument("limit"));
        }
        let mut core = self.core();
        let mut items = core
            .node
            .read_before(&self.me, id, sub, before, limit + 1)?;
        let older = items.len() > limit;
        items.truncate(limit);
        result(api::HistoryPage {
            items: items.iter().rev().map(message_out).collect(),
            cursor: core.node.cursor_in(&self.me, id, sub),
            older,
        })
    }

    pub(super) async fn wait_changes(&self, after: u64, wait_ms: u64) -> Result<Value, api::Error> {
        let deadline = Instant::now() + Duration::from_millis(wait_ms).min(MAX_WAIT);
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let generation = self.generation();
            if generation != after || Instant::now() >= deadline {
                return result(api::Changes { generation });
            }
            let _ = tokio::time::timeout_at(deadline, changed).await;
        }
    }

    pub(super) async fn wait_messages(
        &self,
        wait_ms: u64,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
        let deadline = Instant::now() + wait;
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 {
            return Err(api::Error::argument("limit"));
        }
        let mut scan = Scan::new();
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let wake = {
                let mut core = self.core();
                let items = self.addressed(&mut core, limit, &mut scan, false);
                let at = now();
                let reminders = self.due_reminders(&mut core, at);
                let after =
                    |due_ms: u64| Instant::now() + Duration::from_millis(due_ms.saturating_sub(at));
                // A sub-identity is told once, when it asks, that
                // little of its lifetime is left.
                let mut wake = match self.expiring(&mut core) {
                    Ok(Some(sub)) => {
                        let mut out = json!({ "items": items, "expiring": sub });
                        if !reminders.is_empty() {
                            out["reminders"] = json!(reminders);
                        }
                        return Ok(out);
                    }
                    Ok(None) => deadline,
                    Err(due_ms) => deadline.min(after(due_ms)),
                };
                if let Some(due_ms) = self.next_reminder(&core, at) {
                    wake = wake.min(after(due_ms));
                }
                if !reminders.is_empty() {
                    return Ok(json!({ "items": items, "reminders": reminders }));
                }
                if !items.is_empty() || Instant::now() >= deadline {
                    return Ok(json!({ "items": items }));
                }
                wake
            };
            let _ = tokio::time::timeout_at(wake, changed).await;
        }
    }

    /// Unread entries that address this identity, at most `limit`, taken
    /// from the channels in turn so that one busy channel does not hide
    /// the others.
    ///
    /// `scan` carries what earlier calls of one waiting request found, so
    /// that each wake-up reads only what arrived since. At most `limit`
    /// entries are kept per channel; a channel is read no further once it
    /// has that many.
    pub(super) fn addressed(
        &self,
        core: &mut Core,
        limit: usize,
        scan: &mut Scan,
        mentions_only: bool,
    ) -> Vec<api::Addressed> {
        const CHUNK: usize = 256;
        let channels: Vec<ChannelId> = core.node.channels().cloned().collect();
        for id in &channels {
            if mentions_only && id.is_direct() {
                continue;
            }
            let channel = text::channel(id);
            let cursor = core.node.cursor(&self.me, id);
            let (scanned, found) = scan.entry(id.clone()).or_default();
            found.retain(|item| item.message.position > cursor);
            let mut after = cursor.max(*scanned);
            while found.len() < limit {
                let Ok(items) = core.node.read(&self.me, id, after, CHUNK) else {
                    break;
                };
                let Some(last) = items.last() else {
                    break;
                };
                after = last.position;
                for item in items.iter().filter(|item| item.addressed) {
                    if mentions_only && !self.unread_mention(core, id, &channel, item) {
                        continue;
                    }
                    if found.len() == limit {
                        after = item.position - 1;
                        break;
                    }
                    found.push(api::Addressed {
                        channel: channel.clone(),
                        channel_kind: if id.is_direct() { "direct" } else { "group" }.to_owned(),
                        message: message_out(item),
                    });
                }
                if items.len() < CHUNK {
                    break;
                }
            }
            *scanned = after;
        }
        let mut out = Vec::new();
        let mut round = 0;
        while out.len() < limit {
            let before = out.len();
            for (_, found) in scan.values() {
                if let Some(item) = found.get(round)
                    && out.len() < limit
                {
                    out.push(item.clone());
                }
            }
            if out.len() == before {
                break;
            }
            round += 1;
        }
        out
    }
}
