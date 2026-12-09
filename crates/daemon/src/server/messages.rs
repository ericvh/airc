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
        match request {
            Request::MessageSend {
                channel,
                sub,
                text,
                mentions,
                reply_to,
                idem,
            } => self.message_send(
                &channel,
                sub.as_deref(),
                text,
                &mentions,
                reply_to.as_deref(),
                idem.as_deref(),
            ),
            Request::MessagePending { channel: token } => {
                let id = channel(&token)?;
                let items: Vec<_> = self
                    .core()
                    .node
                    .pending_resends(&self.me, &id)
                    .map_err(super::node_error)?
                    .iter()
                    .map(super::message_out)
                    .collect();
                Ok(json!({ "items": items }))
            }
            Request::MessageResend {
                channel: token,
                message: target,
            } => {
                let id = channel(&token)?;
                let (successor, written) = self
                    .core()
                    .node
                    .resend(&self.me, &id, &message(&target)?, now())
                    .map_err(super::node_error)?;
                Self::written(&written, &successor)
            }
            request @ Request::MessageForward { .. } => self.message_forward(request),
            Request::MessageDm {
                contact,
                text,
                idem,
            } => self.message_dm(&contact, text, idem.as_deref()),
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
                message,
                emoji,
                active,
                idem,
            } => self.message_react(&channel, &message, emoji, active, idem.as_deref()),
            Request::MessageSearch { query, limit } => self.search_messages(&query, limit).await,
            Request::MessageAt {
                channel,
                sub,
                at_ms,
            } => self.message_at(&channel, sub.as_deref(), at_ms),
            Request::MessageContext {
                channel: token,
                message: target,
                radius,
            } => result(self.message_context(&channel(&token)?, &message(&target)?, radius)?),
            Request::MessageMentions { limit } => self.mentions(limit),
            Request::MessageMentionRead { channel, notice } => self.mention_read(&channel, &notice),
            Request::MessageWait { wait_ms, limit } => self.wait_messages(wait_ms, limit).await,
            Request::MessageAck {
                channel,
                sub,
                position,
            } => self.message_ack(&channel, sub.as_deref(), position),
            Request::MessageUnread {
                channel: token,
                message: target,
            } => self.unread(&channel(&token)?, &message(&target)?),
            _ => unreachable!("request belongs to the message dispatcher"),
        }
    }

    fn message_send(
        &self,
        channel: &str,
        sub: Option<&str>,
        body: String,
        mentions: &[String],
        reply_to: Option<&str>,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let sub = optional_message(sub)?;
            let content = content(body, mentions)?;
            let reply_to = optional_message(reply_to)?;
            let body = Body::Chat { content, reply_to };
            node.author_in(me, id, sub.as_ref(), body, Some(key), at)
                .map_err(super::node_error)
        })
    }

    fn message_forward(&self, request: Request) -> Result<Value, api::Error> {
        let Request::MessageForward {
            channel,
            sub,
            from,
            message: original,
            text: body,
            mentions,
            idem,
        } = request
        else {
            unreachable!("a forward request");
        };
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let sub = optional_message(sub.as_deref())?;
            let forward = airc_node::ForwardMessage {
                source: &super::channel(&from)?,
                message: message(&original)?,
                comment: content(body, &mentions)?,
            };
            node.forward(me, id, sub.as_ref(), forward, key, at)
                .map_err(super::node_error)
        })
    }

    fn message_dm(&self, to: &str, body: String, key: Option<&str>) -> Result<Value, api::Error> {
        let to = contact(to)?;
        let key = idem(key)?;
        let (id, written) = self
            .core()
            .node
            .dm(
                &self.me,
                &to.identity,
                Some(&to.kem),
                Content::text(body),
                key,
                now(),
            )
            .map_err(super::node_error)?;
        Self::written(&written, &id)
    }

    fn message_react(
        &self,
        channel: &str,
        target: &str,
        emoji: String,
        active: bool,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let update = airc_node::ReactionUpdate {
                target: message(target)?,
                emoji,
                active,
            };
            node.react(me, id, update, key, at)
                .map_err(super::node_error)
        })
    }

    fn message_at(
        &self,
        token: &str,
        sub: Option<&str>,
        at_ms: Option<u64>,
    ) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let sub = optional_message(sub)?;
        let anchor = self
            .core()
            .node
            .anchor_at(&self.me, &id, sub.as_ref(), at_ms)
            .map_err(super::node_error)?
            .map(|item| api::MessageAnchor {
                message: crate::text::message(&item.id),
                position: item.position,
                timestamp_ms: item.envelope.timestamp_ms,
            });
        result(api::MessageAt { anchor })
    }

    fn message_ack(
        &self,
        token: &str,
        sub: Option<&str>,
        position: u64,
    ) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let sub = optional_message(sub)?;
        let mut core = self.core();
        core.node.members(&id).map_err(super::node_error)?;
        if let Some(sub) = &sub {
            core.node
                .subchannel(&self.me, &id, sub)
                .map_err(super::node_error)?;
        }
        let cursor = self.ack(&mut core, &id, sub.as_ref(), position)?;
        Ok(json!({ "cursor": cursor }))
    }
}
