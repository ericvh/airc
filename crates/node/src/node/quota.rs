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
        let cost = bytes.saturating_mul(TOKEN);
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
