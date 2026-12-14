//! The entries a local identity can read and their positions in its streams.

use std::collections::BTreeSet;
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    Body, Envelope, EpochKeys, MsgId, ParticipantKind, Role, Sealed, Verified, verify_chain,
};

use super::{Channel, Locals, MAX_OPENED, Revision, View};

#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    pub identity: &'a PublicKey,
    pub owner: &'a PublicKey,
    pub agent: bool,
}

/// An entry as a read returns it.
pub(crate) struct Positioned {
    /// Position in the reader's stream, from 1.
    pub position: u64,
    pub id: MsgId,
    /// The readable body with the text of its effective revision, or the
    /// placeholder of a retracted entry.
    pub body: Body,
    pub hops: u8,
    /// How edits and a retraction changed the entry for the reader.
    pub revision: Revision,
    /// The author's owner and asserted kind, where the read looked them
    /// up: [`Channel::item`] then does not look them up again.
    pub principal: Option<(PublicKey, Option<ParticipantKind>)>,
}

/// What [`Channel::readable`] returns for an entry a read includes.
type Readable = (
    Body,
    u8,
    Revision,
    Option<(PublicKey, Option<ParticipantKind>)>,
);

pub(crate) enum ReadOrder {
    After(u64),
    Before(Option<u64>),
    TopAfter(u64),
    TopBefore(Option<u64>),
}

/// Whether the hop count of an entry with `body`, by an author of `kind`,
/// is its author's claim: [`Channel::visible_hops`] reads no other entry.
fn claimed_hops(body: &Body, kind: Option<ParticipantKind>) -> bool {
    !matches!(body, Body::Subchannel(_) | Body::SubMention { .. })
        && kind != Some(ParticipantKind::Agent)
}

/// Whether each position of a stream counts as unread, as far as known: one
/// byte per position, unknown until counted.
#[derive(Default)]
pub(super) struct Counted(Vec<u8>);

impl Counted {
    const NO: u8 = 1;
    const YES: u8 = 2;

    fn get(&self, position: usize) -> Option<bool> {
        match self.0.get(position) {
            Some(&Self::NO) => Some(false),
            Some(&Self::YES) => Some(true),
            _ => None,
        }
    }

    fn set(&mut self, position: usize, counts: bool) {
        if self.0.len() <= position {
            self.0.resize(position + 1, 0);
        }
        self.0[position] = if counts { Self::YES } else { Self::NO };
    }
}

impl View {
    /// Forgets what counts as unread: a change can alter an entry's
    /// validity, revision or visibility.
    pub(super) fn forget_counted(&mut self) {
        self.counted = Counted::default();
        self.tagged_counted.clear();
    }

    fn counted(&mut self, sub: Option<&MsgId>) -> &mut Counted {
        match sub {
            Some(sub) => self.tagged_counted.entry(sub.clone()).or_default(),
            None => &mut self.counted,
        }
    }

    /// A stream's arrival indices.
    pub(super) fn positions(&self, sub: Option<&MsgId>) -> &[u32] {
        match sub {
            Some(sub) => self.tagged.get(sub).map_or(&[], Vec::as_slice),
            None => &self.order,
        }
    }

    /// A stream as entry IDs, resolved against the replica's arrival
    /// `order`.
    pub(super) fn stream<'a>(&'a self, sub: Option<&MsgId>, order: &'a [MsgId]) -> Ids<'a> {
        Ids {
            positions: self.positions(sub),
            order,
        }
    }

    /// Whether the view holds `entry`.
    pub(super) fn sees(&self, entry: &super::Entry) -> bool {
        u32::try_from(entry.arrival).is_ok_and(|arrival| self.seen.contains(arrival))
    }

    /// Adds `entry` to the entries the view holds.
    fn see(&mut self, entry: &super::Entry) {
        if let Ok(arrival) = u32::try_from(entry.arrival) {
            self.seen.insert(arrival);
        }
    }
}

/// A view's stream as entry IDs: its arrival indices resolved against the
/// replica's arrival order, which only grows.
#[derive(Clone, Copy)]
pub(super) struct Ids<'a> {
    positions: &'a [u32],
    order: &'a [MsgId],
}

