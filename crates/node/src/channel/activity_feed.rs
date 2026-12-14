//! Selects activity events and folds reaction toggles in one channel.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, Card, ContractOp, Decision, MsgId, QuorumClaim, QuorumKind, QuorumOp};

use super::social::ReactionFold;
use super::{Channel, Reader};
use crate::{ActivityEntry, ActivityKind, ActivityOrder, ActivityPreview, ActivityReaction};

struct TaskUpdate {
    authored: u64,
    ending: bool,
    row: ActivityEntry,
}

#[derive(Default)]
struct QuorumEvents {
    ballots: BTreeSet<MsgId>,
    lease_ends: BTreeMap<MsgId, ActivityPreview>,
}

pub(super) fn feed_candidate(body: &Body, tagged: bool) -> bool {
    match body {
        Body::Chat {
            reply_to: Some(_), ..
        } => tagged,
        Body::Chat { content, .. } | Body::Forward { content, .. } => {
            tagged && !content.mentions.is_empty()
        }
        Body::Card(_)
        | Body::Request { .. }
        | Body::Progress { .. }
        | Body::Result { .. }
        | Body::Cancel { .. }
        | Body::Reaction { .. }
        | Body::Contract(ContractOp::End { .. } | ContractOp::Grant { .. }) => true,
        Body::Quorum(op) => matches!(
            **op,
            QuorumOp::Declare { .. } | QuorumOp::Propose(_) | QuorumOp::Certificate { .. }
        ),
        _ => false,
    }
}

impl Channel {
    fn prepare_feed(&mut self, reader: &PublicKey, registry: &Registry) {
        let Some(view) = self.views.get(reader) else {
            return;
        };
        if view.feed.is_some() {
            return;
        }
        let order = &self.order;
        let streams = std::iter::once((&view.order, false))
            .chain(view.tagged.values().map(|entries| (entries, true)));
        let ids: Vec<_> = streams
            .flat_map(|(entries, tagged)| {
                entries.iter().enumerate().map(move |(position, arrival)| {
                    (
                        order[*arrival as usize].clone(),
                        position as u64 + 1,
                        tagged,
                    )
                })
            })
            .collect();
        let mut candidates = BTreeMap::new();
        for (id, position, tagged) in ids {
            if self
                .body_for(reader, &id, registry)
                .is_some_and(|body| feed_candidate(&body, tagged))
            {
                candidates.insert(id, position);
            }
        }
        self.views.get_mut(reader).expect("reader view").feed = Some(candidates);
    }

