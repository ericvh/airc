//! Access to conversation threads and emoji reactions.

use std::collections::BTreeMap;

use airc_crypto::PublicKey;
use airc_proto::{Body, Card, ChannelId, Content, IdemKey, MsgId};

use super::{Error, Item, Node};
use crate::channel::ReadOrder;

/// Visible reply and reaction summaries for a message.
#[derive(Debug)]
pub struct Activity {
    /// Message ID.
    pub message: MsgId,
    /// The enclosing thread if this message is a reply.
    pub root: Option<MsgId>,
    /// Number of readable replies to a thread root.
    pub replies: usize,
    /// Latest timestamp among readable replies.
    pub last_reply_ms: Option<u64>,
    /// Up to four recent, distinct reply authors.
    pub participants: Vec<PublicKey>,
    /// Emoji with at least one active reaction.
    pub reactions: Vec<Reaction>,
    /// Whether the replies of the message's thread address the reader, as
    /// [`Node::thread_watch`] tells. `None` in a direct channel, which has
    /// no thread watching, and for an entry other than a message, such as
    /// a membership change.
    pub watched: Option<bool>,
}

/// Reaction count for one emoji.
#[derive(Debug)]
pub struct Reaction {
    /// Emoji.
    pub emoji: String,
    /// Distinct signing identities with an active reaction.
    pub count: usize,
    /// Up to four identities with an active reaction.
    pub reactors: Vec<PublicKey>,
    /// Whether the local reader is one of those identities.
    pub mine: bool,
}

/// Verified attribution of a reply or reaction.
pub struct SocialActor<'a> {
    /// Signing identity.
    pub author: &'a PublicKey,
    /// Key accountable for the author.
    pub owner: &'a PublicKey,
    /// Issuer of a helper identity in the channel.
    pub issuer: Option<&'a PublicKey>,
}

/// Whether a local identity is addressed by the replies of a thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ThreadWatch {
    /// The message the thread starts with.
    pub root: MsgId,
    /// Whether replies address the identity.
    pub watched: bool,
    /// The identity's own choice; `None` when `watched` is the default.
    pub choice: Option<bool>,
}

/// Thread root and a page of its replies in stream read order.
#[derive(Debug)]
pub struct Thread {
    /// Stream containing the thread.
    pub sub: Option<MsgId>,
    /// The message that started the thread.
    pub root: Item,
    /// Replies in increasing read-position order.
    pub replies: Vec<Item>,
    /// Whether more replies precede this page.
    pub older: bool,
    /// Whether more replies follow this page.
    pub newer: bool,
}

/// One reaction change on a readable message.
pub struct ReactionUpdate {
    /// Message receiving the reaction.
    pub target: MsgId,
    /// One Unicode emoji grapheme.
    pub emoji: String,
    /// Whether the reaction is present after this update.
    pub active: bool,
}

/// A locally readable message to forward and the accompanying comment.
pub struct ForwardMessage<'a> {
    /// Channel of the original message.
    pub source: &'a ChannelId,
    /// Original message.
    pub message: MsgId,
    /// Text and mentions carried by the forward.
    pub comment: Content,
}

impl Node {
    /// Root of the readable thread containing `message`, in its stream.
    pub fn thread_root(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
    ) -> crate::Result<Option<MsgId>> {
        let Some((sub, _)) = self.message_position(me, channel, message)? else {
            return Ok(None);
        };
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(Some(replica.root(&reader, sub.as_ref(), message, registry)))
    }

    /// Issuer of the helper that authored this readable entry, if any.
    pub fn entry_issuer(&mut self, item: &super::Item) -> Option<PublicKey> {
        self.channels
            .get_mut(&item.envelope.channel)?
            .entry_issuer(&item.envelope)
    }

    /// Reads timeline roots in one stream, preserving the positions of ordinary reads.
    pub fn timeline(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        before: Option<u64>,
        after: Option<u64>,
        limit: usize,
    ) -> crate::Result<Vec<Item>> {
        let order = after.map_or(ReadOrder::TopBefore(before), ReadOrder::TopAfter);
        self.read_stream(me, channel, sub, order, limit)
    }