impl<'a> Ids<'a> {
    pub(super) fn len(self) -> usize {
        self.positions.len()
    }

    /// The ID at stream position `index`, counted from 0.
    pub(super) fn get(self, index: usize) -> Option<&'a MsgId> {
        self.order
            .get(usize::try_from(*self.positions.get(index)?).ok()?)
    }

    /// The IDs in stream order.
    pub(super) fn iter(self) -> impl DoubleEndedIterator<Item = &'a MsgId> + ExactSizeIterator {
        let order = self.order;
        self.positions
            .iter()
            .map(move |arrival| &order[*arrival as usize])
    }

    /// The positions within `range`, clamped to the stream.
    pub(super) fn range(self, range: std::ops::Range<usize>) -> Ids<'a> {
        let end = range.end.min(self.positions.len());
        Ids {
            positions: &self.positions[range.start.min(end)..end],
            order: self.order,
        }
    }

    pub(super) fn to_vec(self) -> Vec<MsgId> {
        self.iter().cloned().collect()
    }
}

impl Channel {
    /// Hops of entry `id` as local identity `reader` can establish them:
    /// the author's claim, raised to what the chain of answered entries
    /// implies where their authors are known to be agents.
    ///
    /// In a direct channel no kind is known and the claims alone count.
    pub fn hops(&mut self, reader: &PublicKey, id: &MsgId, registry: &Registry) -> u8 {
        // Walk towards the start of the chain, no further than can matter.
        let mut chain: Vec<(u8, bool)> = Vec::new();
        let mut next = Some(id.clone());
        while let Some(current) = next.take() {
            let Some(entry) = self.entries.get(&current) else {
                break;
            };
            // The kind is the one recorded when the entry was written, so
            // that an agent removed since then still counts.
            let (author, auth, claim) = (
                entry.envelope.author.clone(),
                entry.envelope.auth.clone(),
                entry.envelope.hops,
            );
            let agent = self
                .acl
                .state_at(&auth)
                .members
                .get(&author)
                .is_some_and(|member| member.kind == Some(ParticipantKind::Agent));
            chain.push((claim, agent));
            if !agent || chain.len() > usize::from(self.max_hops) + 1 {
                break;
            }
            next = self
                .body_for(reader, &current, registry)
                .and_then(|body| body.refers_to().cloned());
        }
        chain.iter().rev().fold(0u8, |answered, (claim, agent)| {
            let implied = if *agent {
                answered.saturating_add(1)
            } else {
                0
            };
            implied.max(*claim)
        })
    }

    /// Rebuilds the views of local identities whose keys changed without a
    /// new entry, as when keys of a closed channel arrive from its
    /// successor. Returns the streams that gained readable content.
    pub(crate) fn refresh_dirty(
        &mut self,
        locals: &Locals,
        registry: &Registry,
    ) -> BTreeSet<(PublicKey, Option<MsgId>)> {
        let mut readable = BTreeSet::new();
        if let Some(first) = self.order.first().cloned() {
            self.refresh(locals, &first, registry, &mut readable);
        }
        readable
    }