    pub(crate) fn feed(
        &mut self,
        reader: Reader<'_>,
        now_ms: u64,
        registry: &Registry,
    ) -> Vec<ActivityEntry> {
        self.refresh_addressed(reader, registry);
        self.prepare_feed(reader.identity, registry);
        let Some(view) = self.views.get(reader.identity) else {
            return Vec::new();
        };
        let mut candidates = view.feed.clone().unwrap_or_default();
        for &position in &view.addressed.positions {
            candidates.insert(
                self.order[view.order[position] as usize].clone(),
                position as u64 + 1,
            );
        }
        let votes_and_leases = self.feed_quorum(reader, now_ms, registry);
        let lease_events = self.feed_arbiter(reader, now_ms, registry);
        let mut events = Vec::new();
        let mut cards = BTreeMap::<PublicKey, (u64, Arc<Card>)>::new();
        let mut decided = BTreeMap::<MsgId, ActivityEntry>::new();
        let mut reactions = ReactionFold::<MsgId, (bool, ActivityEntry)>::new();
        let mut task_updates = BTreeMap::<MsgId, Vec<TaskUpdate>>::new();
        for (id, position) in candidates {
            let Some(body) = self.feed_body(reader, &id, registry) else {
                continue;
            };
            let envelope = self.entries[&id].envelope.clone();
            let explicit = envelope.addresses(&body, reader.identity, reader.owner);
            let mut target = id.clone();
            let mut sub = envelope.sub.clone();
            let mut preview = ActivityPreview::Text(
                body.content()
                    .map_or_else(String::new, |content| content.text.clone()),
            );
            if let Body::Card(card) = body {
                if cards
                    .get(&envelope.author)
                    .is_none_or(|(seq, _)| *seq < envelope.seq)
                {
                    cards.insert(envelope.author.clone(), (envelope.seq, Arc::new(card)));
                }
                continue;
            }
            let category = match &body {
                Body::Reaction {
                    target,
                    emoji,
                    active,
                } => {
                    if envelope.author == *reader.identity
                        || !self.written_by(target, reader.identity)
                        || self.entries[target].envelope.sub != sub
                    {
                        continue;
                    }
                    let Some(target_body) = self.feed_body(reader, target, registry) else {
                        continue;
                    };
                    let Some(content) = target_body.content() else {
                        continue;
                    };
                    let text = ActivityPreview::Text(content.text.clone());
                    reactions.offer(
                        target.clone(),
                        emoji,
                        &envelope.author,
                        envelope.seq,
                        |emoji| {
                            let mut row = self.feed_row(
                                &id,
                                target.clone(),
                                sub,
                                ActivityKind::Reaction,
                                text,
                            );
                            row.reaction = Some(ActivityReaction {
                                emoji: emoji.to_owned(),
                                events: Vec::new(),
                            });
                            row.read_position = Some((row.sub.clone(), position));
                            (*active, row)
                        },
                    );
                    continue;
                }
                Body::Request { .. } if explicit && sub.is_none() => ActivityKind::Task,
                Body::Progress { task, .. } | Body::Result { task, .. } | Body::Cancel { task }
                    if self.written_by(task, reader.identity)
                        && self.entries[task].envelope.sub == sub
                        && matches!(
                            self.feed_body(reader, task, registry),
                            Some(Body::Request { .. })
                        ) =>
                {
                    if matches!(body, Body::Cancel { .. }) {
                        if envelope.author != *reader.identity {
                            continue;
                        }
                        preview = ActivityPreview::TaskCanceled;
                    }
                    let mut row = self.feed_row(&id, target, sub, ActivityKind::Task, preview);
                    row.read_position = Some((row.sub.clone(), position));
                    task_updates
                        .entry(task.clone())
                        .or_default()
                        .push(TaskUpdate {
                            authored: envelope.timestamp_ms,
                            ending: !matches!(body, Body::Progress { .. }),
                            row,
                        });
                    continue;
                }
                Body::SubMention {
                    sub: stream,
                    source,
                    ..
                } if explicit => {
                    target = source.clone();
                    sub = Some(stream.clone());
                    if self.entry(source).is_some_and(|entry| {
                        entry.envelope.author != envelope.author || entry.envelope.sub != sub
                    }) {
                        continue;
                    }
                    let source_body = self.feed_body(reader, source, registry);
                    if source_body.as_ref().is_some_and(|body| {
                        !envelope.addresses(body, reader.identity, reader.owner)
                    }) {
                        continue;
                    }
                    preview = source_body
                        .as_ref()
                        .and_then(Body::content)
                        .map_or(ActivityPreview::SubchannelMention, |content| {
                            ActivityPreview::Text(content.text.clone())
                        });
                    if matches!(source_body, Some(Body::Request { .. })) {
                        ActivityKind::Task
                    } else {
                        ActivityKind::Mention
                    }
                }
                Body::Contract(_) if lease_events.contains_key(&id) => {
                    let (grant, label) = lease_events[&id].clone();
                    let mut row = self.feed_row(&id, target, sub, ActivityKind::Task, label);
                    row.order.event = grant;
                    row.individually_unread = true;
                    events.push(row);
                    continue;
                }
                Body::Quorum(op)
                    if matches!(**op, QuorumOp::Declare { .. })
                        && votes_and_leases.ballots.contains(&id) =>
                {
                    if let QuorumOp::Declare { declaration, .. } = &**op {
                        preview = ActivityPreview::Text(declaration.name.clone());
                    }
                    ActivityKind::Task
                }
                Body::Quorum(op)
                    if matches!(**op, QuorumOp::Propose(_) | QuorumOp::Certificate { .. }) =>
                {
                    let (QuorumOp::Propose(proposal) | QuorumOp::Certificate { proposal, .. }) =
                        &**op
                    else {
                        continue;
                    };
                    if let Ok(decision) = proposal.id(registry)
                        && let Some(label) = votes_and_leases.lease_ends.get(&decision)
                    {
                        let mut row =
                            self.feed_row(&id, target, sub, ActivityKind::Task, label.clone());
                        row.order.event = decision.clone();
                        row.individually_unread = true;
                        if decided.get(&decision).is_none_or(|held| {
                            (&row.order, &row.target) < (&held.order, &held.target)
                        }) {
                            decided.insert(decision, row);
                        }
                    }
                    continue;
                }
                _ if explicit && self.is_direct() => ActivityKind::Direct,
                // A tagged explicit mention arrives via its signed main-stream notice.
                _ if explicit && sub.is_some() => continue,
                _ if explicit && matches!(body, Body::Chat { .. } | Body::Forward { .. }) => {
                    ActivityKind::Mention
                }
                _ if self.thread_addresses(&reader, &id, &body, registry) => ActivityKind::Thread,
                _ => continue,
            };
            let read_position = if target == id {
                Some((sub.clone(), position))
            } else {
                let source_position = self.views[reader.identity]
                    .feed
                    .as_ref()
                    .and_then(|index| index.get(&target))
                    .copied();
                Some(source_position.map_or((None, position), |position| (sub.clone(), position)))
            };
            let mut row = self.feed_row(&id, target, sub, category, preview);
            row.read_position = read_position;
            row.individually_unread = votes_and_leases.ballots.contains(&id);
            events.push(row);
        }
        let mut grouped = BTreeMap::<_, (Vec<ActivityOrder>, ActivityEntry)>::new();
        for ((target, emoji, _), (active, row)) in reactions.into_latest() {
            if !active {
                continue;
            }
            let group = grouped
                .entry((target, emoji))
                .or_insert_with(|| (Vec::new(), row.clone()));
            group.0.push(row.order.clone());
            if group.1.order < row.order {
                group.1 = row;
            }
        }
        events.extend(grouped.into_values().map(|(sources, mut row)| {
            row.reaction.as_mut().expect("reaction row").events = sources;
            row
        }));
        events.extend(decided.into_values());
        for mut updates in task_updates.into_values() {
            updates.sort_unstable_by(|left, right| {
                (left.authored, &left.row.order.event)
                    .cmp(&(right.authored, &right.row.order.event))
            });
            for update in updates {
                events.push(update.row);
                if update.ending {
                    break;
                }
            }
        }
        for row in &mut events {
            row.author_card = cards.get(&row.author).map(|(_, card)| Arc::clone(card));
            row.owner_card = cards.get(&row.owner).map(|(_, card)| Arc::clone(card));
        }
        events
    }

