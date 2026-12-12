//! The local API for conversation, read cursors, and message history.

use std::sync::Arc;

use airc_proto::{Body, Content};
use serde_json::{Value, json};

use super::reading::ReadOptions;
use super::{
    Answer, Request, Shared, api, channel, contact, content, idem, message, now, optional_message,
    result,
};

impl Shared {
    /// Pages of entries: `message_read`, `message_history`, and
    /// `message_timeline`, answered as JSON text.
    pub(super) async fn handle_page(&self, request: Request) -> Result<Answer, api::Error> {
        match request {
            Request::MessageRead {
                channel: token,
                sub,
                after,
                limit,
                wait_ms,
                ack,
                max_bytes,
                include_ignored,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                let options = ReadOptions {
                    after,
                    limit,
                    wait_ms,
                    ack,
                    max_bytes,
                    include_ignored,
                };
                self.read_messages(&id, sub.as_ref(), options).await
            }
            Request::MessageHistory {
                channel: token,
                sub,
                before,
                limit,
                include_ignored,
            } => {
                let id = channel(&token)?;
                let sub = optional_message(sub.as_deref())?;
                self.message_history(&id, sub.as_ref(), before, limit, include_ignored)
            }
            Request::MessageTimeline {
                channel: token,
                sub,
                before,
                after,
                limit,
                include_ignored,
            } => {
                let sub = optional_message(sub.as_deref())?;
                self.timeline(
                    &channel(&token)?,
                    sub.as_ref(),
                    before,
                    after,
                    limit,
                    include_ignored,
                )
            }
            _ => unreachable!("not a page request"),
        }
    }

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
                let mut core = self.core();
                let pending = core
                    .node
                    .pending_resends(&self.me, &id)
                    .map_err(super::node_error)?;
                let items: Vec<_> = pending
                    .iter()
                    .map(|item| self.message_out(&mut core.node, item))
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
                include_ignored,
            } => {
                self.fetch_history(
                    &channel(&token)?,
                    &message(&target)?,
                    wait_ms.unwrap_or(api::DEFAULT_FETCH_WAIT_MS),
                    include_ignored,
                )
                .await
            }
            Request::MessageThread {
                channel: token,
                message: target,
                before,
                after,
                limit,
                include_ignored,
            } => self.thread(
                &channel(&token)?,
                &message(&target)?,
                before,
                after,
                limit,
                include_ignored,
            ),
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
            Request::MessageEdit {
                channel,
                message,
                text,
                mentions,
                idem,
            } => self.message_edit(&channel, &message, text, &mentions, idem.as_deref()),
            request @ Request::MessageRetract { .. } => self.message_retract(request),
            Request::MessageRevisions {
                channel: token,
                message: target,
            } => self.message_revisions(&channel(&token)?, &message(&target)?),
            Request::ChannelPolicy { channel: token } => self.channel_policy(&token),
            Request::ChannelPolicySet {
                channel,
                edits,
                operator_retraction,
                idem,
            } => self.set_channel_policy(&channel, edits, operator_retraction, idem.as_deref()),
            Request::MessageSearch {
                query,
                limit,
                include_ignored,
            } => self.search_messages(&query, limit, include_ignored).await,
            Request::MessageAt {
                channel,
                sub,
                at_ms,
            } => self.message_at(&channel, sub.as_deref(), at_ms),
            Request::MessageContext {
                channel: token,
                message: target,
                radius,
                include_ignored,
            } => result(self.message_context(
                &channel(&token)?,
                &message(&target)?,
                radius,
                include_ignored,
            )?),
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
        let written = self.write(channel, key, |node, me, id, key, at| {
            let sub = optional_message(sub)?;
            let content = content(body, mentions)?;
            let reply_to = optional_message(reply_to)?;
            let body = Body::Chat { content, reply_to };
            node.author_in(me, id, sub.as_ref(), body, Some(key), at)
                .map_err(super::node_error)
        })?;
        if self.main == self.me
            && let Some(id) = crate::text::parse_channel(channel).filter(|id| id.is_direct())
        {
            let mut core = self.core();
            core.suggestion = core.node.direct_peer(&self.main, &id).and_then(|peer| {
                let mut people = mentions
                    .iter()
                    .filter_map(|m| crate::text::parse_identity(m))
                    .filter(|p| p != &peer && p != &self.main);
                let first = people.next()?;
                people.next().is_none().then_some([first, peer])
            });
        }
        Ok(written)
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

    fn message_edit(
        &self,
        channel: &str,
        target: &str,
        body: String,
        mentions: &[String],
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let content = content(body, mentions)?;
            let edit = airc_node::EditMessage {
                target: message(target)?,
                text: content.text,
                mentions: content.mentions,
            };
            node.edit(me, id, edit, key, at).map_err(super::node_error)
        })
    }

    fn message_retract(&self, request: Request) -> Result<Value, api::Error> {
        let Request::MessageRetract {
            channel: token,
            message: target,
            visibility,
            reason,
            reason_text,
            public,
            idem: key,
        } = request
        else {
            unreachable!("a retraction request");
        };
        let id = channel(&token)?;
        let key = super::idem(key.as_deref())?;
        let target = message(&target)?;
        let code = match reason.as_deref() {
            None => airc_proto::ReasonCode::Other,
            Some(name) => {
                airc_proto::ReasonCode::parse(name).ok_or_else(|| api::Error::argument("reason"))?
            }
        };
        let why = airc_proto::Reason {
            code,
            text: reason_text,
        };
        why.check()
            .map_err(|_| api::Error::argument("reason_text"))?;
        let retract = airc_node::RetractMessage {
            target,
            visibility: match visibility {
                api::Visibility::Shown => airc_proto::Visibility::Shown,
                api::Visibility::Hidden => airc_proto::Visibility::Hidden,
            },
            reason: Some(why),
            public,
        };
        let retracted = self
            .core()
            .node
            .retract(&self.me, &id, retract, key, now())
            .map_err(super::node_error)?;
        result(api::Retracted {
            id: crate::text::message(&retracted.id),
            channel: crate::text::channel(&id),
            kind: super::presentation::retraction_kind(retracted.kind),
            notice: retracted.notice.map(|(recipient, sent)| api::NoticeState {
                recipient: crate::text::identity(&recipient),
                sent: sent.as_ref().map(crate::text::message),
            }),
        })
    }

    fn message_revisions(
        &self,
        id: &airc_proto::ChannelId,
        target: &airc_proto::MsgId,
    ) -> Result<Value, api::Error> {
        let mut core = self.core();
        if self.ignore_rules(&core).is_some()
            && let Some(item) = core
                .node
                .history_entry(&self.me, id, target, now())
                .map_err(super::node_error)?
            && self.ignores_item(&mut core, &item)
        {
            return Err(api::Error::new("ignored", "message is ignored"));
        }
        let revisions = core
            .node
            .revisions(&self.me, id, target)
            .map_err(super::node_error)?
            .ok_or_else(|| {
                api::Error::new("not_found", "no readable chat message with that token")
            })?;
        result(api::Revisions {
            message: crate::text::message(target),
            items: revisions
                .into_iter()
                .map(|revision| api::Revision {
                    id: crate::text::message(&revision.id),
                    timestamp_ms: revision.timestamp_ms,
                    text: revision.text,
                    mentions: revision
                        .mentions
                        .iter()
                        .filter_map(|mention| match &mention.target {
                            airc_proto::MentionTarget::Identity(key)
                            | airc_proto::MentionTarget::Owner(key) => {
                                Some(crate::text::identity(key))
                            }
                            airc_proto::MentionTarget::Everyone => None,
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    fn current_policy(
        node: &mut airc_node::Node,
        id: &airc_proto::ChannelId,
    ) -> Result<airc_node::Policy, api::Error> {
        node.channel_policy(id)
            .map_err(super::node_error)?
            .ok_or_else(|| {
                api::Error::new("invalid_argument", "a direct channel has no channel policy")
            })
    }

    fn channel_policy(&self, token: &str) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let policy = Self::current_policy(&mut self.core().node, &id)?;
        result(api::ChannelPolicy {
            channel: crate::text::channel(&id),
            edits: policy.edits,
            operator_retraction: policy.operator_retraction,
        })
    }

    fn set_channel_policy(
        &self,
        token: &str,
        edits: Option<bool>,
        operator_retraction: Option<bool>,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(token, key, |node, me, id, key, at| {
            let current = Self::current_policy(node, id)?;
            let policy = airc_node::Policy {
                edits: edits.unwrap_or(current.edits),
                operator_retraction: operator_retraction.unwrap_or(current.operator_retraction),
            };
            node.set_channel_policy(me, id, policy, key, at)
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
