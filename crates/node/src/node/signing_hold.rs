//! The signing hold: after a driver finds that its state may have been
//! restored from an older copy, the node writes no entry in a channel, and
//! signs no new migration vote or bootstrap approval, until it has evidence
//! that it holds its own latest position. See ADR 0037.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_net::PeerId;
use airc_proto::{ChannelId, Summary};
use serde::{Deserialize, Serialize};

use super::{Error, Node, Stored};

/// Why a driver placed the hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum HoldReason {
    /// The journal is another file than the one the state directory last
    /// ran with: it was copied, restored, or moved to another device.
    Moved,
    /// The journal holds an earlier own position in some channel than the
    /// driver recorded outside it.
    OlderJournal,
}

impl HoldReason {
    /// The name the local API reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Moved => "moved",
            Self::OlderJournal => "older_journal",
        }
    }
}

/// The persisted state of a signing hold.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SigningHold {
    /// Why the hold was placed.
    pub reason: HoldReason,
    /// When, in Unix milliseconds.
    pub since_ms: u64,
    /// Own positions the driver recorded outside the journal, by identity
    /// and channel. Evidence from a peer releases a channel only once the
    /// replica holds at least this position.
    pub floors: BTreeMap<(PublicKey, ChannelId), u64>,
    /// Identities and channels released, by evidence or by the owner.
    pub released: BTreeSet<(PublicKey, ChannelId)>,
    /// Channels the owner released for every local identity, including
    /// identities added later.
    pub channels: BTreeSet<ChannelId>,
}

impl SigningHold {
    /// Whether the hold still covers `identity` in `channel`.
    pub fn covers(&self, identity: &PublicKey, channel: &ChannelId) -> bool {
        !self.channels.contains(channel)
            && !self.released.contains(&(identity.clone(), channel.clone()))
    }
}

/// What peers claimed about a held identity's log in a channel, while the
/// replica does not yet hold it. Not persisted: the next sync repeats it.
#[derive(Default)]
pub(super) struct Claim {
    /// The highest position any of them reported.
    head: Option<u64>,
    /// The endpoints whose summaries count for a `moved` hold: members'
    /// endpoints, mailboxes excluded.
    members: BTreeSet<PeerId>,
    /// Whether any summary counted, a mailbox's included.
    seen: bool,
}

/// Claims by identity and channel.
pub(super) type Claims = BTreeMap<(PublicKey, ChannelId), Claim>;

/// Member endpoints whose summaries a `moved` hold needs in a group
/// channel: the floors came with the restored copy and may be as old as
/// it, so one lagging peer is not enough.
const MOVED_GROUP_WITNESSES: usize = 2;

impl Node {
    /// Places the signing hold: from now on no local identity writes an
    /// entry in any channel, the genesis of a new group channel included,
    /// and no new migration vote or bootstrap approval is reserved, until
    /// the hold is released. A genesis is held too: its channel ID derives
    /// from its retry key, or from a successor roster, so the node cannot
    /// tell a new channel from one it already started. `floors` are own positions known from outside the journal.
    /// Replaces a hold in place.
    pub fn hold_signing(
        &mut self,
        reason: HoldReason,
        floors: impl IntoIterator<Item = (PublicKey, ChannelId, u64)>,
        now_ms: u64,
    ) {
        let hold = SigningHold {
            reason,
            since_ms: now_ms,
            floors: floors
                .into_iter()
                .map(|(identity, channel, seq)| ((identity, channel), seq))
                .collect(),
            released: BTreeSet::new(),
            channels: BTreeSet::new(),
        };
        self.hold_claims.clear();
        self.hold = Some(hold.clone());
        self.stored.push(Stored::SigningHold(Some(hold)));
    }

    /// The signing hold in effect, if any.
    pub fn signing_hold(&self) -> Option<&SigningHold> {
        self.hold.as_ref()
    }

    /// The local identities and tracked channels the hold still covers.
    pub fn held_streams(&self) -> Vec<(PublicKey, ChannelId)> {
        let Some(hold) = &self.hold else {
            return Vec::new();
        };
        self.locals
            .keys()
            .flat_map(|identity| {
                self.channels
                    .iter()
                    .filter(|(channel, replica)| {
                        !replica.is_closed() && self.require_lifecycle_writable(channel).is_ok()
                    })
                    .map(move |(channel, _)| (identity.clone(), channel.clone()))
            })
            .filter(|(identity, channel)| hold.covers(identity, channel))
            .collect()
    }

    /// The owner's release of the hold: for every local identity in
    /// `channel`, or the whole hold, migration votes included, without one.
    /// Returns the identities and channels released.
    pub fn release_signing(&mut self, channel: Option<&ChannelId>) -> Vec<(PublicKey, ChannelId)> {
        let held = self.held_streams();
        let Some(hold) = &mut self.hold else {
            return Vec::new();
        };
        let released: Vec<_> = held
            .into_iter()
            .filter(|(_, held)| channel.is_none_or(|channel| channel == held))
            .collect();
        match channel {
            Some(channel) => {
                // Identities added later, such as a new sub-identity, are
                // released in the channel too.
                hold.channels.insert(channel.clone());
                let hold = Some(hold.clone());
                self.stored.push(Stored::SigningHold(hold));
            }
            None => {
                self.hold = None;
                self.hold_claims.clear();
                self.stored.push(Stored::SigningHold(None));
            }
        }
        released
    }

