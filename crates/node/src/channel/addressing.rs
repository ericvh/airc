//! Positions of readable entries addressing a local identity.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use airc_crypto::Registry;
use airc_proto::MsgId;

use super::{Channel, Positioned, Reader, View};

#[derive(Default)]
pub(super) struct Index {
    through: usize,
    pub(super) positions: BTreeSet<usize>,
    references: BTreeSet<MsgId>,
    /// The last cursor and its unread fingerprint, if measured.
    unread_revision: Option<(u64, Option<u64>)>,
    pub(super) dirty: bool,
}

pub(super) struct SubIndexes {
    indexes: BTreeMap<MsgId, Index>,
    pending: BTreeSet<MsgId>,
    rebuild: bool,
}

impl Default for SubIndexes {
    fn default() -> Self {
        Self {
            indexes: BTreeMap::new(),
            pending: BTreeSet::new(),
            rebuild: true,
        }
    }
}

impl SubIndexes {
    pub(super) fn queue(&mut self, sub: &MsgId, refetched: bool) {
        self.pending.insert(sub.clone());
        if refetched && let Some(index) = self.indexes.get_mut(sub) {
            index.dirty = true;
        }
    }
}

impl View {
    fn addressed_in(&self, sub: Option<&MsgId>) -> Option<&Index> {
        match sub {
            Some(sub) => self.sub_addressed.indexes.get(sub),
            None => Some(&self.addressed),
        }
    }

    fn addressed_in_mut(&mut self, sub: Option<&MsgId>) -> &mut Index {
        match sub {
            Some(sub) => self.sub_addressed.indexes.entry(sub.clone()).or_default(),
            None => &mut self.addressed,
        }
    }

    fn invalidate_addresses(&mut self) {
        self.addressed.dirty = true;
        self.sub_addressed.rebuild = true;
        // What changes addressing, membership, revisions, forks, retention
        // or the archive, can change what counts as unread.
        self.forget_counted();
    }
}

const INDEX_BATCH: usize = 256;

impl Channel {
    /// Membership, forks, and retention can change whether an older entry
    /// is readable, including whether it still supplies a thread root.
    pub(super) fn invalidate_addressing(&mut self) {
        self.stream_invalidated = true;
        for view in self.views.values_mut() {
            view.invalidate_addresses();
        }
    }

    pub(crate) fn take_stream_invalidation(&mut self) -> bool {
        std::mem::take(&mut self.stream_invalidated)
    }

    pub(crate) fn invalidate_addressing_for(&mut self, reader: &airc_crypto::PublicKey) {
        if let Some(view) = self.views.get_mut(reader) {
            view.invalidate_addresses();
        }
    }

    pub(crate) fn refresh_addressed(&mut self, reader: Reader<'_>, registry: &Registry) -> bool {
        self.refresh_addressed_in(reader, None, registry)
    }

    pub(crate) fn refresh_sub_addresses(
        &mut self,
        reader: Reader<'_>,
        registry: &Registry,
    ) -> bool {
        let Some(view) = self.views.get_mut(reader.identity) else {
            return false;
        };
        let mut pending = std::mem::take(&mut view.sub_addressed.pending);
        if std::mem::take(&mut view.sub_addressed.rebuild) {
            pending.extend(view.tagged.keys().cloned());
            for index in view.sub_addressed.indexes.values_mut() {
                index.dirty = true;
            }
        }
        let mut changed = false;
        for sub in &pending {
            changed |= self.refresh_addressed_in(reader, Some(sub), registry);
        }
        changed
    }

    pub(crate) fn indexed_sub_addresses(&self, reader: &airc_crypto::PublicKey) -> Vec<MsgId> {
        self.views
            .get(reader)
            .into_iter()
            .flat_map(|view| {
                view.sub_addressed
                    .indexes
                    .iter()
                    .filter(|(_, index)| !index.positions.is_empty())
                    .map(|(sub, _)| sub.clone())
            })
            .collect()
    }

