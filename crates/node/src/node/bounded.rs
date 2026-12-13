//! Bounded maps of recent state kept per endpoint or per request.

use std::collections::BTreeMap;

/// Most endpoints whose recent names, frames sent, signature checks or
/// version observations a node keeps in one map.
pub(super) const MAX_PEERS: usize = 256;

/// Makes room for `key` in `map`, which holds at most `capacity` entries.
/// True when `map` holds `key`, has room, or had room made by removing the
/// entry with the smallest age among those `evictable` gives an age. False,
/// and nothing removed, when no entry can give way.
pub(super) fn make_room<K: Ord + Clone, V, A: Ord>(
    map: &mut BTreeMap<K, V>,
    key: &K,
    capacity: usize,
    evictable: impl Fn(&V) -> Option<A>,
) -> bool {
    if map.contains_key(key) || map.len() < capacity {
        return true;
    }
    let evicted = map
        .iter()
        .filter_map(|(key, value)| evictable(value).map(|age| (age, key)))
        .min_by(|left, right| left.0.cmp(&right.0))
        .map(|(_, key)| key.clone());
    evicted.is_some_and(|evicted| map.remove(&evicted).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_map_gives_way_only_to_an_evictable_entry() {
        let mut map = BTreeMap::from([(1, (true, 30)), (2, (false, 10)), (3, (true, 20))]);
        let oldest_unheld = |&(held, age): &(bool, u64)| (!held).then_some(age);
        assert!(make_room(&mut map, &1, 3, oldest_unheld));
        assert_eq!(map.len(), 3);
        assert!(make_room(&mut map, &4, 3, oldest_unheld));
        assert!(!map.contains_key(&2));
        map.insert(4, (true, 40));
        assert!(!make_room(&mut map, &5, 3, oldest_unheld));
        assert_eq!(map.len(), 3);
        assert!(!make_room(&mut map, &5, 3, |_| None::<u64>));
    }
}
