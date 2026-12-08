//! The local API for conversation, read cursors, and message history.

use std::sync::Arc;

use airc_proto::{Body, Content};
use serde_json::{Value, json};

use super::reading::ReadOptions;
use super::{
    Request, Shared, api, channel, contact, content, idem, message, now, optional_message, result,
};

impl Shared {
    pub(super) async fn handle_message(
        self: &Arc<Self>,
        request: Request,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::MessageSend {
                channel,
                sub,
                text: body,
                mentions,
                reply_to,
                idem,
            } => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                let sub = optional_message(sub.as_deref())?;
                let content = content(body, &mentions)?;
                let reply_to = optional_message(reply_to.as_deref())?;
                let body = Body::Chat { content, reply_to };
                Ok(node.author_in(me, id, sub.as_ref(), body, Some(key), at)?)
            }),
            Request::MessageForward {
                channel,
                sub,
                from,
                message: original,
                text: body,
                mentions,
                idem,
            } => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                let sub = optional_message(sub.as_deref())?;
                let forward = airc_node::ForwardMessage {
                    source: &super::channel(&from)?,
                    message: message(&original)?,
                    comment: content(body, &mentions)?,
                };
                Ok(node.forward(me, id, sub.as_ref(), forward, key, at)?)
            }),
            Request::MessageDm {
                contact: to,
                text: body,
                idem: key,
            } => {
                let to = contact(&to)?;
                let key = idem(key.as_deref())?;
                let (id, written) = self.core().node.dm(
                    me,
                    &to.identity,
                    Some(&to.kem),
                    Content::text(body),
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageFetch {
                channel: token,
                message: target,
                wait_ms,
            } => {
                self.fetch_history(
                    &channel(&token)?,
                    &message(&target)?,
                    wait_ms.unwrap_or(api::DEFAULT_FETCH_WAIT_MS),
                )
                .await
            }
            Request::MessageRead {
                channel: token,
                sub,
                after,
                limit,
                wait_ms,
                ack,
                max_bytes,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                let options = ReadOptions {
                    after,
                    limit,
                    wait_ms,
                    ack,
                    max_bytes,
                };
                self.read_messages(&id, sub.as_ref(), options).await
            }
            Request::MessageHistory {
                channel: token,
                sub,
                before,
                limit,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                self.message_history(&id, sub.as_ref(), before, limit)
            }
            Request::MessageTimeline {
                channel: token,
                sub,
                before,
                after,
                limit,
            } => {
                let sub = optional_message(sub.as_deref())?;
                self.timeline(&channel(&token)?, sub.as_ref(), before, after, limit)
            }
            Request::MessageThread {
                channel: token,
                message: target,
                before,
                after,
                limit,
            } => self.thread(&channel(&token)?, &message(&target)?, before, after, limit),
            Request::MessageWatch {
                channel: token,
                message: target,
                watch,
            } => self.watch(&channel(&token)?, &message(&target)?, watch),
            Request::MessageSave {
                channel: token,
                message: target,
                remind_ms,
                remove,
            } => self.save_for_later(&channel(&token)?, &message(&target)?, remind_ms, remove),
            Request::MessageLater { limit } => self.later(limit),
            Request::MessageReact {
                channel,
                message: target,
                emoji,
                active,
                idem,
            } => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                let update = airc_node::ReactionUpdate {
                    target: message(&target)?,
                    emoji,
                    active,
                };
                Ok(node.react(me, id, update, key, at)?)
            }),
            Request::MessageSearch { query, limit } => self.search_messages(&query, limit).await,
            Request::MessageAt {
                channel: token,
                sub,
                at_ms,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                let anchor = self
                    .core()
                    .node
                    .anchor_at(me, &id, sub.as_ref(), at_ms)?
                    .map(|item| api::MessageAnchor {
                        message: crate::text::message(&item.id),
                        position: item.position,
                        timestamp_ms: item.envelope.timestamp_ms,
                    });
                result(api::MessageAt { anchor })
            }
            Request::MessageContext {
                channel: token,
                message: target,
                radius,
            } => result(self.message_context(&channel(&token)?, &message(&target)?, radius)?),
            Request::MessageMentions { limit } => self.mentions(limit),
            Request::MessageMentionRead { channel, notice } => self.mention_read(&channel, &notice),
            Request::MessageWait { wait_ms, limit } => self.wait_messages(wait_ms, limit).await,
            Request::MessageAck {
                channel: token,
                sub,
                position,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                let mut core = self.core();
                core.node.members(&id)?;
                if let Some(sub) = &sub {
                    core.node.subchannel(me, &id, sub)?;
                }
                let cursor = self.ack(&mut core, &id, sub.as_ref(), position)?;
                Ok(json!({ "cursor": cursor }))
            }
            Request::MessageUnread {
                channel: token,
                message: target,
            } => self.unread(&channel(&token)?, &message(&target)?),
            _ => unreachable!("request belongs to the message dispatcher"),
        }
    }
}
