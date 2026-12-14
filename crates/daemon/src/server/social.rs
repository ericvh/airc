//! Desktop timeline, thread pages, and their message activity summaries.

use airc_proto::{ChannelId, MsgId};
use serde_json::Value;

use super::ignores::ChannelIgnores;
use super::{Answer, Core, Shared, api, encoded, message, page_limit, result, text};

impl Shared {
    pub(super) fn visible_activity(
        &self,
        core: &mut Core,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        items: &[api::Message],
        ignores: &ChannelIgnores,
    ) -> Result<Vec<api::MessageActivity>, api::Error> {
        let ids = items
            .iter()
            .filter(|item| !item.ignored)
            .map(|item| message(&item.id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut include = |actor: airc_node::SocialActor<'_>| ignores.includes_actor(actor);
        let filter = ignores
            .filters_actors()
            .then_some(&mut include as &mut dyn FnMut(airc_node::SocialActor<'_>) -> bool);
        Ok(core
            .node
            .activity_with(&self.me, channel, sub, &ids, filter)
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
        include_ignored: bool,
    ) -> Result<Answer, api::Error> {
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
        let cursor = node.cursor_in(&self.me, channel, sub);
        let ignores = self.channel_ignores(&core, channel);
        let (items, omitted) = self.visible_messages(&mut core, &ignores, items, include_ignored);
        let activity = self.visible_activity(&mut core, channel, sub, &items, &ignores)?;
        encoded(&api::TimelinePage {
            page: api::HistoryPage {
                items,
                omitted,
                cursor,
                older,
            },
            newer,
            activity,
        })
    }

    pub(super) fn thread(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        before: Option<u64>,
        after: Option<u64>,
        limit: Option<usize>,
        include_ignored: bool,
    ) -> Result<Value, api::Error> {
        let limit = bounded_page(before, after, limit)?;
        let mut core = self.core();
        let node = &mut core.node;
        let Some(thread) = node
            .thread(&self.me, channel, target, before, after, limit)
            .map_err(super::node_error)?
        else {
            return Err(api::Error::new(
                api::code::NOT_FOUND,
                "thread is unavailable in local history",
            ));
        };
        let watched = node
            .thread_watch(&self.me, channel, target)
            .map_err(super::node_error)?
            .is_some_and(|watch| watch.watched);
        let ignores = self.channel_ignores(&core, channel);
        let root_ignored = ignores.hides(&mut core.node, &self.me, &thread.root);
        let mut root = self.chat_message_out(&mut core.node, &thread.root, root_ignored);
        if root_ignored && !include_ignored {
            root.text.clear();
            root.mentions.clear();
            root.attachments.clear();
            root.forwarded = None;
            root.edited = None;
            root.retraction = None;
        }
        let (mut replies, hidden) =
            self.visible_messages(&mut core, &ignores, thread.replies, include_ignored);
        replies.push(root);
        let activity =
            self.visible_activity(&mut core, channel, thread.sub.as_ref(), &replies, &ignores)?;
        let root = replies.pop().expect("thread root appended");
        result(api::ThreadPage {
            sub: thread.sub.as_ref().map(text::message),
            root,
            replies,
            omitted: hidden + usize::from(root_ignored && !include_ignored),
            older: thread.older,
            newer: thread.newer,
            activity,
            watched,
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
        let unavailable = || {
            api::Error::new(
                api::code::NOT_FOUND,
                "thread is unavailable in local history",
            )
        };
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
        self.recheck_arrivals(&mut core);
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
