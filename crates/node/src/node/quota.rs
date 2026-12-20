//! Per-owner and per-channel token buckets for incoming envelopes.

use airc_crypto::PublicKey;
use airc_proto::ChannelId;

use super::Node;

/// The bucket tracks thousandths so that rates expressed per second can
/// accrue every millisecond without losing fractional tokens.
const TOKEN: u64 = 1_000;

/// Bound on what a node accepts from one owner in one channel.
///
/// The allowance is a token bucket per owner and channel: it starts full
/// and refills continuously. An envelope that does not fit is dropped; the
/// sync exchange offers it again later. The bound is local policy and has
/// no effect on which entries are valid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quota {
    /// Envelopes accepted at once.
    pub burst_entries: u64,
    /// Envelopes regained per second.
    pub entries_per_second: u64,
    /// Bytes accepted at once.
    pub burst_bytes: u64,
    /// Bytes regained per second.
    pub bytes_per_second: u64,
}

impl Default for Quota {
    fn default() -> Self {
        Self {
            burst_entries: 4096,
            entries_per_second: 32,
            burst_bytes: 16 << 20,
            bytes_per_second: 128 << 10,
        }
    }
}

/// Remaining allowance of one owner in one channel, in thousandths.
pub(super) struct Bucket {
    entries: u64,
    bytes: u64,
    at_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QuotaAction {
    Check,
    Charge,
}

impl Quota {
    fn capacity(self) -> (u64, u64) {
        (
            self.burst_entries.saturating_mul(TOKEN),
            self.burst_bytes.saturating_mul(TOKEN),
        )
    }
}

impl Bucket {
    fn refilled(&self, quota: Quota, now_ms: u64) -> (u64, u64) {
        let elapsed = now_ms.saturating_sub(self.at_ms);
        (
            self.entries
                .saturating_add(elapsed.saturating_mul(quota.entries_per_second)),
            self.bytes
                .saturating_add(elapsed.saturating_mul(quota.bytes_per_second)),
        )
    }
}

impl Node {
    /// Sets the bound on what is accepted from one owner in one channel.
    /// `None` removes it.
    pub fn set_quota(&mut self, quota: Option<Quota>) {
        self.quota = quota;
        self.buckets.clear();
    }

    /// Number of envelopes dropped for exceeding the quota.
    pub fn throttled(&self) -> u64 {
        self.throttled
    }

    /// Whether one envelope of `bytes` fits the allowance of `owner` in
    /// `channel`. A charge also deducts the cost from the allowance.
    pub(super) fn admit(
        &mut self,
        channel: &ChannelId,
        owner: &PublicKey,
        bytes: u64,
        now_ms: u64,
        action: QuotaAction,
    ) -> bool {
        let Some(quota) = self.quota else {
            return true;
        };
        let (max_entries, max_bytes) = quota.capacity();
        let cost = bytes.saturating_mul(TOKEN);
        // A check before verification leaves the allowances as they are:
        // the envelope may be forged in the name of the owner's member. It
        // counts a refusal, as every envelope dropped for the quota counts.
        if action == QuotaAction::Check {
            let (entries, available_bytes) = self
                .buckets
                .get(&(channel.clone(), owner.clone()))
                .map_or((max_entries, max_bytes), |bucket| {
                    bucket.refilled(quota, now_ms)
                });
            let fits = max_entries.min(entries) >= TOKEN && max_bytes.min(available_bytes) >= cost;
            if !fits {
                self.throttled += 1;
            }
            return fits;
        }
        let bucket = self
            .buckets
            .entry((channel.clone(), owner.clone()))
            .or_insert(Bucket {
                entries: max_entries,
                bytes: max_bytes,
                at_ms: now_ms,
            });
        let (entries, available_bytes) = bucket.refilled(quota, now_ms);
        bucket.at_ms = bucket.at_ms.max(now_ms);
        bucket.entries = max_entries.min(entries);
        bucket.bytes = max_bytes.min(available_bytes);
        if bucket.entries < TOKEN || bucket.bytes < cost {
            self.throttled += 1;
            return false;
        }
        if action == QuotaAction::Charge {
            bucket.entries -= TOKEN;
            bucket.bytes -= cost;
        }
        true
    }

    /// Forgets the allowances that have refilled.
    pub(super) fn prune_buckets(&mut self, now_ms: u64) {
        let Some(quota) = self.quota else {
            self.buckets.clear();
            return;
        };
        let (max_entries, max_bytes) = quota.capacity();
        self.buckets.retain(|_, bucket| {
            let (entries, bytes) = bucket.refilled(quota, now_ms);
            entries < max_entries || bytes < max_bytes
        });
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::suites::Classic;
    use airc_crypto::{Registry, SeededEntropy, Suite};
    use airc_net::PeerId;
    use airc_proto::{ChannelId, TransportKind};

    use super::{Quota, QuotaAction};

    /// A check before verification, which a forged envelope can cause,
    /// leaves every allowance as it was; a charge after it spends one.
    #[test]
    fn a_check_before_verification_leaves_the_allowances() {
        let mut entropy = SeededEntropy::new(b"quota check");
        let (_, owner) = Classic.sig_keygen(&mut entropy).unwrap();
        let mut node = super::Node::new(
            Registry::default(),
            PeerId(vec![0]),
            TransportKind::InMemory,
            Box::new(entropy),
        );
        node.set_quota(Some(Quota {
            burst_entries: 1,
            entries_per_second: 1,
            burst_bytes: 1 << 10,
            bytes_per_second: 1 << 10,
        }));
        let channel = ChannelId::Group(airc_crypto::Digest::new(Classic::ID, vec![1; 32]));
        assert!(node.admit(&channel, &owner, 100, 5, QuotaAction::Check));
        assert!(node.buckets.is_empty());
        assert!(node.admit(&channel, &owner, 100, 5, QuotaAction::Charge));
        assert_eq!(node.buckets.len(), 1);
        assert!(!node.admit(&channel, &owner, 100, 5, QuotaAction::Check));
        assert_eq!(node.throttled(), 1);
    }
}
