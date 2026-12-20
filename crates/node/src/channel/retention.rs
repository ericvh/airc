//! Per-replica content retention on signed key-epoch boundaries.

use std::sync::Arc;

use airc_proto::{Chain, Envelope};

use super::Channel;

/// One replica's history storage policy for a channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Retention {
    /// Requested cutoff in Unix milliseconds. None retains all history.
    pub since_ms: Option<u64>,
    /// Start of the newest known epoch at or before the requested cutoff.
    pub epoch_ms: Option<u64>,
}

impl Channel {
    pub(crate) fn retention(&self) -> Retention {
        self.retention
    }

    pub(crate) fn set_retention(&mut self, since_ms: Option<u64>) -> Retention {
        self.retention.since_ms = since_ms;
        self.refresh_retention();
        self.retention
    }

    pub(super) fn refresh_retention(&mut self) {
        let floor = self.retention_floor(self.retention.since_ms);
        if floor == self.retention.epoch_ms {
            return;
        }
        self.retention.epoch_ms = floor;
        let Some(floor) = floor else {
            return;
        };
        let pruned: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.is_signed() && !self.retains_at(&entry.envelope, Some(floor))
            })
            .map(|(id, _)| id.clone())
            .collect();
        self.pruned |= !pruned.is_empty();
        if !pruned.is_empty() {
            self.invalidate_addressing();
        }
        for id in pruned {
            let entry = self.entries.get_mut(&id).expect("held");
            entry.held = super::Held::Unsigned;
            entry.shed = None;
            self.summary.take();
            self.unsaved.insert(id.clone());
            if let Some(body) = Arc::make_mut(&mut entry.envelope).body.sealed_mut() {
                body.ciphertext = Vec::new();
            }
            self.opened.remove(&id);
        }
    }

    pub(crate) fn take_pruned(&mut self) -> bool {
        std::mem::take(&mut self.pruned)
    }

    pub(crate) fn retention_floor(&mut self, since_ms: Option<u64>) -> Option<u64> {
        let since = since_ms?;
        let current = (!self.is_direct()).then(|| self.acl.current());
        self.epochs
            .keys()
            .filter(|id| {
                current
                    .as_ref()
                    .is_none_or(|state| state.valid.contains(id))
            })
            .filter_map(|id| self.entries.get(id).map(|e| e.envelope.timestamp_ms))
            .filter(|time| *time <= since)
            .max()
    }

    pub(crate) fn retains_at(&self, envelope: &Envelope, floor: Option<u64>) -> bool {
        let (Some(floor), Some(body)) = (floor, envelope.body.sealed()) else {
            return true;
        };
        body.chain == Chain::Control
            || self
                .entries
                .get(&body.epoch)
                .is_none_or(|epoch| epoch.envelope.timestamp_ms >= floor)
    }
}