    /// Extends reader views at the same per-entry boundary used by journal replay.
    pub(super) fn refresh(
        &mut self,
        locals: &Locals,
        accepted: &MsgId,
        registry: &Registry,
        readable: &mut BTreeSet<(PublicKey, Option<MsgId>)>,
    ) {
        self.recheck_retractions(registry);
        for local in locals.keys() {
            // Every held entry, or only the accepted one. Reading a body
            // leaves the arrival order unchanged.
            let all = self.dirty.remove(local);
            let count = if all { self.order.len() } else { 1 };
            for index in 0..count {
                let id = if all {
                    self.order[index].clone()
                } else {
                    accepted.clone()
                };
                let seen = self
                    .views
                    .get(local)
                    .is_some_and(|v| v.sees(&self.entries[&id]));
                if seen && &id != accepted {
                    continue;
                }
                let Some(body) = self.body_for(local, &id, registry) else {
                    // A retracted entry keeps its position for a reader
                    // that holds its key, where a placeholder can show.
                    if !seen && self.keeps_retracted(local, &id) {
                        let entry = &self.entries[&id];
                        let sub = entry.envelope.sub.clone();
                        let view = self.views.entry(local.clone()).or_default();
                        view.see(entry);
                        let Ok(arrival) = u32::try_from(entry.arrival) else {
                            continue;
                        };
                        match sub {
                            Some(sub) => {
                                view.sub_addressed.queue(&sub, false);
                                view.tagged.entry(sub).or_default().push(arrival);
                            }
                            None => view.order.push(arrival),
                        }
                    }
                    continue;
                };
                {
                    let entry = &self.entries[&id];
                    let sub = &entry.envelope.sub;
                    let Ok(arrival) = u32::try_from(entry.arrival) else {
                        continue;
                    };
                    if !matches!(
                        body,
                        Body::BlobChunk(_) | Body::Reaction { .. } | Body::Status(_)
                    ) {
                        readable.insert((local.clone(), sub.clone()));
                    }
                    if seen {
                        // A refetched entry keeps its old stream position.
                        let view = self.views.get_mut(local).expect("reader view");
                        if super::activity_feed::feed_candidate(&body, sub.is_some()) {
                            view.feed = None;
                        }
                        view.social.remove(sub);
                        if let Some(sub) = sub {
                            view.sub_addressed.queue(sub, true);
                        } else {
                            view.addressed.dirty = true;
                        }
                        continue;
                    }
                    let view = self.views.entry(local.clone()).or_default();
                    view.see(entry);
                    if super::activity_feed::feed_candidate(&body, sub.is_some()) {
                        let position = view.positions(sub.as_ref()).len() as u64 + 1;
                        if let Some(feed) = &mut view.feed {
                            feed.insert(id.clone(), position);
                        }
                    }
                    // A retraction is a control entry of the main stream. It
                    // also takes a position in the sub-channel stream of a
                    // target the reader holds, so that readers of that
                    // stream learn of it.
                    if let Body::Retract { target, .. } = &body
                        && sub.is_none()
                        && let Some(held) = self.entries.get(target)
                        && view.sees(held)
                        && let Some(tagged) = held.envelope.sub.clone()
                    {
                        readable.insert((local.clone(), Some(tagged.clone())));
                        view.sub_addressed.queue(&tagged, false);
                        view.tagged.entry(tagged).or_default().push(arrival);
                    }
                    match body {
                        Body::BlobChunk(_) => continue,
                        Body::Contract(_) => view.contracts.push(id.clone()),
                        Body::Quorum(_) => view.quorum.push(id.clone()),
                        Body::Subchannel(_) => {
                            view.announcements.push(id.clone());
                            self.subchannel_cache.remove(local);
                        }
                        _ => {}
                    }
                    if let Some(sub) = sub {
                        view.sub_addressed.queue(sub, false);
                        view.tagged.entry(sub.clone()).or_default().push(arrival);
                    } else {
                        view.order.push(arrival);
                    }
                }
            }
        }
    }

