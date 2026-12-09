//! Desktop timeline, thread pages, and their message activity summaries.

use airc_node::{Item, Node};
use airc_proto::{ChannelId, MsgId};
use serde_json::Value;

use super::{Shared, api, message_out, page_limit, result, text};

impl Shared {
    pub(super) fn activity<'a>(
        &self,
        node: &mut Node,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        items: impl Iterator<Item = &'a Item>,
    ) -> Result<Vec<api::MessageActivity>, api::Error> {
        let ids = items.map(|item| item.id.clone()).collect::<Vec<_>>();
        Ok(node
            .activity(&self.me, channel, sub, &ids)
            .map_err(super::node_error)?
            .into_iter()
            .filter_map(|item| {
                (item.replies != 0
                    || item.root.is_some()
                    || !item.reactions.is_empty()
                    || item.watched == Some(true))
                .then(|| api::MessageActivity {
                    message: text::message(&item.message),
                    root: item.root.as_ref().map(text::message),
                    replies: item.replies,
                    last_reply_ms: item.last_reply_ms,
                    participants: item.participants.iter().map(text::identity).collect(),
                    reactions: item
                        .reactions
                        .into_iter()
                        .map(|reaction| api::EmojiReaction {
                            emoji: reaction.emoji,
                            count: reaction.count,
                            reactors: reaction.reactors.iter().map(text::identity).collect(),
                            mine: reaction.mine,
                        })
                        .collect(),
                    watched: item.watched,
                })
            })
            .collect())
    }

    pub(super) fn timeline(
        &self,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        before: Option<u64>,
        after: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let limit = bounded_page(before, after, limit)?;
        let mut core = self.core();
        let node = &mut core.node;
        let mut items = node
            .timeline(&self.me, channel, sub, before, after, limit + 1)
            .map_err(super::node_error)?;
        let more = items.len() > limit;
        items.truncate(limit);
        let (older, newer) = if let Some(after) = after {
            (after > 0, more)
        } else {
            items.reverse();
            (more, before.is_some())
        };
        let activity = self.activity(node, channel, sub, items.iter())?;
        result(api::TimelinePage {
            page: api::HistoryPage {
                items: items.iter().map(message_out).collect(),
                cursor: node.cursor_in(&self.me, channel, sub),
                older,
            },
            newer,
            activity,
            changes: super::presentation::changes_out(node, &self.me, &items),
        })
    }

    pub(super) fn thread(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        before: Option<u64>,
        after: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        let limit = bounded_page(before, after, limit)?;
        let mut core = self.core();
        let node = &mut core.node;
        let Some(thread) = node
            .thread(&self.me, channel, target, before, after, limit)
            .map_err(super::node_error)?
        else {
            return Err(api::Error::new(
                "not_found",
                "thread is unavailable in local history",
            ));
        };
        let activity = self.activity(
            node,
            channel,
            thread.sub.as_ref(),
            std::iter::once(&thread.root).chain(&thread.replies),
        )?;
        result(api::ThreadPage {
            sub: thread.sub.as_ref().map(text::message),
            root: message_out(&thread.root),
            replies: thread.replies.iter().map(message_out).collect(),
            older: thread.older,
            newer: thread.newer,
            activity,
            watched: node
                .thread_watch(&self.me, channel, target)
                .map_err(super::node_error)?
                .is_some_and(|watch| watch.watched),
            changes: super::presentation::changes_out(
                node,
                &self.me,
                std::iter::once(&thread.root).chain(&thread.replies),
            ),
        })
    }

    /// Sets the choice of this identity for the thread of `target` and
    /// saves it.
    pub(super) fn watch(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        choice: Option<bool>,
    ) -> Result<Value, api::Error> {
        let mut core = self.core();
        let unavailable = || api::Error::new("not_found", "thread is unavailable in local history");
        let Some(before) = core
            .node
            .thread_watch(&self.me, channel, target)
            .map_err(super::node_error)?
        else {
            return Err(unavailable());
        };
        let identity = text::identity(&self.me);
        let (channel_token, root) = (text::channel(channel), text::message(&before.root));
        core.try_update_saved(&self.paths, |saved| {
            let threads = saved
                .thread_watches
                .entry(identity.clone())
                .or_default()
                .entry(channel_token.clone())
                .or_default();
            match choice {
                Some(choice) => {
                    threads.insert(root, choice);
                }
                None => {
                    threads.remove(&root);
                }
            }
            if threads.is_empty() {
                let channels = saved.thread_watches.entry(identity.clone()).or_default();
                channels.remove(&channel_token);
                if channels.is_empty() {
                    saved.thread_watches.remove(&identity);
                }
            }
        })?;
        let watch = core
            .node
            .watch_thread(&self.me, channel, target, choice)
            .map_err(super::node_error)?
            .ok_or_else(unavailable)?;
        result(api::ThreadWatch {
            root: text::message(&watch.root),
            watched: watch.watched,
            choice: watch.choice,
        })
    }
}

fn bounded_page(
    before: Option<u64>,
    after: Option<u64>,
    limit: Option<usize>,
) -> Result<usize, api::Error> {
    if before.is_some() && after.is_some() {
        return Err(api::Error::argument("before and after"));
    }
    page_limit(limit)
}
