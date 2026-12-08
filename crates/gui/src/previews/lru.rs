//! A map that keeps its entries in order of use, oldest first.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

/// Entries by key, each stamped with the order of its last insertion or
/// touch. The caller evicts by its own bound.
pub(crate) struct Lru<K, V> {
    entries: HashMap<K, (u64, V)>,
    /// Keys by stamp, oldest first.
    order: BTreeMap<u64, K>,
    next: u64,
}

impl<K, V> Default for Lru<K, V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            next: 0,
        }
    }
}

impl<K: Clone + Eq + Hash, V> Lru<K, V> {
    /// The number of entries.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The value of `key`, without marking it used.
    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|(_, value)| value)
    }

    /// The value of `key` to change in place, without marking it used.
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries.get_mut(key).map(|(_, value)| value)
    }

    /// Whether `key` has an entry.
    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// Sets `key` to `value` as the newest entry. Returns the value it
    /// replaces.
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        let old = self.remove(&key);
        let stamp = self.stamp();
        self.order.insert(stamp, key.clone());
        self.entries.insert(key, (stamp, value));
        old
    }

    /// Removes the entry of `key` and returns its value.
    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let (stamp, value) = self.entries.remove(key)?;
        self.order.remove(&stamp);
        Some(value)
    }

    /// Marks `key` as the newest entry, if it has one.
    pub(crate) fn touch(&mut self, key: &K) {
        let stamp = self.stamp();
        if let Some((old, _)) = self.entries.get_mut(key) {
            let key = self.order.remove(old).expect("stamped key");
            *old = stamp;
            self.order.insert(stamp, key);
        }
    }

    /// Removes and returns the oldest entry whose key `evictable` accepts.
    pub(crate) fn pop_oldest(&mut self, evictable: impl Fn(&K) -> bool) -> Option<(K, V)> {
        let key = self.order.values().find(|key| evictable(key))?.clone();
        let value = self.remove(&key)?;
        Some((key, value))
    }

    /// The entries in no particular order.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries.iter().map(|(key, (_, value))| (key, value))
    }

    fn stamp(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_leave_oldest_first_and_a_touch_or_insert_renews_them() {
        let mut lru = Lru::default();
        for key in 0..4 {
            lru.insert(key, key * 10);
        }
        lru.touch(&0);
        assert_eq!(lru.insert(1, 11), Some(10));
        lru.touch(&9);
        assert_eq!(lru.pop_oldest(|_| true), Some((2, 20)));
        // A key the caller keeps is passed over.
        assert_eq!(lru.pop_oldest(|key| *key != 3), Some((0, 0)));
        assert_eq!(lru.remove(&1), Some(11));
        assert_eq!(lru.len(), 1);
        assert_eq!(lru.get(&3), Some(&30));
        assert!(lru.pop_oldest(|key| *key != 3).is_none());
    }
}
