//! Reading streams and waiting for local API changes.

use std::collections::VecDeque;
use std::time::Duration;

use airc_proto::{ChannelId, MsgId};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::waiting::{self, Wait};
use super::{Core, DEFAULT_LIMIT, Shared, api, message_out, now, page_limit, result, text};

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
        let deadline = waiting::deadline(wait_ms);
        let changes = if wait_ms == 0 {
            self.changed.subscribe()
        } else {
            self.stream_watch(id, sub)
        };
        waiting::until(changes, || {
            let mut core = self.core();
            let from = after.unwrap_or_else(|| core.node.cursor_in(me, id, sub));
            let mut items: Vec<_> = core
                .node
                .read_in(me, id, sub, from, limit.unwrap_or(DEFAULT_LIMIT))
                .map_err(super::node_error)?
                .iter()
                .map(message_out)
                .collect();
            if items.is_empty() && Instant::now() < deadline {
                return Ok(Wait::Until(deadline));
            }
            if let Some(budget) = max_bytes {
                // The first entry is returned whatever its size so that
                // a reader always advances.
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
            let more = !core
                .node
                .read_in(me, id, sub, next, 1)
                .map_err(super::node_error)?
                .is_empty();
            result(api::Messages {
                items,
                cursor,
                next,
                more,
            })
            .map(Wait::Ready)
        })
        .await
    }

    pub(super) fn message_history(
        &self,
        id: &ChannelId,
        sub: Option<&MsgId>,
        before: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let limit = page_limit(limit)?;
        let mut core = self.core();
        let mut items = core
            .node
            .read_before(&self.me, id, sub, before, limit + 1)
            .map_err(super::node_error)?;
        let older = items.len() > limit;
        items.truncate(limit);
        result(api::HistoryPage {
            items: items.iter().rev().map(message_out).collect(),
            cursor: core.node.cursor_in(&self.me, id, sub),
            older,
        })
    }

    pub(super) async fn wait_changes(&self, after: u64, wait_ms: u64) -> Result<Value, api::Error> {
        let deadline = waiting::deadline(wait_ms);
        waiting::until(self.changed.subscribe(), || {
            let generation = *self.changed.borrow();
            if generation != after || Instant::now() >= deadline {
                return result(api::Changes { generation }).map(Wait::Ready);
            }
            Ok(Wait::Until(deadline))
        })
        .await
    }

    pub(super) async fn wait_messages(
        &self,
        wait_ms: u64,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let deadline = waiting::deadline(wait_ms);
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 {
            return Err(api::Error::argument("limit"));
        }
        let changes = if wait_ms == 0 {
            self.changed.subscribe()
        } else {
            self.address_watch()
        };
        waiting::until(changes, || {
            let mut core = self.core();
            let items = self.addressed(&mut core, limit, false)?;
            let at = now();
            let instant = Instant::now();
            let reminders = self.due_reminders(&mut core, at)?;
            let after = |due_ms: u64| {
                let delay = Duration::from_millis(due_ms.saturating_sub(at));
                instant + delay.min(deadline.saturating_duration_since(instant))
            };
            // A sub-identity is told once, when it asks, that
            // little of its lifetime is left.
            let mut wake = match self.expiring(&mut core) {
                Ok(Some(sub)) => {
                    let mut out = json!({ "items": items, "expiring": sub });
                    if !reminders.is_empty() {
                        out["reminders"] = json!(reminders);
                    }
                    return Ok(Wait::Ready(out));
                }
                Ok(None) => deadline,
                Err(due_ms) => deadline.min(after(due_ms)),
            };
            if let Some(due_ms) = self.next_reminder(&core, at)? {
                wake = wake.min(after(due_ms));
            }
            if !reminders.is_empty() {
                return Ok(Wait::Ready(
                    json!({ "items": items, "reminders": reminders }),
                ));
            }
            if !items.is_empty() || Instant::now() >= deadline {
                return Ok(Wait::Ready(json!({ "items": items })));
            }
            Ok(Wait::Until(wake))
        })
        .await
    }

    /// Unread entries that address this identity, at most `limit`, taken
    /// from the channels in turn so that one busy channel does not hide
    /// the others.
    ///
    /// Each query visits indexed matches after the current cursor. A
    /// channel contributes at most `limit` results before interleaving.
    pub(super) fn addressed(
        &self,
        core: &mut Core,
        limit: usize,
        mentions_only: bool,
    ) -> Result<Vec<api::Addressed>, api::Error> {
        const CHUNK: usize = 256;
        let channels = self.scoped_channels(core)?;
        let mut matches = Vec::new();
        for id in &channels {
            if mentions_only && id.is_direct() {
                continue;
            }
            let channel = text::channel(id);
            let mut after = core.node.cursor(&self.me, id);
            let mut found = VecDeque::new();
            while found.len() < limit {
                let batch = (limit - found.len()).min(CHUNK);
                let Ok(items) = core.node.read_addressed(&self.me, id, after, batch) else {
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
                    found.push_back(api::Addressed {
                        channel: channel.clone(),
                        channel_kind: if id.is_direct() { "direct" } else { "group" }.to_owned(),
                        message: message_out(item),
                    });
                }
                if items.len() < batch {
                    break;
                }
            }
            if !found.is_empty() {
                matches.push(found);
            }
        }
        let mut out = Vec::new();
        while out.len() < limit && !matches.is_empty() {
            for found in &mut matches {
                if out.len() == limit {
                    break;
                }
                if let Some(item) = found.pop_front() {
                    out.push(item);
                }
            }
            matches.retain(|found| !found.is_empty());
        }
        Ok(out)
    }
}
