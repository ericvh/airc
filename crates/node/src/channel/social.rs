//! Derived indexes of replies and reactions in each readable stream.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, Card, MentionTarget, MsgId, normalize_reaction_emoji};

use super::{Channel, Positioned, Reader};

/// What a card changed for a reader, against its author's earlier card in
/// the channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CardChange {
    /// The author's first readable card in the channel. A participant
    /// can publish it long after joining.
    First,
    /// The card replaced one of this display name with another.
    Renamed(String),
    /// The card keeps the display name of the one it replaced. It is not
    /// counted as unread.
    Unchanged,
}
use crate::{Activity, Reaction};

/// The latest toggle of each reaction: one per scope, emoji under
/// [`normalize_reaction_emoji`], and author. Of two toggles by one author,
/// the one with the higher log sequence holds; on an equal sequence the
/// later offer holds.
pub(super) struct ReactionFold<S, V> {
    latest: BTreeMap<(S, String, PublicKey), (u64, V)>,
}

impl<S: Ord, V> ReactionFold<S, V> {
    pub(super) fn new() -> Self {
        Self {
            latest: BTreeMap::new(),
        }
    }

    /// Offers a toggle of `emoji` by `author` at log sequence `seq`.
    /// `value` receives the normalized emoji and runs only when the toggle
    /// replaces the held one.
    pub(super) fn offer(
        &mut self,
        scope: S,
        emoji: &str,
        author: &PublicKey,
        seq: u64,
        value: impl FnOnce(&str) -> V,
    ) {
        let emoji = normalize_reaction_emoji(emoji);
        let key = (scope, emoji, author.clone());
        if self.latest.get(&key).is_none_or(|(held, _)| seq >= *held) {
            let value = value(&key.1);
            self.latest.insert(key, (seq, value));
        }
    }

    /// The held toggles in order of scope, emoji, and author.
    pub(super) fn into_latest(self) -> impl Iterator<Item = ((S, String, PublicKey), V)> {
        self.latest
            .into_iter()
            .map(|(key, (_, value))| (key, value))
    }
}

#[derive(Default)]
pub(super) struct Index {
    through: usize,
    parents: BTreeMap<MsgId, (MsgId, usize)>,
    children: BTreeMap<MsgId, Vec<(usize, MsgId)>>,
    own_replies: Vec<(usize, MsgId)>,
    reactions: BTreeMap<MsgId, Vec<MsgId>>,
}

impl Channel {
    pub(crate) fn visible_parent(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
    ) -> bool {
        self.social_body(reader, sub, id, registry)
            .is_some_and(|body| {
                !matches!(
                    body,
                    Body::Reaction { .. }
                        | Body::BlobChunk(_)
                        | Body::Edit { .. }
                        | Body::Retract { .. }
                )
            })
            || (self
                .entry(id)
                .is_some_and(|entry| entry.envelope.sub.as_ref() == sub)
                && self.placeholder(reader, sub, id, registry).is_some())
    }

