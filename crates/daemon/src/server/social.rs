//! Desktop timeline, thread pages, and their message activity summaries.

use airc_node::{Item, Node};
use airc_proto::{ChannelId, MsgId};
use serde_json::Value;

use super::{DEFAULT_LIMIT, Shared, api, message_out, result, text};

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
            .activity(&self.me, channel, sub, &ids)?
            .into_iter()
            .filter_map(|item| {
                (item.replies != 0 || item.root.is_some() || !item.reactions.is_empty()).then(
                    || api::MessageActivity {
                        message: text::message(&item.message),
                        root: item.root.as_ref().map(text::message),
                        replies: item.replies,
                        participants: item.participants.iter().map(text::identity).collect(),
                        reactions: item
                            .reactions
                            .into_iter()
                            .map(|reaction| api::EmojiReaction {
                                emoji: reaction.emoji,
                                count: reaction.count,
                                mine: reaction.mine,
                            })
                            .collect(),
                    },
                )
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
        let limit = page_limit(before, after, limit)?;
        let mut core = self.core();
        let node = &mut core.node;
        let mut items = node.timeline(&self.me, channel, sub, before, after, limit + 1)?;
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
        let limit = page_limit(before, after, limit)?;
        let mut core = self.core();
        let node = &mut core.node;
        let Some(thread) = node.thread(&self.me, channel, target, before, after, limit)? else {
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
        })
    }
}

fn page_limit(
    before: Option<u64>,
    after: Option<u64>,
    limit: Option<usize>,
) -> Result<usize, api::Error> {
    if before.is_some() && after.is_some() {
        return Err(api::Error::argument("before and after"));
    }
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=DEFAULT_LIMIT).contains(&limit) {
        return Err(api::Error::argument("limit"));
    }
    Ok(limit)
}
