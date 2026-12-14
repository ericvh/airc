//! Ancestors of each ACL operation, as bitmaps over local indexes.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use roaring::RoaringBitmap;

use airc_proto::MsgId;

use super::AclEntry;

thread_local! {
    /// Whether [`AclGraph`](super::AclGraph) encodes and decodes its ancestry as checkpoint
    /// versions 3 to 8 did.
    static INLINE_ANCESTRY: Cell<bool> = const { Cell::new(false) };
}

/// Runs `encoding` with ACL graphs encoded and decoded as checkpoint
/// versions 3 to 8 did: with the ancestors of every operation in the
/// state. Decoding discards them and derives them again.
pub(crate) fn inline_ancestry<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            INLINE_ANCESTRY.set(self.0);
        }
    }
    let _reset = Reset(INLINE_ANCESTRY.replace(true));
    encoding()
}

/// Strict ancestors of each operation ever inserted, as sets of local
/// indexes. An ID receives an index when an operation or a reference first
/// names it. Indexes are not saved and are converted back to IDs before
/// resolution, so their assignment does not affect derived state.
#[derive(Default)]
pub(super) struct Ancestry {
    index: HashMap<MsgId, u32>,
    ids: Vec<MsgId>,
    /// By index; none for an ID named only as a reference.
    of: Vec<Option<RoaringBitmap>>,
}

impl Ancestry {
    fn intern(&mut self, id: &MsgId) -> u32 {
        if let Some(index) = self.index.get(id) {
            return *index;
        }
        let index = u32::try_from(self.ids.len()).expect("fewer than 2^32 ACL operations");
        self.index.insert(id.clone(), index);
        self.ids.push(id.clone());
        self.of.push(None);
        index
    }

    pub(super) fn insert(&mut self, id: &MsgId, parents: &[MsgId]) {
        let mut set = RoaringBitmap::new();
        for parent in parents {
            let index = self.intern(parent);
            if let Some(above) = &self.of[index as usize] {
                set |= above;
            }
            set.insert(index);
        }
        // Ancestors are mostly runs of indexes assigned in arrival order.
        set.optimize();
        let index = self.intern(id);
        self.of[index as usize] = Some(set);
    }

    pub(super) fn get(&self, id: &MsgId) -> Option<Ancestors<'_>> {
        let index = *self.index.get(id)?;
        let set = self.of[index as usize].as_ref()?;
        Some(Ancestors {
            ancestry: self,
            set,
        })
    }

    pub(super) fn ids<'a>(&'a self, set: &'a RoaringBitmap) -> impl Iterator<Item = &'a MsgId> {
        set.iter().map(|index| &self.ids[index as usize])
    }

    /// The ancestry of `ops` and `archive`, inserted in a topological
    /// order: the same sets of ancestors as inserting them as they arrived.
    pub(super) fn derive(
        ops: &BTreeMap<MsgId, AclEntry>,
        archive: &BTreeMap<MsgId, AclEntry>,
    ) -> Self {
        let held = |id: &MsgId| ops.get(id).or_else(|| archive.get(id));
        let mut ancestry = Self::default();
        let mut entered: HashSet<&MsgId> = HashSet::new();
        let mut placed: HashSet<&MsgId> = HashSet::new();
        for root in ops.keys().chain(archive.keys()) {
            // Depth first: an operation is inserted after its held parents.
            let mut stack: Vec<(&MsgId, bool)> = vec![(root, false)];
            while let Some((id, expanded)) = stack.pop() {
                let Some(entry) = held(id) else { continue };
                if expanded {
                    placed.insert(id);
                    ancestry.insert(id, &entry.auth);
                    continue;
                }
                // An ID entered and not placed is on the stack below: a
                // cycle, which content-addressed IDs cannot form.
                if !entered.insert(id) {
                    continue;
                }
                stack.push((id, true));
                stack.extend(
                    entry
                        .auth
                        .iter()
                        .filter(|parent| !placed.contains(parent))
                        .map(|parent| (parent, false)),
                );
            }
        }
        ancestry
    }
}

impl serde::Serialize for Ancestry {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !INLINE_ANCESTRY.get() {
            return serializer.serialize_unit();
        }
        let inline: BTreeMap<&MsgId, BTreeSet<&MsgId>> = self
            .ids
            .iter()
            .zip(&self.of)
            .filter_map(|(id, set)| Some((id, self.ids(set.as_ref()?).collect())))
            .collect();
        serde::Serialize::serialize(&inline, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Ancestry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if INLINE_ANCESTRY.get() {
            <BTreeMap<MsgId, BTreeSet<MsgId>>>::deserialize(deserializer)?;
        } else {
            <()>::deserialize(deserializer)?;
        }
        Ok(Self::default())
    }
}

/// The strict ancestors of one operation.
#[derive(Clone, Copy)]
pub(super) struct Ancestors<'a> {
    ancestry: &'a Ancestry,
    pub(super) set: &'a RoaringBitmap,
}

impl Ancestors<'_> {
    pub(super) fn contains(&self, id: &MsgId) -> bool {
        self.ancestry
            .index
            .get(id)
            .is_some_and(|index| self.set.contains(*index))
    }
}

#[cfg(test)]
mod tests {
    use super::super::AclGraph;
    use super::super::tests::{A, create, grant};
    use super::*;
    use crate::testing::{id, key};
    use airc_proto::Role;
    use airc_proto::{decode_strict, encode};
    use proptest::prelude::*;

