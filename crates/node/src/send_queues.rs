//! Per-peer queues of datagrams on their way to the transport (ADR 0086).
//!
//! The node tags each datagram with a [`SendClass`]. A driver queues what
//! the node produced and takes datagrams to send in turn: peers are served
//! round-robin, each with a bounded number of bytes in flight, and a peer's
//! control frames go before its live pushes, which go before bulk
//! responses. The queues own no clock: callers pass the time.

use std::collections::{BTreeMap, VecDeque};

use airc_net::PeerId;

/// What a datagram carries, which sets the order a peer's datagrams are
/// sent in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendClass {
    /// Summaries, fork evidence, and every frame that is not an envelope
    /// batch.
    Control,
    /// Envelopes pushed as they are stored.
    Live,
    /// Envelopes answering a summary page.
    Bulk,
}

/// A datagram waiting in a queue: its size and when it was queued.
struct Waiting<P> {
    packet: P,
    bytes: usize,
    queued_ms: u64,
}

/// One peer's waiting datagrams and its bytes in flight.
struct PeerQueue<P> {
    /// Indexed by [`SendClass`] in sending order.
    classes: [VecDeque<Waiting<P>>; 3],
    in_flight: usize,
    /// Whether the peer is in the serving order.
    in_turn: bool,
}

impl<P> PeerQueue<P> {
    fn new() -> Self {
        Self {
            classes: Default::default(),
            in_flight: 0,
            in_turn: false,
        }
    }

    fn len(&self) -> usize {
        self.classes.iter().map(VecDeque::len).sum()
    }

    fn bytes(&self) -> usize {
        self.classes
            .iter()
            .flat_map(|class| class.iter().map(|waiting| waiting.bytes))
            .sum()
    }

    /// Drops datagrams queued at or before `stale_ms`. Returns how many.
    fn expire(&mut self, stale_ms: u64) -> usize {
        let before = self.len();
        for class in &mut self.classes {
            class.retain(|waiting| waiting.queued_ms > stale_ms);
        }
        before - self.len()
    }

    /// Drops the oldest datagram of the last class that has one: bulk
    /// first, then live, then control. Returns its size.
    fn drop_oldest(&mut self) -> usize {
        self.classes
            .iter_mut()
            .rev()
            .find_map(VecDeque::pop_front)
            .map_or(0, |waiting| waiting.bytes)
    }

    fn front(&self) -> Option<&Waiting<P>> {
        self.classes.iter().find_map(VecDeque::front)
    }

    fn pop(&mut self) -> Option<Waiting<P>> {
        self.classes.iter_mut().find_map(VecDeque::pop_front)
    }
}

/// A datagram to send now, with the peer and size to report when its send
/// ends.
#[derive(Debug, PartialEq, Eq)]
pub struct Sending<P> {
    /// The destination.
    pub peer: PeerId,
    /// Size of the datagram in bytes.
    pub bytes: usize,
    /// The datagram.
    pub packet: P,
}

/// Datagrams waiting to be sent, per peer and class.
pub struct SendQueues<P> {
    peers: BTreeMap<PeerId, PeerQueue<P>>,
    /// Peers with waiting datagrams, in the order they are next served.
    turn: VecDeque<PeerId>,
    bytes_per_peer: usize,
    queued_bytes_per_peer: usize,
    expiry_ms: u64,
    dropped: u64,
    /// Peers given bulk datagrams since [`SendQueues::take_drained`] last
    /// reported them.
    had_bulk: std::collections::BTreeSet<PeerId>,
}

impl<P> SendQueues<P> {
    /// Queues that allow `bytes_per_peer` bytes in flight to one peer, and
    /// one datagram of any size when none is in flight; hold at most
    /// `queued_bytes_per_peer` bytes waiting per peer, and one datagram of
    /// any size; and drop a datagram that has waited `expiry_ms`.
    pub fn new(bytes_per_peer: usize, queued_bytes_per_peer: usize, expiry_ms: u64) -> Self {
        Self {
            peers: BTreeMap::new(),
            turn: VecDeque::new(),
            bytes_per_peer,
            queued_bytes_per_peer,
            expiry_ms,
            dropped: 0,
            had_bulk: std::collections::BTreeSet::new(),
        }
    }

    /// Queues datagrams of `bytes` bytes each. Over a peer's byte bound, its
    /// oldest bulk datagrams are dropped first, then its oldest live ones,
    /// then its oldest control frames.
    pub fn push(
        &mut self,
        datagrams: impl IntoIterator<Item = (PeerId, SendClass, usize, P)>,
        now_ms: u64,
    ) {
        for (peer, class, bytes, packet) in datagrams {
            if class == SendClass::Bulk {
                self.had_bulk.insert(peer.clone());
            }
            let queue = self
                .peers
                .entry(peer.clone())
                .or_insert_with(PeerQueue::new);
            queue.classes[class as usize].push_back(Waiting {
                packet,
                bytes,
                queued_ms: now_ms,
            });
            let mut waiting = queue.bytes();
            while waiting > self.queued_bytes_per_peer && queue.len() > 1 {
                waiting -= queue.drop_oldest();
                self.dropped += 1;
            }
            if !queue.in_turn {
                queue.in_turn = true;
                self.turn.push_back(peer);
            }
        }
    }

