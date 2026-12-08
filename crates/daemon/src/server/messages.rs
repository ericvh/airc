//! The local API for conversation, read cursors, and message history.

use std::sync::Arc;

use airc_proto::{Body, Content};
use serde_json::{Value, json};

use super::reading::ReadOptions;
use super::{Request, Shared, api, channel, contact, content, idem, message, now, result};

impl Shared {
    pub(super) async fn handle_message(
        self: &Arc<Self>,
        request: Request,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::MessageSend {
                channel: token,
                sub,
                text: body,
                mentions,
                reply_to,
                idem: key,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let content = content(body, &mentions)?;
                let reply_to = reply_to.as_deref().map(message).transpose()?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.author_in(
                    me,
                    &id,
                    sub.as_ref(),
                    Body::Chat { content, reply_to },
                    Some(key),
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageForward {
                channel: token,
                sub,
                from,
                message: original,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let source = channel(&from)?;
                let original = message(&original)?;
                let content = content(body, &mentions)?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.forward(
                    me,
                    &id,
                    sub.as_ref(),
                    airc_node::ForwardMessage {
                        source: &source,
                        message: original,
                        comment: content,
                    },
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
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
                let sub = sub.as_deref().map(message).transpose()?;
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
                let sub = sub.as_deref().map(message).transpose()?;
                self.message_history(&id, sub.as_ref(), before, limit)
            }
            Request::MessageTimeline {
                channel: token,
                sub,
                before,
                after,
                limit,
            } => {
                let sub = sub.as_deref().map(message).transpose()?;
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
                channel: token,
                message: target,
                emoji,
                active,
                idem: key,
            } => {
                let id = channel(&token)?;
                let target = message(&target)?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.react(
                    me,
                    &id,
                    airc_node::ReactionUpdate {
                        target,
                        emoji,
                        active,
                    },
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::MessageSearch { query, limit } => self.search_messages(&query, limit).await,
            Request::MessageAt {
                channel: token,
                sub,
                at_ms,
            } => {
                let id = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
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
                let sub = sub.as_deref().map(message).transpose()?;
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
