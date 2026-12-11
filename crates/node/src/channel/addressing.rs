//! Positions of readable entries addressing a local identity.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use airc_crypto::Registry;
use airc_proto::MsgId;

use super::{Channel, Positioned, Reader};

#[derive(Default)]
pub(super) struct Index {
    through: usize,
    pub(super) positions: BTreeSet<usize>,
    references: BTreeSet<MsgId>,
    /// The last cursor and its unread fingerprint, if measured.
    unread_revision: Option<(u64, Option<u64>)>,
    pub(super) dirty: bool,
}

const INDEX_BATCH: usize = 256;

impl Channel {
    /// Membership, forks, and retention can change whether an older entry
    /// is readable, including whether it still supplies a thread root.
    pub(super) fn invalidate_addressing(&mut self) {
        self.stream_invalidated = true;
        for view in self.views.values_mut() {
            view.addressed.dirty = true;
        }
    }

    pub(crate) fn take_stream_invalidation(&mut self) -> bool {
        std::mem::take(&mut self.stream_invalidated)
    }

    pub(crate) fn invalidate_addressing_for(&mut self, reader: &airc_crypto::PublicKey) {
        if let Some(view) = self.views.get_mut(reader) {
            view.addressed.dirty = true;
        }
    }

    pub(crate) fn refresh_addressed(&mut self, reader: Reader<'_>, registry: &Registry) -> bool {
        let Some(view) = self.views.get(reader.identity) else {
            return false;
        };
        // Late targets can change the roots or hop counts of earlier entries.
        let dirty = view.addressed.dirty
            || view.order[view.addressed.through..]
                .iter()
                .any(|id| view.addressed.references.contains(id));
        let through = if dirty { 0 } else { view.addressed.through };
        let len = view.order.len();
        if !dirty && through >= len {
            return false;
        }
        let mut references = BTreeSet::new();
        let additions = self.matching_positions(reader, through..len, registry, &mut references);
        let index = &mut self
            .views
            .get_mut(reader.identity)
            .expect("reader view")
            .addressed;
        let changed = if dirty {
            let positions = additions.into_iter().collect();
            let before = std::mem::replace(&mut index.positions, positions);
            index.references = references;
            before != index.positions
        } else {
            let changed = !additions.is_empty();
            index.positions.extend(additions);
            index.references.extend(references);
            changed
        };
        index.dirty = false;
        index.through = len;
        if changed {
            index.unread_revision = None;
        }
        changed
    }

    pub(crate) fn refresh_addressed_thread(
        &mut self,
        reader: Reader<'_>,
        root: &MsgId,
        registry: &Registry,
    ) -> bool {
        if !self
            .entry(root)
            .is_some_and(|entry| entry.envelope.sub.is_none())
        {
            return false;
        }
        let Some(view) = self.views.get(reader.identity) else {
            return false;
        };
        let through = view.addressed.through;
        let changed: Vec<_> = self
            .reply_positions(&reader, None, root, registry)
            .into_iter()
            .map(|(position, _)| position)
            .filter(|position| *position < through)
            .collect();
        let additions: BTreeSet<_> = self
            .matching_positions(
                reader,
                changed.iter().copied(),
                registry,
                &mut BTreeSet::new(),
            )
            .into_iter()
            .collect();
        let index = &mut self
            .views
            .get_mut(reader.identity)
            .expect("reader view")
            .addressed;
        let mut modified = false;
        for position in changed {
            modified |= if additions.contains(&position) {
                index.positions.insert(position)
            } else {
                index.positions.remove(&position)
            };
        }
        if modified {
            index.unread_revision = None;
        }
        modified
    }

    fn matching_positions(
        &mut self,
        reader: Reader<'_>,
        mut positions: impl Iterator<Item = usize>,
        registry: &Registry,
        references: &mut BTreeSet<MsgId>,
    ) -> Vec<usize> {
        let mut matching = Vec::new();
        loop {
            let batch: Vec<_> = positions.by_ref().take(INDEX_BATCH).collect();
            if batch.is_empty() {
                return matching;
            }
            for Positioned {
                position, id, body, ..
            } in self.read_positions(
                reader,
                None,
                batch.into_iter(),
                INDEX_BATCH,
                registry,
                false,
            ) {
                if let Some(target) = body.refers_to() {
                    references.insert(target.clone());
                }
                let envelope = &self.entries[&id].envelope;
                if envelope.addresses(&body, reader.identity, reader.owner)
                    || self.thread_addresses(&reader, &id, &body, registry)
                {
                    matching.push(position as usize - 1);
                }
            }
        }
    }

    pub(crate) fn addressed_revision(
        &mut self,
        reader: Reader<'_>,
        after: u64,
        registry: &Registry,
    ) -> Option<u64> {
        self.refresh_addressed(reader, registry);
        let view = self.views.get_mut(reader.identity)?;
        let index = &mut view.addressed;
        if let Some((cursor, fingerprint)) = index.unread_revision
            && cursor == after
        {
            return fingerprint;
        }
        let start = usize::try_from(after).unwrap_or(usize::MAX);
        let mut positions = index.positions.range(start..).peekable();
        let fingerprint = positions.peek().is_some().then(|| {
            #[expect(
                clippy::disallowed_types,
                reason = "the fingerprint is process-local and never stored or sent"
            )]
            let mut hash = DefaultHasher::new();
            for &position in positions {
                (position as u64 + 1, &view.order[position]).hash(&mut hash);
            }
            hash.finish()
        });
        index.unread_revision = Some((after, fingerprint));
        fingerprint
    }

    pub(crate) fn addressed(
        &mut self,
        reader: Reader<'_>,
        after: u64,
        limit: usize,
        registry: &Registry,
    ) -> Vec<Positioned> {
        self.refresh_addressed(reader, registry);
        let mut start = usize::try_from(after).unwrap_or(usize::MAX);
        let mut items = Vec::new();
        while items.len() < limit {
            let Some(view) = self.views.get(reader.identity) else {
                break;
            };
            let remaining = limit - items.len();
            let positions: Vec<_> = view
                .addressed
                .positions
                .range(start..)
                .take(remaining.min(INDEX_BATCH))
                .copied()
                .collect();
            let Some(last) = positions.last() else {
                break;
            };
            start = last + 1;
            items.extend(self.read_positions(
                reader,
                None,
                positions.into_iter(),
                remaining,
                registry,
                false,
            ));
        }
        items
    }
}