    fn refresh_addressed_in(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        registry: &Registry,
    ) -> bool {
        let Some(view) = self.views.get(reader.identity) else {
            return false;
        };
        let order = view.stream(sub, &self.order);
        // Late targets can change the roots or hop counts of earlier entries.
        let (dirty, through) = view.addressed_in(sub).map_or((false, 0), |index| {
            let dirty = index.dirty
                || order
                    .range(index.through..order.len())
                    .iter()
                    .any(|id| index.references.contains(id));
            (dirty, if dirty { 0 } else { index.through })
        });
        let len = order.len();
        if !dirty && through >= len {
            return false;
        }
        let mut references = BTreeSet::new();
        let additions =
            self.matching_positions(reader, sub, through..len, registry, &mut references);
        let index = self
            .views
            .get_mut(reader.identity)
            .expect("reader view")
            .addressed_in_mut(sub);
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
        sub: Option<&MsgId>,
        root: &MsgId,
        registry: &Registry,
    ) -> bool {
        let Some(index) = self
            .views
            .get(reader.identity)
            .and_then(|view| view.addressed_in(sub))
        else {
            return false;
        };
        let through = index.through;
        let changed: Vec<_> = self
            .reply_positions(&reader, sub, root, registry)
            .into_iter()
            .map(|(position, _)| position)
            .filter(|position| *position < through)
            .collect();
        let additions: BTreeSet<_> = self
            .matching_positions(
                reader,
                sub,
                changed.iter().copied(),
                registry,
                &mut BTreeSet::new(),
            )
            .into_iter()
            .collect();
        let index = self
            .views
            .get_mut(reader.identity)
            .expect("reader view")
            .addressed_in_mut(sub);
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
        sub: Option<&MsgId>,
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
            for item in
                self.read_positions(reader, sub, batch.into_iter(), INDEX_BATCH, registry, false)
            {
                if let Some(target) = item.body.refers_to() {
                    references.insert(target.clone());
                }
                if self.indexes_address(&reader, sub, &item, registry) {
                    matching.push(item.position as usize - 1);
                }
            }
        }
    }

    fn indexes_address(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        item: &Positioned,
        registry: &Registry,
    ) -> bool {
        let id = &item.id;
        let body = &item.body;
        if sub.is_none() {
            return self.entries[id]
                .envelope
                .addresses(body, reader.identity, reader.owner)
                || self.thread_addresses(reader, id, body, registry);
        }
        if !self.thread_addresses(reader, id, body, registry) {
            return false;
        }
        // An explicit mention is represented by the signed notice at the
        // original send. A later edit cannot create a second ACK target.
        if item.revision.edited.is_none() {
            return !self.entries[id]
                .envelope
                .addresses(body, reader.identity, reader.owner);
        }
        self.raw_body(reader.identity, id, registry)
            .is_some_and(|original| {
                !self.entries[id]
                    .envelope
                    .addresses(&original, reader.identity, reader.owner)
            })
    }

    pub(crate) fn addressed_revision(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        after: u64,
        registry: &Registry,
    ) -> Option<u64> {
        self.refresh_addressed_in(reader, sub, registry);
        let view = self.views.get(reader.identity)?;
        let index = view.addressed_in(sub)?;
        if let Some((cursor, fingerprint)) = index.unread_revision
            && cursor == after
        {
            return fingerprint;
        }
        let start = usize::try_from(after).unwrap_or(usize::MAX);
        let order = view.stream(sub, &self.order);
        let mut positions = index.positions.range(start..).peekable();
        let fingerprint = positions.peek().is_some().then(|| {
            #[expect(
                clippy::disallowed_types,
                reason = "the fingerprint is process-local and never stored or sent"
            )]
            let mut hash = DefaultHasher::new();
            for &position in positions {
                (position as u64 + 1, order.get(position)).hash(&mut hash);
            }
            hash.finish()
        });
        self.views
            .get_mut(reader.identity)
            .expect("reader view")
            .addressed_in_mut(sub)
            .unread_revision = Some((after, fingerprint));
        fingerprint
    }

    pub(crate) fn addressed(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        after: u64,
        limit: usize,
        registry: &Registry,
    ) -> Vec<Positioned> {
        self.refresh_addressed_in(reader, sub, registry);
        let mut start = usize::try_from(after).unwrap_or(usize::MAX);
        let mut items = Vec::new();
        while items.len() < limit {
            let Some(view) = self.views.get(reader.identity) else {
                break;
            };
            let remaining = limit - items.len();
            let Some(index) = view.addressed_in(sub) else {
                break;
            };
            let positions: Vec<_> = index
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
                sub,
                positions.into_iter(),
                remaining,
                registry,
                false,
            ));
        }
        items
    }
}
