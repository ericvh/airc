//! Reading streams and waiting for local API changes.

use std::collections::VecDeque;
use std::time::Duration;

use airc_proto::{ChannelId, MsgId};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::ignores::ChannelIgnores;
use super::waiting::{self, Wait};
use super::{Answer, Core, DEFAULT_LIMIT, Shared, api, encoded, now, page_limit, result, text};

pub(super) struct ReadOptions {
    pub(super) after: Option<u64>,
    pub(super) limit: Option<usize>,
    pub(super) wait_ms: u64,
    pub(super) ack: bool,
    pub(super) max_bytes: Option<u64>,
    pub(super) include_ignored: bool,
}

impl Shared {
    pub(super) async fn read_messages(
        &self,
        id: &ChannelId,
        sub: Option<&MsgId>,
        options: ReadOptions,
    ) -> Result<Answer, api::Error> {
        let ReadOptions {
            after,
            limit,
            wait_ms,
            ack,
            max_bytes,
            include_ignored,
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
            let ignores = self.channel_ignores(&core, id);
            let from = after.unwrap_or_else(|| core.node.cursor_in(me, id, sub));
            let read = core
                .node
                .read_in(me, id, sub, from, limit.unwrap_or(DEFAULT_LIMIT));
            if wait_ms != 0
                && matches!(
                    &read,
                    Err(airc_node::Error::UnknownSubchannel | airc_node::Error::UnknownIdentity)
                )
            {
                // Closure can remove the stream's announcement or the waiting helper.
                core.node
                    .require_lifecycle_writable(id)
                    .map_err(super::node_error)?;
            }
            let read = read.map_err(super::node_error)?;
            let scanned = match read.last() {
                Some(last) => last.position,
                None => core
                    .node
                    .stream_len(me, id, sub)
                    .map_err(super::node_error)?,
            };
            let mut through = scanned;
            let mut items = Vec::new();
            let mut omitted = 0;
            let mut used = 0u64;
            for entry in read {
                let ignored = ignores.hides(&mut core.node, me, &entry);
                if ignored && !include_ignored {
                    omitted += 1;
                    continue;
                }
                let message = self.chat_message_out(&mut core.node, &entry, ignored);
                used = used.saturating_add(message.text.len() as u64);
                // The first visible entry is returned whatever its size.
                if !items.is_empty() && max_bytes.is_some_and(|budget| used > budget) {
                    through = entry.position - 1;
                    break;
                }
                items.push(message);
            }
            let revised = core
                .node
                .revised_in(me, id, sub, from, through)
                .map_err(super::node_error)?;
            // A returned entry carries its own revision. A target may be
            // in another stream, so it is matched by its token.
            let changes: Vec<_> = revised
                .iter()
                .filter(|item| include_ignored || !ignores.hides(&mut core.node, me, item))
                .filter_map(super::presentation::revision_out)
                .filter(|change| !items.iter().any(|item| item.id == change.message))
                .collect();
            let more = !core
                .node
                .read_in(me, id, sub, through.max(from), 1)
                .map_err(super::node_error)?
                .is_empty();
            if wait_ms != 0 && items.is_empty() && changes.is_empty() && !more {
                core.node
                    .require_lifecycle_writable(id)
                    .map_err(super::node_error)?;
                if Instant::now() < deadline {
                    return Ok(Wait::Until(deadline));
                }
            }
            let next = if !items.is_empty() || !changes.is_empty() || omitted != 0 {
                through.max(from)
            } else {
                from
            };
            let cursor = if ack && next > from {
                self.ack(&mut core, id, sub, next)?
            } else {
                core.node.cursor_in(me, id, sub)
            };
            encoded(&api::Messages {
                items,
                omitted,
                cursor,
                next,
                more,
                changes,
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
        include_ignored: bool,
    ) -> Result<Answer, api::Error> {
        let limit = page_limit(limit)?;
        let mut core = self.core();
        let mut items = core
            .node
            .read_before(&self.me, id, sub, before, limit + 1)
            .map_err(super::node_error)?;
        let older = items.len() > limit;
        items.truncate(limit);
        let ignores = self.channel_ignores(&core, id);
        let (items, omitted) = self.visible_messages(
            &mut core,
            &ignores,
            items.into_iter().rev(),
            include_ignored,
        );
        encoded(&api::HistoryPage {
            items,
            omitted,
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
        let mut channels = self.scoped_channels(core)?;
        if mentions_only {
            channels.retain(|id| !id.is_direct());
        }
        Ok(
            self.addressed_page(core, &channels, limit, |core, id, channel, item| {
                if mentions_only && !self.unread_mention(core, id, channel, item) {
                    return None;
                }
                Some(api::Addressed {
                    channel: channel.to_owned(),
                    channel_kind: api::ChannelKind::of(id),
                    message: self.message_out(&mut core.node, item),
                })
            }),
        )
    }

    /// Maps the readable, unignored addressed entries of the given channels
    /// without letting a busy channel fill the whole page.
    pub(super) fn addressed_page<T>(
        &self,
        core: &mut Core,
        channels: &[ChannelId],
        limit: usize,
        mut project: impl FnMut(&mut Core, &ChannelId, &str, &airc_node::Item) -> Option<T>,
    ) -> Vec<T> {
        let mut matches = Vec::new();
        for id in channels {
            let ignores = self.channel_ignores(core, id);
            let channel = text::channel(id);
            let mut found = VecDeque::new();
            self.visit_addressed(core, id, None, &ignores, limit, |core, item| {
                let mapped = project(core, id, &channel, item);
                let included = mapped.is_some();
                found.extend(mapped);
                included
            });
            matches.push(found);
        }
        interleave(matches, limit)
    }

    /// Visits indexed, unignored addresses after the selected stream's cursor.
    /// A visitor returning true counts the entry towards its limit.
    pub(super) fn visit_addressed(
        &self,
        core: &mut Core,
        id: &ChannelId,
        sub: Option<&MsgId>,
        ignores: &ChannelIgnores,
        mut remaining: usize,
        mut visit: impl FnMut(&mut Core, &airc_node::Item) -> bool,
    ) {
        const CHUNK: usize = 256;
        let mut after = core.node.cursor_in(&self.me, id, sub);
        while remaining != 0 {
            let batch = remaining.min(CHUNK);
            let Ok(items) = core.node.read_addressed_in(&self.me, id, sub, after, batch) else {
                break;
            };
            let Some(last) = items.last() else {
                break;
            };
            after = last.position;
            for item in &items {
                if item.addressed
                    && !ignores.hides(&mut core.node, &self.me, item)
                    && visit(core, item)
                {
                    remaining -= 1;
                }
            }
            if items.len() < batch {
                break;
            }
        }
    }
}

/// Returns one item from each nonempty queue in turn up to the result limit.
pub(super) fn interleave<T>(matches: Vec<VecDeque<T>>, limit: usize) -> Vec<T> {
    let mut matches: VecDeque<_> = matches
        .into_iter()
        .filter(|found| !found.is_empty())
        .collect();
    let mut out = Vec::new();
    while out.len() < limit {
        let Some(mut queue) = matches.pop_front() else {
            break;
        };
        out.extend(queue.pop_front());
        if !queue.is_empty() {
            matches.push_back(queue);
        }
    }
    out
}