    fn feed_body(&mut self, reader: Reader<'_>, id: &MsgId, registry: &Registry) -> Option<Body> {
        let envelope = self.entry(id)?.envelope.clone();
        if !self.is_valid(id)
            || envelope.sub.as_ref().is_some_and(|sub| {
                !self
                    .subchannels(reader.identity, registry)
                    .contains_key(sub)
            })
        {
            return None;
        }
        let body = self.body_for(reader.identity, id, registry)?;
        let (_, kind) = self.principal_for(&envelope, id);
        self.visible_hops(&reader, &envelope, &body, kind, registry)?;
        Some(body)
    }

    fn written_by(&self, id: &MsgId, author: &PublicKey) -> bool {
        self.entry(id)
            .is_some_and(|entry| entry.envelope.author == *author)
    }

    fn feed_row(
        &mut self,
        event: &MsgId,
        target: MsgId,
        sub: Option<MsgId>,
        kind: ActivityKind,
        preview: ActivityPreview,
    ) -> ActivityEntry {
        let entry = &self.entries[event];
        let envelope = Arc::clone(&entry.envelope);
        let order = ActivityOrder {
            local: entry.arrived_ms.is_some(),
            timestamp_ms: entry.arrived_ms.unwrap_or(envelope.timestamp_ms),
            event: event.clone(),
        };
        let (owner, participant_kind) = self.principal_for(&envelope, event);
        ActivityEntry {
            order,
            kind,
            channel: self.id.clone(),
            target,
            sub,
            author: envelope.author.clone(),
            owner,
            author_card: None,
            owner_card: None,
            participant_kind,
            read_position: None,
            preview,
            reaction: None,
            individually_unread: false,
        }
    }

    fn feed_arbiter(
        &mut self,
        reader: Reader<'_>,
        now_ms: u64,
        registry: &Registry,
    ) -> BTreeMap<MsgId, (MsgId, ActivityPreview)> {
        let mut events = BTreeMap::new();
        let contracts =
            self.resolve_contracts(reader.identity, registry, &mut |end, lease, reason| {
                if lease.holder == *reader.identity {
                    let label = ActivityPreview::LeaseEnded(reason);
                    events.insert(end.clone(), (lease.grant.clone(), label));
                }
            });
        for contract in contracts {
            for lease in contract.tokens.values().flat_map(|token| &token.leases) {
                if lease.holder != *reader.identity {
                    continue;
                }
                let label = if !contract.arbiter_present {
                    ActivityPreview::LeaseArbiterRemoved
                } else if lease.deadline_ms <= now_ms {
                    ActivityPreview::LeaseExpiredLocally
                } else {
                    continue;
                };
                events.insert(lease.grant.clone(), (lease.grant.clone(), label));
            }
        }
        events
    }

    fn feed_quorum(
        &mut self,
        reader: Reader<'_>,
        now_ms: u64,
        registry: &Registry,
    ) -> QuorumEvents {
        let mut activities = QuorumEvents::default();
        for evaluation in self.quorum_state(reader.identity, registry) {
            let state = evaluation.state;
            if let QuorumKind::Vote { deadline_ms } = state.declaration.kind
                && state.outcome.is_none()
                && deadline_ms > now_ms
                && evaluation.voters.get(reader.identity) == Some(reader.owner)
                && !evaluation
                    .owner_claims
                    .get(reader.owner)
                    .is_some_and(|claims| {
                        claims
                            .iter()
                            .any(|claim| matches!(claim, QuorumClaim::Ballot { .. }))
                    })
            {
                activities.ballots.insert(state.id);
                continue;
            }
            let mut granted = BTreeSet::new();
            for decision in state.final_decisions {
                match &decision.proposal.decision {
                    Decision::Grant { holder, .. } if holder == reader.identity => {
                        granted.insert(decision.id);
                    }
                    Decision::End { grant, .. } if granted.remove(grant) => {
                        activities
                            .lease_ends
                            .insert(decision.id, ActivityPreview::QuorumLeaseEnded);
                    }
                    Decision::Reconfigure { .. } if !granted.is_empty() => {
                        granted.clear();
                        activities
                            .lease_ends
                            .insert(decision.id, ActivityPreview::QuorumLeaseFenced);
                    }
                    _ => {}
                }
            }
        }
        activities
    }
}
