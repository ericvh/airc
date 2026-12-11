//! Activity listing and per-identity seen state at the local API boundary.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use airc_node::{ActivityEntry, ActivityOrder, ActivityPreview};
use airc_proto::EndReason;
use serde_json::Value;

use super::{Core, Request, Shared, api, kind_out, message, now, page_limit, result, search, text};

impl Shared {
    pub(super) fn handle_activity(&self, request: Request) -> Result<Value, api::Error> {
        let mut core = self.core();
        match request {
            Request::ActivityList {
                include_mutes,
                kind,
                unread_only,
                query,
                before,
                limit,
            } => {
                let limit = page_limit(limit)?;
                let before = before.map(parse_cursor).transpose()?;
                let notification_mutes = if include_mutes {
                    if self.me != self.main {
                        self.active_helper(&mut core)?;
                    }
                    let identity = text::identity(&self.me);
                    Some(api::ActivityMutes {
                        mutes: super::mutes::listed_mutes(&core, &identity),
                        identity,
                    })
                } else {
                    None
                };
                let entries = self.scoped_activity(&mut core)?;
                let needle = query.unwrap_or_default().trim().to_lowercase();
                let mut items = Vec::new();
                let mut unread = 0;
                for entry in entries {
                    let unseen = self.unread_activity(&core, &entry);
                    unread += usize::from(unseen);
                    if items.len() > limit
                        || kind.is_some_and(|filter| filter != activity_kind(entry.kind))
                        || unread_only && !unseen
                        || before
                            .as_ref()
                            .is_some_and(|position| entry.order >= *position)
                        || !needle.is_empty()
                            && !preview_text(&entry.preview)
                                .to_lowercase()
                                .contains(&needle)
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
                    notification_mutes,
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
                let seen = core.saved.activity_reads.get(&identity);
                // Sources seen by this request and not before.
                let mut fresh = BTreeSet::new();
                let mut mark = |event: &airc_proto::MsgId| {
                    let token = text::message(event);
                    !seen.is_some_and(|seen| seen.contains(&token)) && fresh.insert(token)
                };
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
                                wrote |= mark(&source.event);
                            }
                            wrote
                        } else {
                            let selected = event.as_ref() == Some(&entry.order.event)
                                || through
                                    .as_ref()
                                    .is_some_and(|position| entry.order <= *position)
                                    && self.unread_activity(&core, &entry);
                            selected && mark(&entry.order.event)
                        };
                    marked += usize::from(wrote);
                }
                if !fresh.is_empty() {
                    core.update_saved(&self.paths, |saved| {
                        saved
                            .activity_reads
                            .entry(identity)
                            .or_default()
                            .extend(fresh);
                    })?;
                }
                result(api::ActivityRead { marked })
            }
            _ => unreachable!("activity request"),
        }
    }

    fn scoped_activity(&self, core: &mut Core) -> Result<Vec<ActivityEntry>, api::Error> {
        let channel = self.channel_scope(core)?.cloned();
        let mut entries = core
            .node
            .activity_entries_in(&self.me, channel.as_ref(), now())
            .map_err(super::node_error)?;
        if self.ignore_rules(core).is_none() {
            return Ok(entries);
        }
        let mut rules = BTreeMap::new();
        entries.retain_mut(|entry| {
            if entry.kind == airc_node::ActivityKind::Task {
                return true;
            }
            let ignores = rules
                .entry(entry.channel.clone())
                .or_insert_with(|| self.channel_ignores(core, &entry.channel));
            if ignores.is_empty() {
                return true;
            }
            let mut latest = None;
            if let Some(group) = &mut entry.reaction {
                group.events.retain(|source| {
                    let item = core
                        .node
                        .history_entry(&self.me, &entry.channel, &source.event, now())
                        .ok()
                        .flatten();
                    if let Some(item) = item {
                        if ignores.hides(&mut core.node, &self.me, &item) {
                            return false;
                        }
                        if latest
                            .as_ref()
                            .is_none_or(|(order, _): &(ActivityOrder, _)| order < source)
                        {
                            latest = Some((source.clone(), item));
                        }
                    }
                    true
                });
                if group.events.is_empty() {
                    return false;
                }
                if let Some((order, item)) = latest
                    && order != entry.order
                {
                    entry.order = order;
                    entry.author = item.envelope.author.clone();
                    entry.owner = item.owner;
                    entry.participant_kind = item.kind;
                    entry.author_card = None;
                    entry.owner_card = None;
                    entry.read_position = core
                        .node
                        .message_position(&self.me, &entry.channel, &item.id)
                        .ok()
                        .flatten();
                }
                return true;
            }
            let item = core
                .node
                .history_entry(&self.me, &entry.channel, &entry.order.event, now())
                .ok()
                .flatten();
            !item.is_some_and(|item| ignores.hides(&mut core.node, &self.me, &item))
        });
        entries.sort_unstable_by(|a, b| b.order.cmp(&a.order));
        Ok(entries)
    }

    fn unread_activity(&self, core: &Core, entry: &ActivityEntry) -> bool {
        let source = text::message(&entry.order.event);
        if self.activity_seen(core, &source) {
            return false;
        }
        if entry.individually_unread {
            return true;
        }
        if entry.author == self.me {
            return false;
        }
        let channel = text::channel(&entry.channel);
        if core
            .saved
            .reads(self.sub_token().as_deref())
            .and_then(|reads| reads.mention_reads.get(&channel))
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
            kind: activity_kind(entry.kind),
            target: api::SearchHit {
                ignored: false,
                channel: text::channel(&entry.channel),
                sub: entry.sub.as_ref().map(text::message),
                sub_path,
                message: text::message(&entry.target),
                author: text::identity(&entry.author),
                timestamp_ms: order.timestamp_ms,
                preview: search::excerpt(&preview_text(&entry.preview), 0),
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

/// The API name of a node activity kind.
fn activity_kind(kind: airc_node::ActivityKind) -> api::ActivityKind {
    use airc_node::ActivityKind as Node;
    match kind {
        Node::Direct => api::ActivityKind::Direct,
        Node::Mention => api::ActivityKind::Mention,
        Node::Thread => api::ActivityKind::Thread,
        Node::Task => api::ActivityKind::Task,
        Node::Reaction => api::ActivityKind::Reaction,
    }
}

/// The text of an activity row: the entry's own text, or a description of
/// the event it reports.
fn preview_text(preview: &ActivityPreview) -> Cow<'_, str> {
    Cow::Borrowed(match preview {
        ActivityPreview::Text(text) => return Cow::Borrowed(text),
        ActivityPreview::TaskCanceled => "Task canceled",
        ActivityPreview::SubchannelMention => "Mention in a sub-channel",
        ActivityPreview::LeaseEnded(EndReason::Released) => "Lease released",
        ActivityPreview::LeaseEnded(EndReason::Expired) => "Lease expired",
        ActivityPreview::LeaseEnded(EndReason::Removed) => "Lease lost after membership removal",
        ActivityPreview::LeaseEnded(EndReason::Forced) => "Lease ended by an operator",
        ActivityPreview::LeaseArbiterRemoved => "Lease lost after arbiter removal",
        ActivityPreview::LeaseExpiredLocally => "Lease expired by the local clock",
        ActivityPreview::QuorumLeaseEnded => "Quorum lease ended",
        ActivityPreview::QuorumLeaseFenced => "Quorum lease fenced by an electorate change",
    })
}