    #[test]
    #[ignore = "isolated storage for sequential and interleaved ACL ancestor sets"]
    fn benchmark_ancestry_layout() {
        use airc_crypto::{
            Digest,
            suites::{Classic, Hybrid},
        };
        use std::time::Instant;
        for suite in [Classic::ID, Hybrid::ID] {
            let ids = (0..10_000u32)
                .map(|i| {
                    let mut bytes = vec![0; 32];
                    bytes[..4].copy_from_slice(&i.to_le_bytes());
                    MsgId(Digest::new(suite, bytes))
                })
                .collect::<Vec<_>>();
            for branches in [1, 2, 8] {
                let mut ancestry = Ancestry::default();
                let start = Instant::now();
                for (n, id) in ids.iter().enumerate() {
                    let parents = if n == 0 {
                        &[][..]
                    } else {
                        std::slice::from_ref(&ids[n.saturating_sub(branches)])
                    };
                    ancestry.insert(id, parents);
                }
                let insert = start.elapsed();
                let mut storage = 0;
                let mut cardinality = 0;
                for (i, id) in ids.iter().enumerate() {
                    let set = ancestry.get(id).unwrap().set;
                    assert_eq!(set.len(), i.div_ceil(branches) as u64);
                    let stats = set.statistics();
                    storage += stats.n_bytes_array_containers
                        + stats.n_bytes_bitset_containers
                        + stats.n_bytes_run_containers;
                    cardinality += set.len();
                }
                println!(
                    "suite={} branches={branches} operations={} ancestors={cardinality} container_bytes={storage} insert_us={}",
                    suite.0,
                    ids.len(),
                    insert.as_micros()
                );
            }
        }
    }

    /// Operation `n` of a random graph: the genesis, then grants by the
    /// creator that cite the earlier operations `parents` selects.
    fn operation(n: u8, parents: u32) -> (u8, AclEntry) {
        let auth: Vec<MsgId> = (0..n)
            .filter(|parent| parents & (1 << parent) != 0 || *parent + 1 == n)
            .map(id)
            .collect();
        let op = if n == 0 {
            create()
        } else {
            grant(20 + n, Role::Writer)
        };
        let entry = AclEntry {
            author: key(A),
            seq: u64::from(n),
            auth,
            op,
        };
        (n, entry)
    }

    /// Inserts `ops` in a topological order that `picks` chooses.
    fn arrive(ops: &[(u8, AclEntry)], picks: &[usize]) -> AclGraph {
        let mut graph = AclGraph::default();
        let mut waiting: Vec<&(u8, AclEntry)> = ops.iter().collect();
        let mut picks = picks.iter().cycle();
        while !waiting.is_empty() {
            let ready: Vec<usize> = (0..waiting.len())
                .filter(|i| {
                    waiting[*i]
                        .1
                        .auth
                        .iter()
                        .all(|parent| graph.contains(parent))
                })
                .collect();
            let chosen = ready[picks.next().unwrap_or(&0) % ready.len()];
            let (n, entry) = waiting.remove(chosen);
            graph.insert(id(*n), entry.clone());
        }
        graph
    }

    /// Strict ancestors by walking the references.
    fn reference(ops: &[(u8, AclEntry)], of: u8) -> BTreeSet<MsgId> {
        let mut found = BTreeSet::new();
        let mut stack = ops[usize::from(of)].1.auth.clone();
        while let Some(next) = stack.pop() {
            if found.insert(next.clone()) {
                let n = ops.iter().find(|(n, _)| id(*n) == next).unwrap();
                stack.extend(n.1.auth.iter().cloned());
            }
        }
        found
    }

    fn assert_same(ops: &[(u8, AclEntry)], left: &mut AclGraph, right: &mut AclGraph) {
        let ids: Vec<MsgId> = ops.iter().map(|(n, _)| id(*n)).collect();
        assert_eq!(left.heads(), right.heads());
        for (n, head) in ids.iter().enumerate() {
            let above = reference(ops, n as u8);
            for other in &ids {
                let covered = head == other || above.contains(other);
                assert_eq!(left.covers(std::slice::from_ref(head), other), covered);
                assert_eq!(right.covers(std::slice::from_ref(head), other), covered);
            }
            let heads = [head.clone()];
            assert_eq!(left.state_at(&heads), right.state_at(&heads));
            assert_eq!(left.historical(&heads), right.historical(&heads));
        }
        assert_eq!(left.current(), right.current());
    }

    proptest! {
        /// The ancestry derived when a graph is decoded answers as the one
        /// built while operations arrived, whatever their order, before
        /// and after a removal moves operations to the archive.
        #[test]
        fn derived_ancestry_matches_arrival(
            parents in prop::collection::vec(any::<u32>(), 1..20),
            first in prop::collection::vec(0usize..20, 1..20),
            second in prop::collection::vec(0usize..20, 1..20),
            cut in 1u64..24,
        ) {
            let ops: Vec<(u8, AclEntry)> = parents
                .iter()
                .enumerate()
                .map(|(n, mask)| operation(n as u8, *mask))
                .collect();
            let mut graph = arrive(&ops, &first);
            let mut other = arrive(&ops, &second);
            assert_same(&ops, &mut graph, &mut other);
            let bytes = encode(&graph).unwrap();
            let mut decoded: AclGraph = decode_strict(&bytes).unwrap();
            assert_same(&ops, &mut graph, &mut decoded);
            let inline = inline_ancestry(|| encode(&graph)).unwrap();
            prop_assert!(inline.len() >= bytes.len());
            let mut earlier: AclGraph = inline_ancestry(|| decode_strict(&inline)).unwrap();
            assert_same(&ops, &mut graph, &mut earlier);
            prop_assert_eq!(encode(&earlier).unwrap(), bytes);

            graph.remove_where(|_, seq| seq >= cut);
            let mut decoded: AclGraph = decode_strict(&encode(&graph).unwrap()).unwrap();
            assert_same(&ops, &mut graph, &mut decoded);
        }
    }
}