    /// Fails while the hold covers `me` in `channel`.
    pub(super) fn check_signing_hold(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<()> {
        match &self.hold {
            Some(hold) if hold.covers(me, channel) => Err(Error::SigningHeld),
            _ => Ok(()),
        }
    }

    /// Fails while a hold is in effect: a migration vote or bootstrap
    /// approval that would need a new lock waits for the owner's release.
    pub(super) fn check_vote_hold(&self) -> crate::Result<()> {
        if self.hold.is_some() {
            return Err(Error::SigningHeld);
        }
        Ok(())
    }

    /// Notes what a summary page of `channel` from `from`, a peer that
    /// shares the channel or a mailbox of it, says about the logs of held
    /// local identities. A page that covers every position after the
    /// replica's head of an identity is evidence: the peer holds that
    /// identity's entries up to the highest position it reports.
    pub(super) fn note_hold_evidence(&mut self, from: &PeerId, summary: &Summary, mailbox: bool) {
        let Some(hold) = &self.hold else {
            return;
        };
        let Some(replica) = self.channels.get(&summary.channel) else {
            return;
        };
        for identity in self.locals.keys() {
            if !hold.covers(identity, &summary.channel) {
                continue;
            }
            let key = (identity.clone(), summary.channel.clone());
            let next = replica.last_seq(identity).map_or(0, |(seq, _)| seq + 1);
            let covers = summary
                .window
                .positions(identity)
                .is_some_and(|(first, last)| first <= next && last == u64::MAX);
            if !covers {
                continue;
            }
            let held = summary
                .have
                .iter()
                .filter(|log| log.author == *identity)
                .flat_map(|log| log.ranges.iter())
                .chain(
                    summary
                        .bare
                        .iter()
                        .filter(|log| log.author == *identity)
                        .flat_map(|log| log.ranges.iter()),
                )
                .map(|(_, last)| *last)
                .max();
            let claim = self.hold_claims.entry(key).or_default();
            claim.head = claim.head.max(held);
            claim.seen = true;
            if !mailbox {
                claim.members.insert(from.clone());
            }
        }
    }

    /// Releases each held identity and channel whose replica holds what
    /// peers claimed and at least the hold's floor, once enough peers
    /// reported: for a `moved` hold, two member endpoints in a group
    /// channel and the other party in a direct one; otherwise any peer or
    /// mailbox.
    pub(super) fn settle_signing_hold(&mut self) {
        let Some(hold) = &mut self.hold else {
            return;
        };
        let mut changed = false;
        self.hold_claims.retain(|(identity, channel), claim| {
            let Some(replica) = self.channels.get(channel) else {
                return false;
            };
            let witnessed = match hold.reason {
                HoldReason::Moved if channel.is_direct() => !claim.members.is_empty(),
                HoldReason::Moved => claim.members.len() >= MOVED_GROUP_WITNESSES,
                HoldReason::OlderJournal => claim.seen,
            };
            let head = replica.last_seq(identity).map(|(seq, _)| seq);
            let floor = hold
                .floors
                .get(&(identity.clone(), channel.clone()))
                .copied();
            let holds = |wanted: Option<u64>| {
                wanted.is_none_or(|wanted| head.is_some_and(|head| head >= wanted))
            };
            if witnessed && holds(claim.head) && holds(floor) {
                hold.released.insert((identity.clone(), channel.clone()));
                changed = true;
                return false;
            }
            true
        });
        if changed {
            let hold = Some(hold.clone());
            self.stored.push(Stored::SigningHold(hold));
        }
    }

    /// Restores the hold a record or a checkpoint kept.
    pub(super) fn restore_signing_hold(&mut self, hold: Option<SigningHold>) {
        self.hold = hold;
        self.hold_claims.clear();
    }

    /// Whether the node holds a replica of `channel`.
    pub fn tracks(&self, channel: &ChannelId) -> bool {
        self.channels.contains_key(channel)
    }

    /// Whether `identity` is a local identity.
    pub fn holds_identity(&self, identity: &PublicKey) -> bool {
        self.locals.contains_key(identity)
    }

    /// The highest own position of each local identity in each channel,
    /// for a driver to record outside the journal.
    pub fn own_heads(&self) -> Vec<(PublicKey, ChannelId, u64)> {
        self.locals
            .keys()
            .flat_map(|identity| {
                self.channels.iter().filter_map(move |(channel, replica)| {
                    let (seq, _) = replica.last_seq(identity)?;
                    Some((identity.clone(), channel.clone(), seq))
                })
            })
            .collect()
    }
}