    /// Body of an entry as readable by local identity `reader`: an ACL
    /// operation if the reader takes part in the channel, a sealed body if
    /// the reader holds its key and it decrypts to a valid body. A chat
    /// message has the text and mentions of its effective revision.
    pub(crate) fn body_for(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Body> {
        let body = self.raw_body(reader, id, registry)?;
        Some(self.revised(reader, id, body, registry).0)
    }

    /// [`Channel::body_for`] without edits applied.
    pub(super) fn raw_body(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Body> {
        if !self.archive_allows(id) {
            return None;
        }
        self.held_body(reader, id, registry)
    }

    /// Decodes an already authorized local recovery item.
    pub(super) fn held_body(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Body> {
        if self.revisions.holds_retraction_of(id) && self.is_retracted(id, registry) {
            return None;
        }
        let entry = self.entries.get(id)?;
        if !entry.holds_body() {
            return None;
        }
        let envelope = &entry.envelope;
        let Some(sealed) = envelope.body.sealed() else {
            let takes_part = match &self.direct {
                Some((a, b)) => reader == a || reader == b,
                None => {
                    let current = self.acl.current();
                    current.members.contains_key(reader) || current.cutoffs.contains_key(reader)
                }
            };
            return takes_part.then(|| self.entries[id].envelope.body.clone());
        };
        self.sealing_keys(reader, sealed)?;
        if let Some(body) = self.opened.get(id) {
            return Some(body.clone());
        }
        let full = self.full_envelope(id)?;
        let body = self.open_sealed_valid(reader, &full, registry)?;
        if self.note_body(id, &body, registry) {
            return None;
        }
        self.keep_opened(id, &body);
        Some(body)
    }

    /// Keeps a body that a reader may see, decrypted as entry `id`, so
    /// that it is not decrypted again, within [`MAX_OPENED`]. Attachment
    /// pieces are not kept.
    pub(super) fn keep_opened(&mut self, id: &MsgId, body: &Body) {
        if matches!(body, Body::BlobChunk(_)) {
            return;
        }
        self.opened.insert(id.clone(), body.clone());
        if self.opened.len() > MAX_OPENED {
            self.opened.pop_front();
        }
    }

    /// The keys of `reader` for the epoch of `sealed`, if they include the
    /// key of its chain.
    pub(super) fn sealing_keys(&self, reader: &PublicKey, sealed: &Sealed) -> Option<&EpochKeys> {
        let keys = self.keyring.get(reader)?.get(&sealed.epoch)?;
        keys.key(sealed.chain)?;
        Some(keys)
    }

    /// The body of sealed `envelope`, decrypted with the key of `reader`.
    /// Checked for nothing but decryption: the callers below add their
    /// checks.
    fn decrypt(
        &self,
        reader: &PublicKey,
        envelope: &Envelope,
        registry: &Registry,
    ) -> Option<Body> {
        let sealed = envelope.body.sealed()?;
        let keys = self.sealing_keys(reader, sealed)?;
        sealed.open(envelope.slot(), keys, registry).ok()
    }

    /// The body of sealed `envelope`, decrypted with the key of `reader`,
    /// that [`Envelope::opened`] accepts: of a kind the envelope's version
    /// allows. Not checked against channel state; see
    /// [`Channel::open_sealed_valid`].
    pub(super) fn open_sealed(
        &self,
        reader: &PublicKey,
        envelope: &Envelope,
        registry: &Registry,
    ) -> Option<Body> {
        let body = self.decrypt(reader, envelope, registry)?;
        envelope.opened(&body).is_ok().then_some(body)
    }

    /// The body of sealed `envelope`, decrypted with the key of `reader`,
    /// that a reader may see: [`Envelope::opened`] accepts it, a card's
    /// delegation chain verifies, and a sub-channel mention follows its
    /// source.
    pub(super) fn open_sealed_valid(
        &self,
        reader: &PublicKey,
        envelope: &Envelope,
        registry: &Registry,
    ) -> Option<Body> {
        let body = self.decrypt(reader, envelope, registry)?;
        self.valid_decrypted(envelope, &body, registry)
            .then_some(body)
    }

    pub(super) fn valid_decrypted(
        &self,
        envelope: &Envelope,
        body: &Body,
        registry: &Registry,
    ) -> bool {
        if envelope.opened(body).is_err() {
            return false;
        }
        match body {
            Body::Card(card) => verify_chain(
                &card.chain,
                &envelope.author,
                Some(&self.id),
                envelope.timestamp_ms,
                registry,
            )
            .is_ok_and(|owner| owner.kind.is_none_or(|kind| kind == card.kind)),
            Body::SubMention { source, .. } => envelope.prev.as_ref() == Some(source),
            _ => true,
        }
    }

    pub(super) fn visible_hops(
        &mut self,
        reader: &Reader<'_>,
        envelope: &Envelope,
        body: &Body,
        kind: Option<ParticipantKind>,
        registry: &Registry,
    ) -> Option<u8> {
        let hops = match body {
            Body::Subchannel(_) => {
                if self
                    .acl
                    .author_role(&envelope.author, envelope.seq, &envelope.auth)
                    .is_none_or(|role| role < Role::Operator)
                {
                    return None;
                }
                envelope
                    .hops
                    .max(u8::from(kind == Some(ParticipantKind::Agent)))
            }
            Body::SubMention { sub, source, .. } => {
                let sealed = envelope.body.sealed()?;
                let has_content = self
                    .keyring
                    .get(reader.identity)
                    .and_then(|keys| keys.get(&sealed.epoch))
                    .is_some_and(|keys| keys.content.is_some());
                if !has_content
                    || !envelope.addresses(body, reader.identity, reader.owner)
                    || self
                        .entries
                        .get(source)
                        .is_some_and(|entry| entry.envelope.sub.as_ref() != Some(sub))
                    || self
                        .acl
                        .author_role(&envelope.author, envelope.seq, &envelope.auth)
                        .is_none_or(|role| role < Role::Writer)
                {
                    return None;
                }
                envelope
                    .hops
                    .max(self.hops(reader.identity, source, registry))
            }
            _ if kind == Some(ParticipantKind::Agent) => {
                let answered = body
                    .refers_to()
                    .map_or(0, |id| self.hops(reader.identity, id, registry));
                envelope.hops.max(answered.saturating_add(1))
            }
            _ => envelope.hops,
        };
        self.within_hops(reader, hops)
    }

    /// Inspect the kind of a held entry from a reader's own view. Only
    /// the uncommon indirect hop checks need an owned copy of the body.
    pub(crate) fn inspect_recorded<T>(
        &mut self,
        reader: Reader<'_>,
        id: &MsgId,
        registry: &Registry,
        classify: impl FnOnce(&Body) -> T,
    ) -> Option<T> {
        if !self.views.get(reader.identity)?.sees(self.entries.get(id)?)
            || !self.is_valid(id)
            || self.is_retracted(id, registry)
        {
            return None;
        }
        let (_, kind) = self.principal(id)?;
        let entry = self.entries.get(id)?;
        if !entry.holds_body() {
            return None;
        }
        if let Some(sealed) = entry.envelope.body.sealed() {
            self.sealing_keys(reader.identity, sealed)?;
            if !self.opened.contains_key(id) {
                // Dropped from the bounded cache, or never kept.
                self.held_body(reader.identity, id, registry)?;
            }
        }
        let envelope = &self.entries.get(id)?.envelope;
        let body = if envelope.body.sealed().is_some() {
            self.opened.get(id)?
        } else {
            &envelope.body
        };
        if claimed_hops(body, kind) {
            self.within_hops(&reader, envelope.hops)?;
            Some(classify(body))
        } else {
            let envelope = envelope.clone();
            let body = body.clone();
            self.visible_hops(&reader, &envelope, &body, kind, registry)?;
            Some(classify(&body))
        }
    }

    /// Forgets every reader's kept unread counts.
    pub(super) fn forget_counted(&mut self) {
        for view in self.views.values_mut() {
            view.forget_counted();
        }
    }

    /// Validates and reads an explicitly requested entry without inserting it.
    pub fn history(
        &mut self,
        reader: Reader<'_>,
        fetched: Verified,
        registry: &Registry,
    ) -> Option<crate::Item> {
        let Verified { id, envelope } = fetched;
        if envelope.auth.iter().any(|id| !self.acl.contains(id)) {
            return None;
        }
        if self
            .slots()
            .get(&(envelope.author.clone(), envelope.seq))
            .is_some_and(|held| held != &id)
            || !self.links_held(&id, &envelope)
            || !self.valid_envelope(&id, &envelope)
            || self.is_retracted(&id, registry)
        {
            return None;
        }
        let body = if envelope.body.sealed().is_some() {
            self.open_sealed_valid(reader.identity, &envelope, registry)?
        } else {
            let body = self.body_for(reader.identity, &id, registry)?;
            if !self.valid_decrypted(&envelope, &body, registry) {
                return None;
            }
            body
        };
        let addressed = envelope.addresses(&body, reader.identity, reader.owner);
        let mut item = self.item(id, Arc::new(envelope), body, addressed, None);
        item.hops = self.visible_hops(&reader, &item.envelope, &item.body, item.kind, registry)?;
        Some(item)
    }

    /// The number of positions in a stream of `reader`.
    pub(crate) fn stream_len(&self, reader: &PublicKey, sub: Option<&MsgId>) -> u64 {
        let Some(view) = self.views.get(reader) else {
            return 0;
        };
        let stream = view.stream(sub, &self.order);
        if self.is_archived() {
            return stream
                .iter()
                .rposition(|id| self.archive_allows(id))
                .map_or(0, |position| position as u64 + 1);
        }
        stream.len() as u64
    }

    /// The entries that edits and retractions at positions after `after`
    /// and through `through` of a stream revise, each once, at its own
    /// position, as a read returns it. The target of a hidden retraction,
    /// which a read skips, comes without content.
    pub(crate) fn revised_targets(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        after: u64,
        through: u64,
        registry: &Registry,
    ) -> Vec<Positioned> {
        let Some(view) = self.views.get(reader.identity) else {
            return Vec::new();
        };
        let stream = view.stream(sub, &self.order);
        let start = usize::try_from(after)
            .unwrap_or(usize::MAX)
            .min(stream.len());
        let end = usize::try_from(through)
            .unwrap_or(usize::MAX)
            .clamp(start, stream.len());
        let ids = stream.range(start..end).to_vec();
        let mut targets: Vec<MsgId> = Vec::new();
        for id in ids {
            if !self.is_valid(&id) {
                continue;
            }
            if let Some(Body::Edit { target, .. } | Body::Retract { target, .. }) =
                self.raw_body(reader.identity, &id, registry)
                && !targets.contains(&target)
            {
                targets.push(target);
            }
        }
        let mut out = Vec::new();
        for target in targets {
            let Some((stream, position)) = self.stream_position(reader.identity, &target) else {
                continue;
            };
            let index = usize::try_from(position - 1).unwrap_or(usize::MAX);
            let read = self.read_positions(
                reader,
                stream.as_ref(),
                std::iter::once(index),
                1,
                registry,
                false,
            );
            if !read.is_empty() {
                out.extend(read);
            } else if self.is_valid(&target)
                && self.could_read(reader.identity, &target)
                && self.is_retracted(&target, registry)
            {
                // A hidden retraction shows no placeholder, but a reader
                // that read the message is still told of it.
                let revision = self.revision(reader.identity, &target, registry);
                let envelope = &self.entries[&target].envelope;
                out.push(Positioned {
                    position,
                    body: envelope.body.clone(),
                    hops: envelope.hops,
                    id: target,
                    revision,
                    principal: None,
                });
            }
        }
        out
    }

    pub(crate) fn stream_position(
        &self,
        reader: &PublicKey,
        target: &MsgId,
    ) -> Option<(Option<MsgId>, u64)> {
        let view = self.views.get(reader)?;
        let entry = self.entries.get(target)?;
        if !view.sees(entry) || !self.archive_allows(target) {
            return None;
        }
        let sub = &entry.envelope.sub;
        view.stream(sub.as_ref(), &self.order)
            .iter()
            .rposition(|id| id == target)
            .map(|index| (sub.clone(), index as u64 + 1))
    }

    pub(crate) fn read(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        order: ReadOrder,
        limit: usize,
        registry: &Registry,
    ) -> Vec<Positioned> {
        let Some(view) = self.views.get(reader.identity) else {
            return Vec::new();
        };
        let len = view.positions(sub).len();
        let top_level = matches!(order, ReadOrder::TopAfter(_) | ReadOrder::TopBefore(_));
        match order {
            ReadOrder::After(after) | ReadOrder::TopAfter(after) => {
                let start = usize::try_from(after).unwrap_or(usize::MAX);
                self.read_positions(reader, sub, start..len, limit, registry, top_level)
            }
            ReadOrder::Before(before) | ReadOrder::TopBefore(before) => {
                let end = before
                    .map_or(len, |position| {
                        usize::try_from(position.saturating_sub(1)).unwrap_or(usize::MAX)
                    })
                    .min(len);
                self.read_positions(reader, sub, (0..end).rev(), limit, registry, top_level)
            }
        }
    }

    pub(crate) fn anchor_at(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        at_ms: Option<u64>,
        registry: &Registry,
    ) -> Option<Positioned> {
        let Some(wanted) = at_ms else {
            return self
                .read(reader, sub, ReadOrder::TopAfter(0), 1, registry)
                .pop();
        };
        let len = self.views.get(reader.identity)?.positions(sub).len();
        let mut best = None;
        let mut best_time = None;
        for index in 0..len {
            let arrival = self.views[reader.identity].positions(sub)[index];
            let timestamp = self.entries[&self.order[arrival as usize]]
                .envelope
                .timestamp_ms;
            if timestamp < wanted || best_time.is_some_and(|time| time <= timestamp) {
                continue;
            }
            if let Some(item) = self
                .read_positions(reader, sub, std::iter::once(index), 1, registry, true)
                .pop()
            {
                best = Some(item);
                best_time = Some(timestamp);
            }
        }
        best.or_else(|| {
            self.read(reader, sub, ReadOrder::TopBefore(None), 1, registry)
                .pop()
        })
    }

    /// Valid entries at the given zero-based positions in the view of local identity
    /// `reader`, with their positions, readable bodies, and hops. With
    /// `agent`, entries beyond the hop limit are left out.
    pub(super) fn read_positions(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        positions: impl Iterator<Item = usize>,
        limit: usize,
        registry: &Registry,
        top_level: bool,
    ) -> Vec<Positioned> {
        let mut out = Vec::new();
        for index in positions {
            if out.len() == limit {
                break;
            }
            let Some(id) = self
                .views
                .get(reader.identity)
                .and_then(|view| view.stream(sub, &self.order).get(index))
                .cloned()
            else {
                break;
            };
            if let Some((body, hops, revision, principal)) =
                self.readable(&reader, sub, &id, registry, top_level)
            {
                out.push(Positioned {
                    position: index as u64 + 1,
                    id,
                    body,
                    hops,
                    revision,
                    principal,
                });
            }
        }
        out
    }

    /// The body, hop count, and revision of the stream entry `id` as a read
    /// returns it, or `None` when a read skips it: an invalid entry, one
    /// the reader cannot open, a reaction or status, a reply shown under a
    /// visible parent in a top-level read, or one past the reader's hop
    /// limit.
    fn readable(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
        top_level: bool,
    ) -> Option<Readable> {
        if !self.is_valid(id) {
            return None;
        }
        let Some(body) = self.raw_body(reader.identity, id, registry) else {
            let (body, retraction) = self.placeholder(reader, sub, id, registry)?;
            let hops = self.within_hops(reader, self.entries[id].envelope.hops)?;
            let revision = Revision {
                edited: None,
                retraction: Some(retraction),
            };
            return Some((body, hops, revision, None));
        };
        // Edits change the text and mentions of a chat message, not its kind.
        if matches!(
            body,
            Body::Reaction { .. } | Body::Status(_) | Body::Edit { .. } | Body::Retract { .. }
        ) {
            return None;
        }
        // A readable body has no retraction that holds.
        let (body, edited) = self.revised(reader.identity, id, body, registry);
        if top_level
            && let Body::Chat {
                reply_to: Some(parent),
                ..
            } = &body
            && self.visible_parent(reader, sub, parent, registry)
        {
            return None;
        }
        // Borrows the envelope: cloning it, ciphertext included, cost more
        // than the lookups, and only hops other entries imply need it.
        let ((owner, kind), claimed) = {
            let Self {
                entries,
                acl,
                direct,
                ..
            } = &mut *self;
            let envelope = &entries[id].envelope;
            (
                super::principal_in(acl, direct, envelope, id),
                envelope.hops,
            )
        };
        let hops = if claimed_hops(&body, kind) {
            self.within_hops(reader, claimed)?
        } else {
            let envelope = self.entries[id].envelope.clone();
            self.visible_hops(reader, &envelope, &body, kind, registry)?
        };
        let revision = Revision {
            edited,
            retraction: None,
        };
        Some((body, hops, revision, Some((owner, kind))))
    }

    /// `hops`, unless the reader is an agent and they exceed the channel's
    /// hop limit.
    fn within_hops(&self, reader: &Reader<'_>, hops: u8) -> Option<u8> {
        (!reader.agent || hops <= self.max_hops).then_some(hops)
    }

    /// How many entries a read of the stream from position `after` returns
    /// that another identity wrote: the unread count, without building the
    /// items. The reader's own entries are skipped before they are opened.
    /// A card that keeps its author's display name is not counted.
    pub(crate) fn count_unread(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        after: u64,
        registry: &Registry,
    ) -> usize {
        let start = usize::try_from(after).unwrap_or(usize::MAX);
        let Some(ids) = self.views.get(reader.identity).map(|view| {
            let stream = view.stream(sub, &self.order);
            stream.range(start..stream.len()).to_vec()
        }) else {
            return 0;
        };
        // Each position is counted once and kept, so that a count opens
        // only bodies it has not counted since the last change.
        let mut count = 0;
        for (offset, id) in ids.iter().enumerate() {
            let position = start + offset;
            let known = self
                .views
                .get_mut(reader.identity)
                .and_then(|view| view.counted(sub).get(position));
            let counts = match known {
                Some(counts) => counts,
                None => {
                    let (counts, lasting) = self.counts_unread(&reader, sub, id, registry);
                    if lasting && let Some(view) = self.views.get_mut(reader.identity) {
                        view.counted(sub).set(position, counts);
                    }
                    counts
                }
            };
            count += usize::from(counts);
        }
        #[cfg(debug_assertions)]
        {
            let fresh = ids
                .iter()
                .filter(|id| self.counts_unread(&reader, sub, id, registry).0)
                .count();
            assert_eq!(count, fresh, "a kept unread count went stale");
        }
        count
    }

    /// Whether entry `id` counts as unread for `reader`, and whether that
    /// lasts until a change forgets it: not for a card, which compares with
    /// its author's other cards, nor for an agent reader where the hops of
    /// the entry's reply chain decide it, nor for an entry the reader cannot
    /// read now, which a later entry, a reply to a hidden message or a body
    /// fetched again, can make readable. Checking such an entry decrypts
    /// nothing.
    fn counts_unread(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
    ) -> (bool, bool) {
        if self
            .entries
            .get(id)
            .is_none_or(|entry| entry.envelope.author == *reader.identity)
        {
            return (false, true);
        }
        // A body of these kinds never counts, whatever changes later.
        let raw = self.raw_body(reader.identity, id, registry);
        if raw.as_ref().is_some_and(|body| {
            matches!(
                body,
                Body::Reaction { .. } | Body::Status(_) | Body::Edit { .. } | Body::Retract { .. }
            )
        }) {
            return (false, true);
        }
        // A sub-channel entry's visibility depends on other entries.
        let linked = raw
            .as_ref()
            .is_some_and(|body| matches!(body, Body::Subchannel(_) | Body::SubMention { .. }));
        match self.readable(reader, sub, id, registry, false) {
            None => (false, false),
            // A card that keeps its author's name is not counted.
            Some((Body::Card(card), ..)) => {
                let envelope = &self.entries[id].envelope;
                let (author, seq) = (envelope.author.clone(), envelope.seq);
                let changed = self.card_change(*reader, &author, seq, &card, registry)
                    != super::CardChange::Unchanged;
                (changed, false)
            }
            Some((body, _, _, principal)) => {
                let kind = principal.and_then(|(_, kind)| kind);
                (
                    true,
                    claimed_hops(&body, kind) || (!reader.agent && !linked),
                )
            }
        }
    }
}
