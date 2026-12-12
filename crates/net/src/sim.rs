//! Deterministic in-memory network.
//!
//! Delivery order, loss, and duplication are drawn from a seeded generator,
//! so a failing run is reproduced by its seed.

use std::collections::BTreeSet;

use crate::{Datagram, PeerId};

/// Simulated network between any number of endpoints.
#[derive(Debug)]
pub struct SimNet {
    state: u64,
    queue: Vec<Datagram>,
    blocked: BTreeSet<(PeerId, PeerId)>,
    drop_per_mille: u32,
    duplicate_per_mille: u32,
    delivered: u64,
    dropped: u64,
}

impl SimNet {
    /// Lossless network whose delivery order is determined by `seed`.
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed,
            queue: Vec::new(),
            blocked: BTreeSet::new(),
            drop_per_mille: 0,
            duplicate_per_mille: 0,
            delivered: 0,
            dropped: 0,
        }
    }

    /// Sets the probability, in thousandths, that a sent datagram is lost.
    pub fn set_drop_per_mille(&mut self, rate: u32) {
        self.drop_per_mille = rate;
    }

    /// Sets the probability, in thousandths, that a sent datagram is queued
    /// twice.
    pub fn set_duplicate_per_mille(&mut self, rate: u32) {
        self.duplicate_per_mille = rate;
    }

    /// Blocks traffic in both directions between every endpoint of `a` and
    /// every endpoint of `b`. Queued datagrams across the cut are discarded.
    pub fn partition(&mut self, a: &[PeerId], b: &[PeerId]) {
        for x in a {
            for y in b {
                self.blocked.insert((x.clone(), y.clone()));
                self.blocked.insert((y.clone(), x.clone()));
            }
        }
        let blocked = &self.blocked;
        let before = self.queue.len();
        self.queue
            .retain(|d| !blocked.contains(&(d.from.clone(), d.to.clone())));
        self.dropped += (before - self.queue.len()) as u64;
    }

    /// Removes every partition.
    pub fn heal(&mut self) {
        self.blocked.clear();
    }

    /// Submits a datagram.
    pub fn send(&mut self, datagram: Datagram) {
        if self
            .blocked
            .contains(&(datagram.from.clone(), datagram.to.clone()))
            || self.chance(self.drop_per_mille)
        {
            self.dropped += 1;
            return;
        }
        if self.chance(self.duplicate_per_mille) {
            self.queue.push(datagram.clone());
        }
        self.queue.push(datagram);
    }

    /// Removes and returns one queued datagram, chosen at random. Returns
    /// `None` when the network is idle.
    pub fn deliver(&mut self) -> Option<Datagram> {
        if self.queue.is_empty() {
            return None;
        }
        let index = (self.next() % self.queue.len() as u64) as usize;
        self.delivered += 1;
        Some(self.queue.swap_remove(index))
    }

    /// Number of datagrams in transit.
    pub fn in_transit(&self) -> usize {
        self.queue.len()
    }

    /// Datagrams delivered so far.
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Datagrams lost so far.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn chance(&mut self, per_mille: u32) -> bool {
        per_mille > 0 && self.next() % 1000 < u64::from(per_mille)
    }

    /// SplitMix64.
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datagram(from: u8, to: u8, tag: u8) -> Datagram {
        Datagram {
            from: PeerId(vec![from]),
            to: PeerId(vec![to]),
            bytes: vec![tag].into(),
        }
    }

    fn drain(net: &mut SimNet) -> Vec<u8> {
        std::iter::from_fn(|| net.deliver())
            .map(|d| d.bytes[0])
            .collect()
    }

    #[test]
    fn same_seed_same_order() {
        let run = |seed| {
            let mut net = SimNet::new(seed);
            (0..32).for_each(|tag| net.send(datagram(1, 2, tag)));
            drain(&mut net)
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
        let mut sorted = run(7);
        sorted.sort_unstable();
        assert_eq!(sorted, (0..32).collect::<Vec<u8>>());
    }

    #[test]
    fn partition_blocks_both_directions_until_healed() {
        let mut net = SimNet::new(1);
        net.send(datagram(1, 2, 0));
        net.partition(&[PeerId(vec![1])], &[PeerId(vec![2])]);
        net.send(datagram(1, 2, 1));
        net.send(datagram(2, 1, 2));
        net.send(datagram(1, 3, 3));
        assert_eq!(drain(&mut net), vec![3]);
        assert_eq!(net.dropped(), 3);
        net.heal();
        net.send(datagram(2, 1, 4));
        assert_eq!(drain(&mut net), vec![4]);
    }

    #[test]
    fn loss_and_duplication_rates_apply() {
        let mut net = SimNet::new(3);
        net.set_drop_per_mille(1000);
        net.send(datagram(1, 2, 0));
        assert_eq!(net.in_transit(), 0);
        net.set_drop_per_mille(0);
        net.set_duplicate_per_mille(1000);
        net.send(datagram(1, 2, 1));
        assert_eq!(drain(&mut net), vec![1, 1]);
    }
}