    /// Summarizes threads and emoji reactions for the requested readable messages in a stream.
    pub fn activity(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        messages: &[MsgId],
    ) -> crate::Result<Vec<Activity>> {
        self.activity_with(me, channel, sub, messages, None)
    }

    /// Summarizes only replies and reactions whose attribution passes `include`.
    pub fn activity_with(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        messages: &[MsgId],
        mut include: Option<&mut dyn FnMut(SocialActor<'_>) -> bool>,
    ) -> crate::Result<Vec<Activity>> {
        if let Some(sub) = sub {
            self.subchannel(me, channel, sub)?;
        }
        let (reader, replica, registry) = self.reading(me, channel)?;
        let mut out = Vec::new();
        for id in messages {
            if replica.visible_parent(&reader, sub, id, registry) {
                out.push(replica.activity(&reader, sub, id, registry, &mut include));
            }
        }
        Ok(out)
    }

    /// The latest readable main-stream card of an author, by their log.
    pub fn latest_card(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        author: &PublicKey,
    ) -> crate::Result<Option<Card>> {
        Ok(self
            .latest_card_at(me, channel, author)?
            .map(|(card, _)| card))
    }

    /// The latest readable main-stream card of an author, by their log,
    /// with the timestamp its author gave it.
    pub fn latest_card_at(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        author: &PublicKey,
    ) -> crate::Result<Option<(Card, u64)>> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica.latest_card(reader, author, registry))
    }

    /// What `card`, written by `author` at position `seq` of their log,
    /// changed against their latest readable main-stream card below `seq`.
    pub fn card_change(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        author: &PublicKey,
        seq: u64,
        card: &Card,
    ) -> crate::Result<crate::CardChange> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica.card_change(reader, author, seq, card, registry))
    }

    /// The latest status entry of each author in a channel, by the author's
    /// log. Status entries are left out of ordinary reads.
    pub fn statuses(&mut self, me: &PublicKey, channel: &ChannelId) -> crate::Result<Vec<Item>> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        Ok(replica
            .statuses(me, registry)
            .into_iter()
            .map(|entry| Self::read_item(replica, &reader, registry, entry))
            .collect())
    }

    /// Whether `me` watches the thread a readable message belongs to: its
    /// first message, whether its replies address `me`, and the choice
    /// `me` made, if any. `None` for a message `me` cannot read.
    ///
    /// Without a choice, a thread is watched by the author of its first
    /// message, by an identity that message mentions by key or by owner,
    /// and by an identity that replied in it.
    pub fn thread_watch(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
    ) -> crate::Result<Option<ThreadWatch>> {
        let Some((sub, _)) = self.message_position(me, channel, message)? else {
            return Ok(None);
        };
        let (reader, replica, registry) = self.reading(me, channel)?;
        let root = replica.root(&reader, sub.as_ref(), message, registry);
        let watched = replica.watching(&reader, sub.as_ref(), &root, None, registry);
        Ok(Some(ThreadWatch {
            choice: replica.watch_choice(me, &root),
            root,
            watched,
        }))
    }

    /// Sets the choice of `me` for the thread a readable message belongs
    /// to: `Some(true)` to be addressed by every reply, `Some(false)` by
    /// none, `None` for the default. A mention in a reply addresses `me`
    /// whatever the choice. Writes no entry. Returns the state after it.
    pub fn watch_thread(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
        choice: Option<bool>,
    ) -> crate::Result<Option<ThreadWatch>> {
        let Some(found) = self.thread_watch(me, channel, message)? else {
            return Ok(None);
        };
        self.set_thread_choice(me, channel, found.root, choice);
        self.thread_watch(me, channel, message)
    }

    /// Every choice `me` made in a channel, by the thread's first message,
    /// for the owner of the node to save.
    pub fn thread_choices(&self, me: &PublicKey, channel: &ChannelId) -> BTreeMap<MsgId, bool> {
        self.channels
            .get(channel)
            .map_or_default(|replica| replica.watches(me))
    }

    /// Restores a saved choice. The thread need not be held yet.
    pub fn restore_thread_choice(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        root: MsgId,
        choice: bool,
    ) {
        self.set_thread_choice(me, channel, root, Some(choice));
    }

    fn set_thread_choice(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        root: MsgId,
        choice: Option<bool>,
    ) {
        if let Some(replica) = self.channels.get_mut(channel) {
            replica.set_watch(me, root.clone(), choice);
            if let Some(local) = self.locals.get(me)
                && let Some(sub) = replica.entry(&root).map(|entry| entry.envelope.sub.clone())
                && replica.refresh_addressed_thread(
                    local.reader(me),
                    sub.as_ref(),
                    &root,
                    &self.registry,
                )
            {
                if sub.is_some() {
                    self.sub_addressed_changes.insert(me.clone());
                } else {
                    self.addressed_changes.insert(me.clone());
                }
            }
        }
    }

    /// Opens the thread containing a readable message. A reply centers the first page on itself.
    pub fn thread(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
        before: Option<u64>,
        after: Option<u64>,
        limit: usize,
    ) -> crate::Result<Option<Thread>> {
        let Some((sub, position)) = self.message_position(me, channel, message)? else {
            return Ok(None);
        };
        let (reader, replica, registry) = self.reading(me, channel)?;
        let root = replica.root(&reader, sub.as_ref(), message, registry);
        let Some((_, root_position)) = replica.stream_position(me, &root) else {
            return Ok(None);
        };
        let positions = replica.reply_positions(&reader, sub.as_ref(), &root, registry);
        let (start, end) = if let Some(after) = after {
            let from = positions.partition_point(|(index, _)| (*index as u64 + 1) <= after);
            (from, from.saturating_add(limit).min(positions.len()))
        } else {
            let end = if let Some(before) = before {
                positions.partition_point(|(index, _)| (*index as u64 + 1) < before)
            } else if root != *message {
                let next = positions.partition_point(|(index, _)| (*index as u64 + 1) <= position);
                next.saturating_add(limit / 2).min(positions.len())
            } else {
                positions.len()
            };
            (end.saturating_sub(limit), end)
        };
        let indexes = std::iter::once(root_position as usize - 1)
            .chain(positions[start..end].iter().map(|(index, _)| *index));
        let entries = replica.positioned_thread(reader, sub.as_ref(), indexes, registry);
        let mut entries = entries
            .into_iter()
            .map(|entry| Self::read_item(replica, &reader, registry, entry));
        let Some(root) = entries.next().filter(|item| item.id == root) else {
            return Ok(None);
        };
        Ok(Some(Thread {
            sub,
            root,
            replies: entries.collect(),
            older: start > 0,
            newer: end < positions.len(),
        }))
    }

    /// Sets an emoji reaction on a currently readable message in its original stream.
    pub fn react(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        update: ReactionUpdate,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let ReactionUpdate {
            target,
            emoji,
            active,
        } = update;
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let Some((sub, position)) = self.message_position(me, channel, &target)? else {
            return Err(Error::UnknownMessage);
        };
        if !self
            .read_in(me, channel, sub.as_ref(), position - 1, 1)?
            .first()
            .is_some_and(|item| item.id == target && item.body.content().is_some())
        {
            return Err(Error::UnknownMessage);
        }
        self.author_in(
            me,
            channel,
            sub.as_ref(),
            Body::Reaction {
                target,
                emoji,
                active,
            },
            Some(idem),
            now_ms,
        )
    }

    /// Forwards `message`, a message with content that `me` can read in
    /// `source`, to `channel` or its sub-channel `sub`, with `content` as
    /// the comment. The forward carries the reference only: a reader that
    /// cannot read `source` learns that a message was forwarded, and not
    /// what it says.
    pub fn forward(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        forward: ForwardMessage<'_>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let ForwardMessage {
            source,
            message,
            comment: content,
        } = forward;
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let Some((stream, position)) = self.message_position(me, source, &message)? else {
            return Err(Error::UnknownMessage);
        };
        if !self
            .read_in(me, source, stream.as_ref(), position - 1, 1)?
            .first()
            .is_some_and(|item| item.id == message && item.body.content().is_some())
        {
            return Err(Error::UnknownMessage);
        }
        self.author_in(
            me,
            channel,
            sub,
            Body::Forward {
                channel: source.clone(),
                message,
                content,
            },
            Some(idem),
            now_ms,
        )
    }
}
