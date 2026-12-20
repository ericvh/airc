//! A local inbox for signed group mentions.

use airc_proto::{Body, ChannelId};
use serde_json::{Value, json};

use super::{Core, Item, Shared, api, now, page_limit, result, search, text};

impl Shared {
    pub(super) fn unread_mention(
        &self,
        core: &mut Core,
        channel: &ChannelId,
        channel_token: &str,
        item: &Item,
    ) -> bool {
        if self.activity_seen(core, channel_token, &text::message(&item.id)) {
            return false;
        }
        let acting = self.sub_token();
        if core
            .saved
            .reads(acting.as_deref())
            .and_then(|reads| reads.mention_reads.get(channel_token))
            .is_some_and(|seen| seen.contains_key(&text::message(&item.id)))
        {
            return false;
        }
        if let Body::SubMention { sub, source, .. } = &item.body {
            let cursor = core.node.cursor_in(&self.me, channel, Some(sub));
            if cursor > 0 {
                return !core
                    .node
                    .message_position(&self.me, channel, source)
                    .is_ok_and(|position| {
                        position.is_some_and(|(stream, pos)| {
                            stream.as_ref() == Some(sub) && pos <= cursor
                        })
                    });
            }
        }
        true
    }

    pub(super) fn mentions(&self, limit: Option<usize>) -> Result<Value, api::Error> {
        let limit = page_limit(limit)?;
        let mut core = self.core();
        let addressed = self.addressed(&mut core, limit + 1, true)?;
        let more = addressed.len() > limit;
        let mut items: Vec<_> = addressed
            .into_iter()
            .take(limit)
            .map(|addressed| {
                let channel = super::channel(&addressed.channel)?;
                let notice = addressed.message;
                let is_notice = notice.kind == api::MessageKind::SubMention;
                let sub = is_notice.then_some(notice.sub).flatten();
                let sub_path = super::optional_message(sub.as_deref())?
                    .and_then(|sub| core.node.subchannel(&self.me, &channel, &sub).ok())
                    .map(|sub| sub.path.unwrap_or(sub.name));
                let target = if is_notice {
                    notice.refers_to.as_deref().unwrap_or(&notice.id)
                } else {
                    &notice.id
                };
                let preview = if is_notice {
                    let source = super::message(target)?;
                    core.node
                        .history_entry(&self.me, &channel, &source, now())
                        .map_err(super::node_error)?
                        .and_then(|item| {
                            item.body
                                .content()
                                .map(|content| search::excerpt(&content.text, 0))
                        })
                        .unwrap_or_else(|| "Mention in a sub-channel".into())
                } else {
                    search::excerpt(&notice.text, 0)
                };
                Ok(api::MentionHit {
                    target: api::SearchHit {
                        ignored: false,
                        channel: addressed.channel,
                        sub,
                        sub_path,
                        message: target.to_owned(),
                        author: notice.author,
                        timestamp_ms: notice.timestamp_ms,
                        preview,
                    },
                    notice: notice.id,
                })
            })
            .collect::<Result<_, api::Error>>()?;
        items.sort_by(|a, b| {
            (b.target.timestamp_ms, &b.notice).cmp(&(a.target.timestamp_ms, &a.notice))
        });
        result(api::MentionResults { items, more })
    }

    pub(super) fn mention_read(
        &self,
        channel_token: &str,
        notice_token: &str,
    ) -> Result<Value, api::Error> {
        let channel = super::channel(channel_token)?;
        let notice = super::message(notice_token)?;
        let mut core = self.core();
        let node = &mut core.node;
        let not_found = || {
            api::Error::new(
                api::code::NOT_FOUND,
                "no readable group mention with that token",
            )
        };
        if channel.is_direct() {
            return Err(not_found());
        }
        let Some((None, position)) = node
            .message_position(&self.me, &channel, &notice)
            .map_err(super::node_error)?
        else {
            return Err(not_found());
        };
        let mentioned = node
            .read_in(&self.me, &channel, None, position - 1, 1)
            .map_err(super::node_error)?
            .into_iter()
            .next()
            .is_some_and(|item| {
                item.id == notice && item.addressed && !self.ignores_item(&mut core, &item)
            });
        if !mentioned {
            return Err(not_found());
        }
        if position > core.node.cursor(&self.me, &channel) {
            let acting = self.sub_token();
            core.try_update_saved(&self.paths, |saved| {
                saved
                    .reads_mut(acting.as_deref())
                    .mention_reads
                    .entry(text::channel(&channel))
                    .or_default()
                    .insert(text::message(&notice), position);
            })?;
        }
        Ok(json!({}))
    }
}