    /// The next datagram to send, or `None` when every peer with waiting
    /// datagrams has its bytes in flight. Datagrams that waited longer than
    /// the expiry are dropped first. The caller reports the send's end with
    /// [`SendQueues::completed`].
    pub fn next(&mut self, now_ms: u64) -> Option<Sending<P>> {
        let stale_ms = now_ms.checked_sub(self.expiry_ms);
        for _ in 0..self.turn.len() {
            let peer = self.turn.pop_front()?;
            let Some(queue) = self.peers.get_mut(&peer) else {
                continue;
            };
            if let Some(stale_ms) = stale_ms {
                self.dropped += queue.expire(stale_ms) as u64;
            }
            let Some(front) = queue.front() else {
                queue.in_turn = false;
                if queue.in_flight == 0 {
                    self.peers.remove(&peer);
                }
                continue;
            };
            if queue.in_flight == 0 || queue.in_flight + front.bytes <= self.bytes_per_peer {
                let waiting = queue.pop().expect("queue has a front");
                queue.in_flight += waiting.bytes;
                self.turn.push_back(peer.clone());
                return Some(Sending {
                    peer,
                    bytes: waiting.bytes,
                    packet: waiting.packet,
                });
            }
            self.turn.push_back(peer);
        }
        None
    }

    /// Records that a send of `bytes` to `peer` that [`SendQueues::next`]
    /// returned has ended, sent or not.
    pub fn completed(&mut self, peer: &PeerId, bytes: usize) {
        let Some(queue) = self.peers.get_mut(peer) else {
            return;
        };
        queue.in_flight = queue.in_flight.saturating_sub(bytes);
        if queue.in_flight == 0 && !queue.in_turn {
            self.peers.remove(peer);
        }
    }

    /// Whether bulk datagrams wait for `peer`.
    pub fn bulk_waiting(&self, peer: &PeerId) -> bool {
        self.peers
            .get(peer)
            .is_some_and(|queue| !queue.classes[SendClass::Bulk as usize].is_empty())
    }

    /// Peers given bulk datagrams that no longer wait: their responses have
    /// all left, sent, dropped or expired. Pass each to
    /// `Node::responses_sent`.
    pub fn take_drained(&mut self) -> Vec<PeerId> {
        let drained: Vec<PeerId> = self
            .had_bulk
            .iter()
            .filter(|peer| !self.bulk_waiting(peer))
            .cloned()
            .collect();
        for peer in &drained {
            self.had_bulk.remove(peer);
        }
        drained
    }

    /// Datagrams waiting, for all peers.
    pub fn waiting(&self) -> usize {
        self.peers.values().map(PeerQueue::len).sum()
    }

    /// Datagrams dropped so far: over a peer's bound, or expired.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Drops every waiting datagram. Sends in flight are still counted
    /// until they complete.
    pub fn clear(&mut self) {
        for queue in self.peers.values_mut() {
            queue.classes.iter_mut().for_each(VecDeque::clear);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(name: &str) -> PeerId {
        PeerId(name.as_bytes().to_vec())
    }

    fn drain(queues: &mut SendQueues<&'static str>) -> Vec<&'static str> {
        let mut sent = Vec::new();
        while let Some(sending) = queues.next(0) {
            sent.push(sending.packet);
            queues.completed(&sending.peer, sending.bytes);
        }
        sent
    }

    #[test]
    fn a_peer_sends_control_then_live_then_bulk() {
        let mut queues = SendQueues::new(1, 64, 1_000);
        let a = peer("a");
        queues.push(
            [
                (a.clone(), SendClass::Bulk, 1, "bulk"),
                (a.clone(), SendClass::Live, 1, "live"),
                (a, SendClass::Control, 1, "control"),
            ],
            0,
        );
        assert_eq!(drain(&mut queues), ["control", "live", "bulk"]);
    }

    #[test]
    fn peers_take_turns_within_their_bytes_in_flight() {
        let mut queues = SendQueues::new(10, 64, 1_000);
        let (a, b) = (peer("a"), peer("b"));
        queues.push(
            [
                (a.clone(), SendClass::Live, 6, "a1"),
                (a.clone(), SendClass::Live, 6, "a2"),
                (b, SendClass::Live, 6, "b1"),
            ],
            0,
        );
        assert_eq!(queues.next(0).unwrap().packet, "a1");
        assert_eq!(queues.next(0).unwrap().packet, "b1");
        assert_eq!(queues.next(0), None, "a2 would put 12 bytes in flight to a");
        queues.completed(&a, 6);
        assert_eq!(queues.next(0).unwrap().packet, "a2");
    }

    #[test]
    fn a_datagram_larger_than_the_limit_goes_alone() {
        let mut queues = SendQueues::new(10, 64, 1_000);
        let a = peer("a");
        queues.push(
            [
                (a.clone(), SendClass::Bulk, 30, "large"),
                (a.clone(), SendClass::Bulk, 1, "small"),
            ],
            0,
        );
        assert_eq!(queues.next(0).unwrap().packet, "large");
        assert_eq!(queues.next(0), None);
        queues.completed(&a, 30);
        assert_eq!(queues.next(0).unwrap().packet, "small");
    }

    #[test]
    fn waiting_datagrams_expire_and_a_full_queue_drops_bulk_first() {
        let mut queues = SendQueues::new(1, 2, 1_000);
        let a = peer("a");
        queues.push(
            [
                (a.clone(), SendClass::Bulk, 1, "bulk"),
                (a.clone(), SendClass::Live, 1, "live"),
                (a.clone(), SendClass::Control, 1, "control"),
            ],
            0,
        );
        assert_eq!(queues.waiting(), 2);
        assert_eq!(queues.dropped(), 1);
        queues.push([(a, SendClass::Live, 1, "later")], 900);
        assert_eq!(queues.next(1_500).unwrap().packet, "later");
        assert_eq!(queues.waiting(), 0);
    }
}
