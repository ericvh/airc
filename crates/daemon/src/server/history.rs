//! Explicit message lookups that leave local retention and cursors intact.

use std::sync::Arc;
use std::time::Duration;

use airc_proto::{ChannelId, MsgId};
use serde_json::Value;
use tokio::time::Instant;

use super::{MAX_WAIT, Shared, api, message_out, now, result};

impl Shared {
    pub(super) fn message_context(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        radius: Option<usize>,
    ) -> Result<api::MessageContext, api::Error> {
        let radius = radius.unwrap_or(20);
        if radius > 49 {
            return Err(api::Error::argument("radius"));
        }
        let mut core = self.core();
        let node = &mut core.node;
        let Some((sub, position)) = node
            .message_position(&self.me, channel, target)
            .map_err(super::node_error)?
        else {
            return Err(api::Error::new(
                "not_found",
                "message is unavailable in local history",
            ));
        };
        let stream = sub.as_ref();
        let mut before = node
            .read_before(&self.me, channel, stream, Some(position), radius + 1)
            .map_err(super::node_error)?;
        let older = before.len() > radius;
        before.truncate(radius);
        let mut after = node
            .read_in(&self.me, channel, stream, position - 1, radius + 2)
            .map_err(super::node_error)?;
        let newer = after.len() > radius + 1;
        after.truncate(radius + 1);
        let activity = self.activity(node, channel, stream, before.iter().chain(&after))?;
        Ok(api::MessageContext {
            sub: stream.map(super::text::message),
            activity,
            page: api::HistoryPage {
                items: before
                    .iter()
                    .rev()
                    .chain(&after)
                    .map(|item| message_out(node, &self.me, item))
                    .collect(),
                cursor: node.cursor_in(&self.me, channel, stream),
                older,
            },
            newer,
        })
    }

    pub(super) async fn fetch_history(
        self: &Arc<Self>,
        channel: &ChannelId,
        message: &MsgId,
        wait_ms: u64,
    ) -> Result<Value, api::Error> {
        let deadline = Instant::now() + Duration::from_millis(wait_ms).min(MAX_WAIT);
        loop {
            {
                let mut core = self.core();
                let now = now();
                if let Some(item) = core
                    .node
                    .history_entry(&self.me, channel, message, now)
                    .map_err(super::node_error)?
                {
                    return result(message_out(&mut core.node, &self.me, &item));
                }
                if Instant::now() >= deadline {
                    core.node.cancel_history(channel, message);
                    return Err(api::Error::retryable(
                        "not_found",
                        "no reachable peer returned a readable entry",
                    ));
                }
                for peer in self.peers(&core) {
                    // An explicit helper fetch only requests its own channel.
                    if self.me == self.main {
                        core.node.sync(&peer, now).map_err(super::node_error)?;
                    }
                    core.node
                        .fetch_history(&peer, channel, message, now)
                        .map_err(super::node_error)?;
                }
            }
            if !self.flush() {
                return Err(super::journal_failed());
            }
            tokio::time::sleep_until((Instant::now() + Duration::from_millis(400)).min(deadline))
                .await;
        }
    }
}
