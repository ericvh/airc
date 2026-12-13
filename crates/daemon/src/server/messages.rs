//! The local API for conversation, read cursors, and message history.

use std::sync::Arc;

use airc_proto::{Body, Content};
use serde_json::{Value, json};

use super::reading::ReadOptions;
use super::{
    Answer, Shared, api, channel, contact, content, idem, message, now, optional_message, result,
};

impl Shared {
    pub(super) async fn handle_message_read(
        &self,
        api::op::MessageRead {
            channel: token,
            sub,
            after,
            limit,
            wait_ms,
            ack,
            max_bytes,
            include_ignored,
        }: api::op::MessageRead,
    ) -> Result<Answer, api::Error> {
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

    pub(super) async fn handle_message_history(
        &self,
        api::op::MessageHistory {
            channel: token,
            sub,
            before,
            limit,
            include_ignored,
        }: api::op::MessageHistory,
    ) -> Result<Answer, api::Error> {
        let id = channel(&token)?;
        let sub = optional_message(sub.as_deref())?;
        self.message_history(&id, sub.as_ref(), before, limit, include_ignored)
    }

    pub(super) async fn handle_message_timeline(
        &self,
        api::op::MessageTimeline {
            channel: token,
            sub,
            before,
            after,
            limit,
            include_ignored,
        }: api::op::MessageTimeline,
    ) -> Result<Answer, api::Error> {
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

    pub(super) async fn handle_message_send(
        self: &Arc<Self>,
        api::op::MessageSend {
            channel,
            sub,
            text,
            mentions,
            reply_to,
            idem,
        }: api::op::MessageSend,
    ) -> Result<Value, api::Error> {
        self.message_send(
            &channel,
            sub.as_deref(),
            text,
            &mentions,
            reply_to.as_deref(),
            idem.as_deref(),
        )
    }

    pub(super) async fn handle_message_send_batch(
        self: &Arc<Self>,
        api::op::MessageSendBatch {
            channel: token,
            messages,
        }: api::op::MessageSendBatch,
    ) -> Result<Value, api::Error> {
        if messages.is_empty() || messages.len() > api::op::MAX_BATCH_MESSAGES {
            return Err(api::Error::argument("messages"));
        }
        let id = channel(&token)?;
        // As messages sent one at a time would leave it: from the last.
        let last_mentions = messages
            .last()
            .map_or_default(|message| message.mentions.clone());
        let messages = messages
            .into_iter()
            .map(|message| {
                let content = content(message.text, &message.mentions)?;
                let reply_to = optional_message(message.reply_to.as_deref())?;
                Ok((
                    Body::Chat { content, reply_to },
                    Some(idem(message.idem.as_deref())?),
                ))
            })
            .collect::<Result<Vec<_>, api::Error>>()?;
        let ids = self
            .core()
            .node
            .author_run(&self.me, &id, messages, now())
            .map_err(super::node_error)?;
        let written: Vec<_> = ids
            .iter()
            .map(|written| api::Written {
                id: crate::text::message(written),
                channel: crate::text::channel(&id),
            })
            .collect();
        self.suggest_introduction(&token, &last_mentions);
        Ok(json!({ "written": written }))
    }

    pub(super) async fn handle_message_pending(
        self: &Arc<Self>,
        api::op::MessagePending { channel: token }: api::op::MessagePending,
    ) -> Result<Value, api::Error> {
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

    pub(super) async fn handle_message_resend(
        self: &Arc<Self>,
        api::op::MessageResend {
            channel: token,
            message: target,
        }: api::op::MessageResend,
    ) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        let (successor, written) = self
            .core()
            .node
            .resend(&self.me, &id, &message(&target)?, now())
            .map_err(super::node_error)?;
        Self::written(&written, &successor)
    }

    pub(super) async fn handle_message_dm(
        self: &Arc<Self>,
        api::op::MessageDm {
            contact,
            text,
            idem,
        }: api::op::MessageDm,
    ) -> Result<Value, api::Error> {
        self.message_dm(&contact, text, idem.as_deref())
    }

    pub(super) async fn handle_message_fetch(
        self: &Arc<Self>,
        api::op::MessageFetch {
            channel: token,
            message: target,
            wait_ms,
            include_ignored,
        }: api::op::MessageFetch,
    ) -> Result<Value, api::Error> {
        self.fetch_history(
            &channel(&token)?,
            &message(&target)?,
            wait_ms.unwrap_or(api::DEFAULT_FETCH_WAIT_MS),
            include_ignored,
        )
        .await
    }

    pub(super) async fn handle_message_thread(
        self: &Arc<Self>,
        api::op::MessageThread {
            channel: token,
            message: target,
            before,
            after,
            limit,
            include_ignored,
        }: api::op::MessageThread,
    ) -> Result<Value, api::Error> {
        self.thread(
            &channel(&token)?,
            &message(&target)?,
            before,
            after,
            limit,
            include_ignored,
        )
    }

    pub(super) async fn handle_message_watch(
        self: &Arc<Self>,
        api::op::MessageWatch {
            channel: token,
            message: target,
            watch,
        }: api::op::MessageWatch,
    ) -> Result<Value, api::Error> {
        self.watch(&channel(&token)?, &message(&target)?, watch)
    }

    pub(super) async fn handle_message_save(
        self: &Arc<Self>,
        api::op::MessageSave {
            channel: token,
            message: target,
            remind_ms,
            remove,
        }: api::op::MessageSave,
    ) -> Result<Value, api::Error> {
        self.save_for_later(&channel(&token)?, &message(&target)?, remind_ms, remove)
    }

    pub(super) async fn handle_message_later(
        self: &Arc<Self>,
        api::op::MessageLater { limit }: api::op::MessageLater,
    ) -> Result<Value, api::Error> {
        self.later(limit)
    }

    pub(super) async fn handle_message_react(
        self: &Arc<Self>,
        api::op::MessageReact {
            channel,
            message,
            emoji,
            active,
            idem,
        }: api::op::MessageReact,
    ) -> Result<Value, api::Error> {
        self.message_react(&channel, &message, emoji, active, idem.as_deref())
    }

    pub(super) async fn handle_message_edit(
        self: &Arc<Self>,
        api::op::MessageEdit {
            channel,
            message,
            text,
            mentions,
            idem,
        }: api::op::MessageEdit,
    ) -> Result<Value, api::Error> {
        self.message_edit(&channel, &message, text, &mentions, idem.as_deref())
    }

    pub(super) async fn handle_message_revisions(
        self: &Arc<Self>,
        api::op::MessageRevisions {
            channel: token,
            message: target,
        }: api::op::MessageRevisions,
    ) -> Result<Value, api::Error> {
        self.message_revisions(&channel(&token)?, &message(&target)?)
    }

    pub(super) async fn handle_channel_policy(
        self: &Arc<Self>,
        api::op::ChannelPolicy { channel: token }: api::op::ChannelPolicy,
    ) -> Result<Value, api::Error> {
        self.channel_policy(&token)
    }

    pub(super) async fn handle_channel_policy_set(
        self: &Arc<Self>,
        api::op::ChannelPolicySet {
            channel,
            edits,
            operator_retraction,
            idem,
        }: api::op::ChannelPolicySet,
    ) -> Result<Value, api::Error> {
        self.set_channel_policy(&channel, edits, operator_retraction, idem.as_deref())
    }

    pub(super) async fn handle_message_search(
        self: &Arc<Self>,
        api::op::MessageSearch {
            query,
            limit,
            include_ignored,
        }: api::op::MessageSearch,
    ) -> Result<Value, api::Error> {
        self.search_messages(&query, limit, include_ignored).await
    }

    pub(super) async fn handle_message_at(
        self: &Arc<Self>,
        api::op::MessageAt {
            channel,
            sub,
            at_ms,
        }: api::op::MessageAt,
    ) -> Result<Value, api::Error> {
        self.message_at(&channel, sub.as_deref(), at_ms)
    }

    pub(super) async fn handle_message_context(
        self: &Arc<Self>,
        api::op::MessageContext {
            channel: token,
            message: target,
            radius,
            include_ignored,
        }: api::op::MessageContext,
    ) -> Result<Value, api::Error> {
        result(self.message_context(
            &channel(&token)?,
            &message(&target)?,
            radius,
            include_ignored,
        )?)
    }

    pub(super) async fn handle_message_mentions(
        self: &Arc<Self>,
        api::op::MessageMentions { limit }: api::op::MessageMentions,
    ) -> Result<Value, api::Error> {
        self.mentions(limit)
    }

    pub(super) async fn handle_message_mention_read(
        self: &Arc<Self>,
        api::op::MessageMentionRead { channel, notice }: api::op::MessageMentionRead,
    ) -> Result<Value, api::Error> {
        self.mention_read(&channel, &notice)
    }

    pub(super) async fn handle_message_wait(
        self: &Arc<Self>,
        api::op::MessageWait { wait_ms, limit }: api::op::MessageWait,
    ) -> Result<Value, api::Error> {
        self.wait_messages(wait_ms, limit).await
    }

    pub(super) async fn handle_message_ack(
        self: &Arc<Self>,
        api::op::MessageAck {
            channel,
            sub,
            position,
        }: api::op::MessageAck,
    ) -> Result<Value, api::Error> {
        self.message_ack(&channel, sub.as_deref(), position)
    }

    pub(super) async fn handle_message_unread(
        self: &Arc<Self>,
        api::op::MessageUnread {
            channel: token,
            message: target,
        }: api::op::MessageUnread,
    ) -> Result<Value, api::Error> {
        self.unread(&channel(&token)?, &message(&target)?)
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
        self.suggest_introduction(channel, mentions);
        Ok(written)
    }

    /// After a write in a direct channel, suggests introducing the one
    /// other person `mentions` names to the channel's peer, or nothing.
    fn suggest_introduction(&self, channel: &str, mentions: &[String]) {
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
    }

    pub(super) fn handle_message_forward(
        &self,
        api::op::MessageForward {
            channel,
            sub,
            from,
            message: original,
            text: body,
            mentions,
            idem,
        }: api::op::MessageForward,
    ) -> Result<Value, api::Error> {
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

    pub(super) fn handle_message_retract(
        &self,
        api::op::MessageRetract {
            channel: token,
            message: target,
            visibility,
            reason,
            reason_text,
            public,
            idem: key,
        }: api::op::MessageRetract,
    ) -> Result<Value, api::Error> {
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
                api::Error::new(
                    api::code::NOT_FOUND,
                    "no readable chat message with that token",
                )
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
