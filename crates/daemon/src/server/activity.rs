//! Activity listing and per-identity seen state at the local API boundary.

use airc_node::{ActivityEntry, ActivityOrder};
use serde_json::Value;

use super::{
    Core, DEFAULT_LIMIT, Request, Shared, api, kind_out, message, now, result, search, text,
};

impl Shared {
    pub(super) fn handle_activity(&self, request: Request) -> Result<Value, api::Error> {
        let mut core = self.core();
        match request {
            Request::ActivityList {
                kind,
                unread_only,
                query,
                before,
                limit,
            } => {
                let limit = limit.unwrap_or(DEFAULT_LIMIT);
                if !(1..=DEFAULT_LIMIT).contains(&limit) {
                    return Err(api::Error::argument("limit"));
                }
                let before = before.map(parse_cursor).transpose()?;
                let entries = self.scoped_activity(&mut core)?;
                let needle = query.unwrap_or_default().trim().to_lowercase();
                let mut items = Vec::new();
                let mut unread = 0;
                for entry in entries {
                    let unseen = self.unread_activity(&core, &entry);
                    unread += usize::from(unseen);
                    if items.len() > limit
                        || kind.is_some_and(|filter| filter != category(entry.kind))
                        || unread_only && !unseen
                        || before
                            .as_ref()
                            .is_some_and(|position| entry.order >= *position)
                        || !needle.is_empty() && !entry.preview.to_lowercase().contains(&needle)
                    {
                        continue;
                    }
                    items.push(self.activity_row(&mut core, entry, unseen));
                }
                let next = if items.len() > limit {
                    items.truncate(limit);
                    items.last().map(|item| item.cursor.clone())
                } else {
                    None
                };
                result(api::ActivityPage {
                    items,
                    next,
                    unread,
                })
            }
            Request::ActivityRead { event, through } => {
                let (event, through) = match (event, through) {
                    (Some(event), None) => (Some(message(&event)?), None),
                    (None, Some(through)) => (None, Some(parse_cursor(through)?)),
                    _ => return Err(api::Error::argument("exactly one of event or through")),
                };
                let entries = self.scoped_activity(&mut core)?;
                if event.as_ref().is_some_and(|event| {
                    !entries.iter().any(|entry| {
                        entry.order.event == *event
                            || entry.reaction.as_ref().is_some_and(|group| {
                                group.events.iter().any(|source| source.event == *event)
                            })
                    })
                }) {
                    return Err(api::Error::new(
                        "not_found",
                        "no visible activity with that token",
                    ));
                }
                let identity = text::identity(&self.me);
                let mut saved = core.saved.clone();
                let seen = saved.activity_reads.entry(identity).or_default();
                let mut marked = 0;
                for entry in entries {
                    let wrote =
                        if let Some(reaction) = &entry.reaction {
                            let boundary = through.as_ref().or_else(|| {
                                event.as_ref().and_then(|event| {
                                    reaction.events.iter().find(|source| source.event == *event)
                                })
                            });
                            let mut wrote = false;
                            for source in reaction.events.iter().filter(|source| {
                                boundary.is_some_and(|boundary| *source <= boundary)
                            }) {
                                wrote |= seen.insert(text::message(&source.event));
                            }
                            wrote
                        } else {
                            let selected = event.as_ref() == Some(&entry.order.event)
                                || through
                                    .as_ref()
                                    .is_some_and(|position| entry.order <= *position)
                                    && self.unread_activity(&core, &entry);
                            selected && seen.insert(text::message(&entry.order.event))
                        };
                    marked += usize::from(wrote);
                }
                if marked > 0 {
                    saved.store(&self.paths)?;
                    core.saved = saved;
                }
                result(api::ActivityRead { marked })
            }
            _ => unreachable!("activity request"),
        }
    }

    fn scoped_activity(&self, core: &mut Core) -> Result<Vec<ActivityEntry>, api::Error> {
        let channel = self.channel_scope(core)?.cloned();
        Ok(core
            .node
            .activity_entries_in(&self.me, channel.as_ref(), now())?)
    }

    fn unread_activity(&self, core: &Core, entry: &ActivityEntry) -> bool {
        let source = text::message(&entry.order.event);
        if self.activity_seen(core, &source) {
            return false;
        }
        if entry.individually_unread || entry.reaction.is_some() {
            return true;
        }
        if entry.author == self.me {
            return false;
        }
        let channel = text::channel(&entry.channel);
        let seen_mentions = self
            .sub_token()
            .as_ref()
            .and_then(|sub| core.saved.subs.get(sub))
            .map(|reads| &reads.mention_reads)
            .or_else(|| (self.me == self.main).then_some(&core.saved.mention_reads));
        if seen_mentions
            .and_then(|seen| seen.get(&channel))
            .is_some_and(|seen| seen.contains_key(&source))
        {
            return false;
        }
        entry
            .read_position
            .as_ref()
            .is_none_or(|(stream, position)| {
                *position
                    > core
                        .node
                        .cursor_in(&self.me, &entry.channel, stream.as_ref())
            })
    }

    pub(super) fn activity_seen(&self, core: &Core, event: &str) -> bool {
        core.saved
            .activity_reads
            .get(&text::identity(&self.me))
            .is_some_and(|seen| seen.contains(event))
    }

    fn activity_row(
        &self,
        core: &mut Core,
        entry: ActivityEntry,
        unread: bool,
    ) -> api::ActivityItem {
        let sub_path = entry
            .sub
            .as_ref()
            .and_then(|sub| core.node.subchannel(&self.me, &entry.channel, sub).ok())
            .map(|sub| sub.path.unwrap_or(sub.name));
        let order = entry.order;
        api::ActivityItem {
            cursor: api::ActivityCursor {
                local: order.local,
                timestamp_ms: order.timestamp_ms,
                event: text::message(&order.event),
            },
            kind: category(entry.kind),
            target: api::SearchHit {
                channel: text::channel(&entry.channel),
                sub: entry.sub.as_ref().map(text::message),
                sub_path,
                message: text::message(&entry.target),
                author: text::identity(&entry.author),
                timestamp_ms: order.timestamp_ms,
                preview: search::excerpt(&entry.preview, 0),
            },
            owner: text::identity(&entry.owner),
            author_name: entry
                .author_card
                .as_ref()
                .map(|card| card.display_name.clone()),
            owner_name: entry
                .owner_card
                .as_ref()
                .map(|card| card.display_name.clone()),
            avatar: entry
                .author_card
                .as_ref()
                .and_then(|card| card.avatar.as_ref())
                .map(super::profile::avatar_info),
            participant_kind: kind_out(entry.participant_kind),
            unread,
            reaction: entry.reaction.map(|reaction| api::ActivityReaction {
                emoji: reaction.emoji,
                count: reaction.events.len(),
            }),
        }
    }
}

fn parse_cursor(cursor: api::ActivityCursor) -> Result<ActivityOrder, api::Error> {
    Ok(ActivityOrder {
        local: cursor.local,
        timestamp_ms: cursor.timestamp_ms,
        event: message(&cursor.event)?,
    })
}

fn category(kind: airc_node::ActivityKind) -> api::ActivityKind {
    use airc_node::ActivityKind as NodeKind;
    match kind {
        NodeKind::Direct => api::ActivityKind::Direct,
        NodeKind::Mention => api::ActivityKind::Mention,
        NodeKind::Thread => api::ActivityKind::Thread,
        NodeKind::Task => api::ActivityKind::Task,
        NodeKind::Reaction => api::ActivityKind::Reaction,
    }
}
