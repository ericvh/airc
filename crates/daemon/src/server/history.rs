//! Explicit message lookups that leave local retention and cursors intact.

use std::sync::Arc;
use std::time::Duration;

use airc_proto::{ChannelId, MsgId};
use serde_json::Value;
use tokio::time::Instant;

use super::{MAX_WAIT, Shared, api, message_out, now, result};

impl Shared {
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
                if let Some(item) = core.node.history_entry(&self.me, channel, message, now)? {
                    return result(message_out(&item));
                }
                if Instant::now() >= deadline {
                    core.node.cancel_history(channel, message);
                    return Err(api::Error {
                        code: "not_found".into(),
                        message: "no reachable peer returned a readable entry".into(),
                        retryable: true,
                    });
                }
                for peer in self.peers(&core) {
                    core.node.sync(&peer, now)?;
                    core.node.fetch_history(&peer, channel, message, now)?;
                }
            }
            if !self.flush() {
                return Err(api::Error::new("internal", "journal is unavailable"));
            }
            tokio::time::sleep_until((Instant::now() + Duration::from_millis(400)).min(deadline))
                .await;
        }
    }
}