    fn social_body(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Body> {
        if self.entry(id)?.envelope.sub.as_ref() != sub || !self.is_valid(id) {
            return None;
        }
        let body = self.body_for(reader.identity, id, registry)?;
        if reader.agent {
            let envelope = self.entries[id].envelope.clone();
            let (_, kind) = self.principal_for(&envelope, id);
            self.visible_hops(reader, &envelope, &body, kind, registry)?;
        }
        Some(body)
    }

    fn refresh_index(&mut self, identity: &PublicKey, sub: Option<&MsgId>, registry: &Registry) {
        let Some(view) = self.views.get(identity) else {
            return;
        };
        let key = sub.cloned();
        let stream = view.stream(sub, &self.order);
        let through = view.social.get(&key).map_or(0, |index| index.through);
        if through == stream.len() {
            return;
        }
        let additions = stream.range(through..stream.len()).to_vec();
        let mut index = self
            .views
            .get_mut(identity)
            .unwrap()
            .social
            .remove(&key)
            .unwrap_or_default();
        for (offset, id) in additions.into_iter().enumerate() {
            match self.body_for(identity, &id, registry) {
                Some(Body::Chat {
                    reply_to: Some(parent),
                    ..
                }) => {
                    let position = through + offset;
                    index.parents.insert(id.clone(), (parent.clone(), position));
                    if self.entries[&id].envelope.author == *identity {
                        index.own_replies.push((position, id.clone()));
                    }
                    index
                        .children
                        .entry(parent)
                        .or_default()
                        .push((position, id));
                }
                Some(Body::Reaction { target, .. }) => {
                    index.reactions.entry(target).or_default().push(id);
                }
                _ => {}
            }
            index.through += 1;
        }
        self.views
            .get_mut(identity)
            .unwrap()
            .social
            .insert(key, index);
    }

    pub(crate) fn root(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        message: &MsgId,
        registry: &Registry,
    ) -> MsgId {
        self.refresh_index(reader.identity, sub, registry);
        let stream = sub.cloned();
        let mut root = message.clone();
        while let Some(parent) = self
            .views
            .get(reader.identity)
            .and_then(|view| view.social.get(&stream))
            .and_then(|index| index.parents.get(&root))
            .map(|(parent, _)| parent.clone())
        {
            if !self.visible_parent(reader, sub, &parent, registry) {
                break;
            }
            root = parent;
        }
        root
    }

    pub(crate) fn reply_positions(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        root: &MsgId,
        registry: &Registry,
    ) -> Vec<(usize, MsgId)> {
        self.refresh_index(reader.identity, sub, registry);
        let key = sub.cloned();
        let mut pending = vec![root.clone()];
        let mut positions = Vec::new();
        while let Some(parent) = pending.pop() {
            let children = self
                .views
                .get(reader.identity)
                .and_then(|view| view.social.get(&key))
                .and_then(|index| index.children.get(&parent))
                .cloned()
                .unwrap_or_default();
            for (position, child) in children {
                if self.visible_parent(reader, sub, &child, registry) {
                    pending.push(child.clone());
                    positions.push((position, child));
                }
            }
        }
        positions.sort_unstable_by_key(|(position, _)| *position);
        positions
    }

    pub(crate) fn activity(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        message: &MsgId,
        registry: &Registry,
        include: &mut Option<&mut dyn FnMut(crate::SocialActor<'_>) -> bool>,
    ) -> Activity {
        let root = self.root(reader, sub, message, registry);
        let mut positions = if root == *message {
            self.reply_positions(reader, sub, message, registry)
        } else {
            Vec::new()
        };
        if let Some(include) = include.as_deref_mut() {
            positions.retain(|(_, id)| self.include_actor(id, include));
        }
        let mut last_reply_ms = None;
        let mut seen = BTreeSet::new();
        let mut participants = Vec::new();
        for (_, id) in positions.iter().rev() {
            let Some(entry) = self.entry(id) else {
                continue;
            };
            last_reply_ms = last_reply_ms.max(Some(entry.envelope.timestamp_ms));
            let author = &entry.envelope.author;
            if participants.len() < 4 && seen.insert(author.clone()) {
                participants.push(author.clone());
            }
        }

        let reacts_to_content = self
            .body_for(reader.identity, message, registry)
            .is_some_and(|body| body.content().is_some());
        let ids = self
            .views
            .get(reader.identity)
            .and_then(|view| view.social.get(&sub.cloned()))
            .and_then(|index| index.reactions.get(message))
            .filter(|_| reacts_to_content)
            .cloned()
            .unwrap_or_default();
        let mut latest = ReactionFold::new();
        for id in ids {
            if let Some(include) = include.as_deref_mut()
                && !self.include_actor(&id, include)
            {
                continue;
            }
            let Some(Body::Reaction { emoji, active, .. }) =
                self.social_body(reader, sub, &id, registry)
            else {
                continue;
            };
            let envelope = &self.entries[&id].envelope;
            latest.offer((), &emoji, &envelope.author, envelope.seq, |_| active);
        }
        let mut reactions = BTreeMap::new();
        for (((), emoji, author), active) in latest.into_latest() {
            if active {
                let item = reactions.entry(emoji.clone()).or_insert(Reaction {
                    emoji,
                    count: 0,
                    reactors: Vec::new(),
                    mine: false,
                });
                item.count += 1;
                item.mine |= author == *reader.identity;
                if item.reactors.len() < 4 {
                    item.reactors.push(author);
                }
            }
        }
        let watched = (self.direct.is_none() && reacts_to_content)
            .then(|| self.watching(reader, sub, &root, None, registry));
        Activity {
            message: message.clone(),
            watched,
            root: (root != *message).then_some(root),
            replies: positions.len(),
            last_reply_ms,
            participants,
            reactions: reactions.into_values().collect(),
        }
    }

    fn include_actor(
        &mut self,
        id: &MsgId,
        include: &mut dyn FnMut(crate::SocialActor<'_>) -> bool,
    ) -> bool {
        let Some(entry) = self.entry(id) else {
            return false;
        };
        let envelope = std::sync::Arc::clone(&entry.envelope);
        let Some((owner, _)) = self.principal(id) else {
            return false;
        };
        let issuer = self.entry_issuer(&envelope);
        include(crate::SocialActor {
            author: &envelope.author,
            owner: &owner,
            issuer: issuer.as_ref(),
        })
    }

    /// Whether the reply `id` addresses the reader through its thread: the
    /// reader watches the thread and did not write the reply. Entries of a
    /// direct channel and entries that are no reply address nobody this
    /// way.
    pub(crate) fn thread_addresses(
        &mut self,
        reader: &Reader<'_>,
        id: &MsgId,
        body: &Body,
        registry: &Registry,
    ) -> bool {
        if self.direct.is_some()
            || !matches!(
                body,
                Body::Chat {
                    reply_to: Some(_),
                    ..
                }
            )
        {
            return false;
        }
        let Some(envelope) = self.entry(id).map(|entry| &entry.envelope) else {
            return false;
        };
        if envelope.author == *reader.identity {
            return false;
        }
        let sub = envelope.sub.clone();
        let root = self.root(reader, sub.as_ref(), id, registry);
        root != *id && self.watching(reader, sub.as_ref(), &root, Some(id), registry)
    }

    /// Whether the reader watches the thread that starts with `root`.
    ///
    /// The reader's own choice decides. Without one, the thread is watched
    /// by the author of its first message, by an identity that message
    /// mentions by key or by owner, and by an identity that replied in it:
    /// before the reply `before`, or at all without one.
    pub(crate) fn watching(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        root: &MsgId,
        before: Option<&MsgId>,
        registry: &Registry,
    ) -> bool {
        if let Some(choice) = self.watch_choice(reader.identity, root) {
            return choice;
        }
        if self
            .entry(root)
            .is_some_and(|entry| entry.envelope.author == *reader.identity)
        {
            return true;
        }
        let named = self
            .body_for(reader.identity, root, registry)
            .is_some_and(|body| {
                body.content().is_some_and(|content| {
                    content
                        .mentions
                        .iter()
                        .any(|mention| match &mention.target {
                            MentionTarget::Identity(key) => key == reader.identity,
                            MentionTarget::Owner(key) => key == reader.owner,
                            MentionTarget::Everyone => false,
                        })
                })
            });
        if named {
            return true;
        }
        self.refresh_index(reader.identity, sub, registry);
        let Some(index) = self
            .views
            .get(reader.identity)
            .and_then(|view| view.social.get(&sub.cloned()))
        else {
            return false;
        };
        let own = before.and_then(|id| index.parents.get(id)).map_or(
            index.own_replies.as_slice(),
            |(_, before)| {
                let end = index
                    .own_replies
                    .partition_point(|(position, _)| position < before);
                &index.own_replies[..end]
            },
        );
        let candidates: Vec<_> = own.iter().map(|(_, id)| id.clone()).collect();
        candidates.iter().any(|reply| {
            reply != root
                && self.visible_parent(reader, sub, reply, registry)
                && self.root(reader, sub, reply, registry) == *root
        })
    }

    /// The identity's own choice for the thread that starts with `root`.
    pub(crate) fn watch_choice(&self, identity: &PublicKey, root: &MsgId) -> Option<bool> {
        self.watches.get(identity)?.get(root).copied()
    }

    /// Sets or clears the identity's choice for a thread.
    pub(crate) fn set_watch(&mut self, identity: &PublicKey, root: MsgId, choice: Option<bool>) {
        let watches = self.watches.entry(identity.clone()).or_default();
        match choice {
            Some(choice) => {
                watches.insert(root, choice);
            }
            None => {
                watches.remove(&root);
            }
        }
    }

    /// Every choice the identity made, by the thread's first message.
    pub(crate) fn watches(&self, identity: &PublicKey) -> BTreeMap<MsgId, bool> {
        self.watches.get(identity).cloned().unwrap_or_default()
    }

    pub(crate) fn latest_card(
        &mut self,
        reader: Reader<'_>,
        author: &PublicKey,
        registry: &Registry,
    ) -> Option<(Card, u64)> {
        self.card_in(reader, author, ..=u64::MAX, registry)
    }

    /// What `card`, written by `author` at `seq` of their log, changed,
    /// against their latest readable main-stream card below `seq`.
    pub(crate) fn card_change(
        &mut self,
        reader: Reader<'_>,
        author: &PublicKey,
        seq: u64,
        card: &Card,
        registry: &Registry,
    ) -> CardChange {
        match self.card_in(reader, author, ..seq, registry) {
            None => CardChange::First,
            Some((previous, _)) if previous.display_name == card.display_name => {
                CardChange::Unchanged
            }
            Some((previous, _)) => CardChange::Renamed(previous.display_name),
        }
    }

    /// The latest readable main-stream card of `author` whose position in
    /// their log is in `seqs`, with the timestamp its author gave it.
    fn card_in(
        &mut self,
        reader: Reader<'_>,
        author: &PublicKey,
        seqs: impl std::ops::RangeBounds<u64>,
        registry: &Registry,
    ) -> Option<(Card, u64)> {
        use std::ops::Bound;
        let view = self.views.get(reader.identity)?;
        let end = match seqs.end_bound() {
            Bound::Included(&seq) => Bound::Included((author.clone(), seq)),
            Bound::Excluded(&seq) => Bound::Excluded((author.clone(), seq)),
            Bound::Unbounded => Bound::Included((author.clone(), u64::MAX)),
        };
        let entries: Vec<_> = self
            .slots()
            .range((Bound::Included((author.clone(), 0)), end))
            .rev()
            .map(|(_, id)| id)
            .filter(|id| {
                let entry = &self.entries[id];
                (entry.envelope.is_sealed_control() || matches!(entry.envelope.body, Body::Card(_)))
                    && entry.envelope.sub.is_none()
                    && view.sees(entry)
            })
            .cloned()
            .collect();
        entries.into_iter().find_map(|id| {
            if !self.is_valid(&id) {
                return None;
            }
            let body = self.body_for(reader.identity, &id, registry)?;
            let Body::Card(_) = body else {
                return None;
            };
            let envelope = self.entries[&id].envelope.clone();
            let (_, kind) = self.principal_for(&envelope, &id);
            self.visible_hops(&reader, &envelope, &body, kind, registry)?;
            match body {
                Body::Card(card) => Some((card, envelope.timestamp_ms)),
                _ => unreachable!("filtered to a card"),
            }
        })
    }

    /// The latest status entry of each author, by the author's log, with
    /// its read position. Arrival order does not matter.
    pub(crate) fn statuses(&mut self, reader: &PublicKey, registry: &Registry) -> Vec<Positioned> {
        let count = self.views.get(reader).map_or(0, |view| view.order.len());
        let mut latest: BTreeMap<PublicKey, (u64, Positioned)> = BTreeMap::new();
        for index in 0..count {
            // Validity and bodies leave the reader's view unchanged.
            let id = self.order[self.views[reader].order[index] as usize].clone();
            if !self.is_valid(&id) {
                continue;
            }
            let Some(body @ Body::Status(_)) = self.body_for(reader, &id, registry) else {
                continue;
            };
            let envelope = &self.entries[&id].envelope;
            if latest
                .get(&envelope.author)
                .is_some_and(|(seq, _)| *seq > envelope.seq)
            {
                continue;
            }
            latest.insert(
                envelope.author.clone(),
                (
                    envelope.seq,
                    // A status is never edited, and a readable body has no
                    // retraction that holds.
                    Positioned {
                        position: index as u64 + 1,
                        id,
                        body,
                        hops: 0,
                        revision: crate::Revision::default(),
                        principal: None,
                    },
                ),
            );
        }
        latest.into_values().map(|(_, entry)| entry).collect()
    }

    pub(crate) fn positioned_thread(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        positions: impl Iterator<Item = usize>,
        registry: &Registry,
    ) -> Vec<Positioned> {
        self.read_positions(reader, sub, positions, usize::MAX, registry, false)
    }
}
