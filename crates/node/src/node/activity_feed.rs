//! Activity rows assembled from this identity's readable channel indexes.

use std::sync::Arc;

use airc_crypto::PublicKey;
use airc_proto::{Card, ChannelId, EndReason, MsgId, ParticipantKind};

use super::{Error, Node};

/// Category of an activity row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActivityKind {
    /// An entry in a direct conversation.
    Direct,
    /// An explicit mention in a group.
    Mention,
    /// A reply in a watched thread.
    Thread,
    /// A task update, lease end, or vote awaiting this owner.
    Task,
    /// A group of active reactions to one of this identity's entries.
    Reaction,
}

/// What an activity row shows: text from an entry, or an event that has
/// none. Clients write the text of an event.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ActivityPreview {
    /// Untrusted readable text: the message or task text, or a vote's name.
    Text(String),
    /// The reader canceled one of its own tasks.
    TaskCanceled,
    /// A mention in a sub-channel whose source entry is not readable here.
    SubchannelMention,
    /// The arbiter ended a lease the reader held.
    LeaseEnded(EndReason),
    /// A lease the reader held lapsed because its arbiter is no member.
    LeaseArbiterRemoved,
    /// A lease the reader held passed its deadline by the local clock.
    LeaseExpiredLocally,
    /// A certified decision ended a quorum lease the reader held.
    QuorumLeaseEnded,
    /// A certified electorate change ended a quorum lease the reader held.
    QuorumLeaseFenced,
}

/// A paging key. Entries from before local arrival recording come first.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct ActivityOrder {
    /// A local arrival time is available.
    pub local: bool,
    /// Local arrival time, or the author's timestamp for an earlier entry.
    pub timestamp_ms: u64,
    /// Entry defining this activity row.
    pub event: MsgId,
}

/// A group of current reactions with the same emoji and target.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ActivityReaction {
    /// Emoji shared by the group.
    pub emoji: String,
    /// Latest active reaction entry for each reacting identity.
    pub events: Vec<ActivityOrder>,
}

/// Activity visible to one local identity.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ActivityEntry {
    /// Position in the activity list and identity of the source entry.
    pub order: ActivityOrder,
    /// Category of the event.
    pub kind: ActivityKind,
    /// Conversation containing the source and target.
    pub channel: ChannelId,
    /// Stream of the target, if tagged.
    pub sub: Option<MsgId>,
    /// Entry to open from the row.
    pub target: MsgId,
    /// Author of the event, or the latest reactor.
    pub author: PublicKey,
    /// Owner accountable for the author.
    pub owner: PublicKey,
    /// Most recent readable card of the author in this channel.
    pub author_card: Option<Arc<Card>>,
    /// Most recent readable card of the owner in this channel.
    pub owner_card: Option<Arc<Card>>,
    /// Kind asserted by the author's owner.
    pub participant_kind: Option<ParticipantKind>,
    /// Stream and position checked against the read cursor: the target's,
    /// or the latest reaction's for a reaction group.
    pub read_position: Option<(Option<MsgId>, u64)>,
    /// Text for the row, or the event it reports.
    pub preview: ActivityPreview,
    /// Group details for reaction events.
    pub reaction: Option<ActivityReaction>,
    /// This event has seen state separate from the read cursor.
    pub individually_unread: bool,
}

impl Node {
    /// Activity for `me`, newest first, from readable entries in tracked channels.
    pub fn activity_entries(
        &mut self,
        me: &PublicKey,
        now_ms: u64,
    ) -> crate::Result<Vec<ActivityEntry>> {
        self.activity_entries_in(me, None, now_ms)
    }

    /// Activity for `me` in a given channel, or in every tracked channel when absent.
    pub fn activity_entries_in(
        &mut self,
        me: &PublicKey,
        channel: Option<&ChannelId>,
        now_ms: u64,
    ) -> crate::Result<Vec<ActivityEntry>> {
        if let Some(channel) = channel {
            self.refresh_pending_addressing(channel);
        } else {
            for channel in std::mem::take(&mut self.addressing_pending) {
                self.refresh_addressing_in(&channel);
            }
        }
        let reader = self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .reader(me);
        let mut events = match channel {
            Some(channel) => self
                .channels
                .get_mut(channel)
                .ok_or(Error::UnknownChannel)?
                .feed(reader, now_ms, &self.registry),
            None => self
                .channels
                .values_mut()
                .flat_map(|channel| channel.feed(reader, now_ms, &self.registry))
                .collect(),
        };
        events.sort_unstable_by(|a, b| b.order.cmp(&a.order));
        Ok(events)
    }
}
