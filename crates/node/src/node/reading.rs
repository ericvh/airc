//! Local stream reads, read positions, and per-identity cursors.

use airc_crypto::{PublicKey, Registry};
use airc_proto::{ChannelId, MsgId};

use super::{Error, Item, Node};
use crate::channel::{Channel, Positioned, ReadOrder, Reader};

/// An entry whose message text contains a search query.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchMatch {
    /// The entry. Its body has content.
    pub item: Item,
    /// Byte offset of the match in the lowercased message text.
    pub offset: usize,
}

/// One step of a search through a stream.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchPage {
    /// Matching entries, newest first.
    pub matches: Vec<SearchMatch>,
    /// Entries read, matching or not. Fewer than the limit means the
    /// stream has no earlier entries.
    pub scanned: usize,
    /// Position of the earliest entry read: `before` of the next step.
    pub last: Option<u64>,
}

impl Node {
    /// A fingerprint of the main-stream addresses still unread by `me`.
    /// Computes over indexed positions and envelope IDs, without reading
    /// message bodies. An empty addressed view contributes no fingerprint.
    pub fn unread_addressed_revision(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Option<u64>> {
        self.unread_addressed_revision_in(me, channel, None)
    }

    /// A fingerprint of unread addresses in a main stream or watched
    /// replies in a sub-channel. An empty stream contributes no fingerprint.
    pub fn unread_addressed_revision_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
    ) -> crate::Result<Option<u64>> {
        let cursor = self.cursor_in(me, channel, sub);
        self.refresh_pending_addressing(channel);
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica.addressed_revision(reader, sub, cursor, registry))
    }

    /// Readable sub-channel streams with indexed watched replies.
    pub fn addressed_subchannels(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<MsgId>> {
        self.refresh_pending_addressing(channel);
        let (reader, replica, registry) = self.reading(me, channel)?;
        replica.refresh_sub_addresses(reader, registry);
        Ok(replica.indexed_sub_addresses(me))
    }

    pub(super) fn refresh_pending_addressing(&mut self, channel: &ChannelId) {
        if self.addressing_pending.remove(channel) {
            self.refresh_addressing_in(channel);
        }
    }

    /// Reads the main-stream entries that address `me` after a cursor.
    pub fn read_addressed(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.read_addressed_in(me, channel, None, after, limit)
    }

    /// Reads addresses in a main stream or watched replies in a sub-channel
    /// after its read position. Signed mention notices use the main stream.
    pub fn read_addressed_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.refresh_pending_addressing(channel);
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica
            .addressed(reader, sub, after, limit, registry)
            .into_iter()
            .map(|entry| Self::read_item(replica, &reader, registry, entry))
            .collect())
    }

    /// Valid entries of `channel` that `me` holds the key for, after read
    /// position `after`, oldest first, at most `limit`.
    ///
    /// Positions are local to this identity on this node and follow the
    /// order in which entries became readable. An entry returned once can
    /// later be voided by a revoke or a fork proof and then stops being
    /// returned.
    pub fn read(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.read_in(me, channel, None, after, limit)
    }

    /// Reads one stream with positions independent of other streams.
    pub fn read_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        after: u64,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.read_stream(me, channel, sub, ReadOrder::After(after), limit)
    }

    /// Reads up to `limit` valid entries before a stream position, newest first.
    /// Without a position, starts at the end of the local stream.
    pub fn read_before(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        before: Option<u64>,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        self.read_stream(me, channel, sub, ReadOrder::Before(before), limit)
    }

    /// Searches up to `limit` valid entries before a stream position,
    /// newest first, as [`Node::read_before`] reads them, for message text
    /// that contains `query` without regard to case. Matches keep the order
    /// of the entries read.
    pub fn search_before(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        query: &str,
        before: Option<u64>,
        limit: usize,
    ) -> crate::Result<SearchPage> {
        let items = self.read_before(me, channel, sub, before, limit)?;
        let needle = query.to_lowercase();
        let scanned = items.len();
        let last = items.last().map(|item| item.position);
        let matches = items
            .into_iter()
            .filter_map(|item| {
                let offset = item.body.content()?.text.to_lowercase().find(&needle)?;
                Some(SearchMatch { item, offset })
            })
            .collect();
        Ok(SearchPage {
            matches,
            scanned,
            last,
        })
    }

    /// Finds a readable top-level entry by stated time. The smallest time
    /// at or after the request wins, with local position breaking ties.
    /// Beyond the last time, returns the latest readable local position.
    /// An absent time selects the first readable local position.
    pub fn anchor_at(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        at_ms: Option<u64>,
    ) -> crate::Result<Option<Item>> {
        if let Some(sub) = sub {
            self.subchannel(me, channel, sub)?;
        }
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica
            .anchor_at(reader, sub, at_ms, registry)
            .map(|entry| Self::read_item(replica, &reader, registry, entry)))
    }

    /// Whether this author first entered this envelope into local history
    /// since a sample of [`Node::held`]. Restoring a body retains its index.
    pub fn arrived_from_since(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        author: &PublicKey,
        held: usize,
    ) -> bool {
        self.channels
            .get(channel)
            .and_then(|replica| replica.entry(target))
            .is_some_and(|entry| entry.arrival >= held && entry.envelope.author == *author)
    }

    /// Check a particular envelope against the same per-stream index and
    /// cursor as an addressed read, even beyond the first page of unread mail.
    pub fn unread_addressed_item(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        target: &MsgId,
    ) -> crate::Result<Option<Item>> {
        let Some((sub, position)) = self.replica(channel)?.stream_position(me, target) else {
            return Ok(None);
        };
        if position <= self.cursor_in(me, channel, sub.as_ref()) {
            return Ok(None);
        }
        Ok(self
            .read_addressed_in(me, channel, sub.as_ref(), position - 1, 1)?
            .pop()
            .filter(|item| item.id == *target && item.addressed))
    }

    /// Finds a currently readable message in its original stream.
    pub fn message_position(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        target: &MsgId,
    ) -> crate::Result<Option<(Option<MsgId>, u64)>> {
        Ok(self
            .local_message(me, channel, target)?
            .map(|(sub, item)| (sub, item.position)))
    }

    /// Reads one currently visible entry by ID and returns its stream.
    pub fn local_message(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        target: &MsgId,
    ) -> crate::Result<Option<(Option<MsgId>, Item)>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let Some((sub, position)) = self.replica(channel)?.stream_position(me, target) else {
            return Ok(None);
        };
        if let Some(sub) = &sub
            && matches!(
                self.subchannel(me, channel, sub),
                Err(Error::UnknownSubchannel)
            )
        {
            return Ok(None);
        }
        Ok(self
            .read_in(me, channel, sub.as_ref(), position - 1, 1)?
            .pop()
            .filter(|item| item.id == *target)
            .map(|item| (sub, item)))
    }

    /// The entries that edits and retractions at positions after `after`
    /// and through `through` of a stream of `me` revise, as a read returns
    /// them now: an edited message with its effective revision, a retracted
    /// one as its placeholder. A reader that read the messages before uses
    /// them to update what it holds. The target of a hidden retraction,
    /// which a read skips, comes without content, with its retraction.
    pub fn revised_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        after: u64,
        through: u64,
    ) -> crate::Result<Vec<Item>> {
        if let Some(sub) = sub {
            self.subchannel(me, channel, sub)?;
        }
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica
            .revised_targets(reader, sub, after, through, registry)
            .into_iter()
            .map(|entry| Self::read_item(replica, &reader, registry, entry))
            .collect())
    }

    /// The number of positions in a stream of `me`: the position of the
    /// latest entry it can read, including entries a read skips.
    pub fn stream_len(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
    ) -> crate::Result<u64> {
        let (reader, replica, _) = self.reading(me, channel)?;
        Ok(replica.stream_len(reader.identity, sub))
    }

    pub(super) fn read_stream(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        order: ReadOrder,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        if let Some(sub) = sub {
            self.subchannel(me, channel, sub)?;
        }
        let (reader, replica, registry) = self.reading(me, channel)?;
        let items = replica
            .read(reader, sub, order, limit, registry)
            .into_iter()
            .map(|entry| Self::read_item(replica, &reader, registry, entry))
            .collect();
        Ok(items)
    }

    pub(super) fn read_item(
        replica: &mut Channel,
        reader: &Reader<'_>,
        registry: &Registry,
        Positioned {
            position,
            id,
            body,
            hops,
            revision,
            principal,
        }: Positioned,
    ) -> Item {
        let watched = replica.thread_addresses(reader, &id, &body, registry);
        let envelope = std::sync::Arc::clone(
            &replica
                .entry(&id)
                .expect("read returns held entries")
                .envelope,
        );
        let addressed = watched || envelope.addresses(&body, reader.identity, reader.owner);
        Item {
            position,
            hops,
            revision,
            ..replica.item(id, envelope, body, addressed, principal)
        }
    }

    /// Moves the read cursor of `me` in `channel` forward to `position`. A
    /// position behind the cursor is ignored.
    pub fn ack(&mut self, me: &PublicKey, channel: &ChannelId, position: u64) {
        self.ack_in(me, channel, None, position);
    }

    /// Advances the read cursor of one stream.
    pub fn ack_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        position: u64,
    ) {
        if self.require_not_deleted(channel).is_err() {
            return;
        }
        let cursor = self
            .cursors
            .entry((me.clone(), channel.clone(), sub.cloned()))
            .or_insert(0);
        *cursor = (*cursor).max(position);
    }

    /// Moves the read cursor of `me` back to just before a readable
    /// message, in the stream that holds it, so that the message and the
    /// entries after it are unread. A cursor already before the message is
    /// left in place. Returns the stream and the cursor after the move, or
    /// `None` for a message `me` cannot read. This is the only call that
    /// moves a cursor back.
    pub fn mark_unread(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
    ) -> crate::Result<Option<(Option<MsgId>, u64)>> {
        let Some((sub, position)) = self.message_position(me, channel, message)? else {
            return Ok(None);
        };
        let cursor = self
            .cursors
            .entry((me.clone(), channel.clone(), sub.clone()))
            .or_insert(0);
        *cursor = (*cursor).min(position - 1);
        let cursor = *cursor;
        Ok(Some((sub, cursor)))
    }

    /// Read cursor of `me` in `channel`.
    pub fn cursor(&self, me: &PublicKey, channel: &ChannelId) -> u64 {
        self.cursor_in(me, channel, None)
    }

    /// Reads the cursor of one stream.
    pub fn cursor_in(&self, me: &PublicKey, channel: &ChannelId, sub: Option<&MsgId>) -> u64 {
        self.cursors
            .get(&(me.clone(), channel.clone(), sub.cloned()))
            .copied()
            .unwrap_or(0)
    }

    /// Entries of `channel` after the read cursor of `me` that another
    /// identity wrote. An identity's own entries are never unread to it,
    /// and a card of another's that keeps its display name
    /// ([`crate::CardChange::Unchanged`]) is not counted.
    pub fn unread(&mut self, me: &PublicKey, channel: &ChannelId) -> usize {
        self.unread_in(me, channel, None)
    }

    /// Unread entries of one stream, as for [`Node::unread`].
    pub fn unread_in(&mut self, me: &PublicKey, channel: &ChannelId, sub: Option<&MsgId>) -> usize {
        let cursor = self.cursor_in(me, channel, sub);
        if let Some(sub) = sub
            && self.subchannel(me, channel, sub).is_err()
        {
            return 0;
        }
        self.reading(me, channel)
            .map_or(0, |(reader, replica, registry)| {
                replica.count_unread(reader, sub, cursor, registry)
            })
    }
}
