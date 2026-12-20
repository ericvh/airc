//! Read cursors: moving them forward, back, and saving them.

use airc_proto::{ChannelId, MsgId};
use serde_json::{Value, json};

use super::{Core, Shared, api, text};

impl Shared {
    pub(super) fn ack(
        &self,
        core: &mut Core,
        id: &ChannelId,
        sub: Option<&MsgId>,
        position: u64,
    ) -> Result<u64, api::Error> {
        let before = core.node.cursor_in(&self.me, id, sub);
        core.node.ack_in(&self.me, id, sub, position);
        let cursor = core.node.cursor_in(&self.me, id, sub);
        self.save_cursor(core, id, sub, cursor)?;
        if cursor != before {
            self.recheck_arrivals(core);
            self.publish_inboxes([self.me.clone()]);
        }
        Ok(cursor)
    }

    /// Saves the read cursor of one stream. A main stream's cursor also
    /// forgets the mentions it has passed, which it now covers.
    fn save_cursor(
        &self,
        core: &mut Core,
        id: &ChannelId,
        sub: Option<&MsgId>,
        cursor: u64,
    ) -> Result<(), api::Error> {
        let channel = text::channel(id);
        let acting = self.sub_token();
        core.update_saved(&self.paths, |saved| {
            let reads = saved.reads_mut(acting.as_deref());
            if let Some(sub) = sub {
                reads
                    .sub_cursors
                    .entry(channel)
                    .or_default()
                    .insert(text::message(sub), cursor);
            } else {
                if let Some(seen) = reads.mention_reads.get_mut(&channel) {
                    seen.retain(|_, position| *position > cursor);
                    if seen.is_empty() {
                        reads.mention_reads.remove(&channel);
                    }
                }
                reads.cursors.insert(channel, cursor);
            }
        })?;
        Ok(())
    }

    /// Moves the read cursor back to just before `target`, in the stream
    /// that holds it, and saves it.
    pub(super) fn unread(&self, id: &ChannelId, target: &MsgId) -> Result<Value, api::Error> {
        let mut core = self.core();
        let Some((sub, cursor)) = core
            .node
            .mark_unread(&self.me, id, target)
            .map_err(super::node_error)?
        else {
            return Err(api::Error::new(
                api::code::NOT_FOUND,
                "message is unavailable in local history",
            ));
        };
        self.save_cursor(&mut core, id, sub.as_ref(), cursor)?;
        self.publish_streams([self.stream_key(id, sub.as_ref())]);
        self.publish_addresses([self.me.clone()]);
        Ok(match sub {
            Some(sub) => json!({ "cursor": cursor, "sub": text::message(&sub) }),
            None => json!({ "cursor": cursor }),
        })
    }
}
