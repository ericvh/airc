//! Release benchmark of [`Digest`] as a map key, against the same digest
//! held in a `SmallVec<[u8; 32]>`.
//!
//! ```sh
//! cargo test --release -p airc-crypto --test digest_bytes -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

use airc_crypto::{Digest, SuiteId};
use smallvec::SmallVec;

/// The alternative representation: derived comparisons over the bytes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct SmallDigest {
    suite: SuiteId,
    bytes: SmallVec<[u8; 32]>,
}

const KEYS: usize = 100_000;
const ROUNDS: usize = 7;

fn random_bytes(count: usize) -> Vec<[u8; 32]> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    (0..count)
        .map(|_| {
            let mut bytes = [0u8; 32];
            for chunk in bytes.chunks_mut(8) {
                chunk.copy_from_slice(&next().to_le_bytes());
            }
            bytes
        })
        .collect()
}

/// The fastest of [`ROUNDS`] runs of `work`.
fn fastest(mut work: impl FnMut()) -> Duration {
    (0..ROUNDS)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed()
        })
        .min()
        .expect("at least one round")
}

/// Insert, lookup, sort, and equality times of `keys`.
fn measure<K: Ord + Clone>(keys: &[K]) -> [Duration; 4] {
    let insert = fastest(|| {
        let mut map = BTreeMap::new();
        for (index, key) in keys.iter().enumerate() {
            map.insert(key.clone(), index);
        }
        black_box(map);
    });
    let map: BTreeMap<K, usize> = keys.iter().cloned().zip(0..).collect();
    let lookup = fastest(|| {
        for key in keys {
            black_box(map.get(black_box(key)));
        }
    });
    let sort = fastest(|| {
        let mut sorted = keys.to_vec();
        sorted.sort_unstable();
        black_box(sorted);
    });
    let copies = keys.to_vec();
    let equal = fastest(|| {
        for (left, right) in keys.iter().zip(&copies) {
            black_box(black_box(left) == black_box(right));
        }
    });
    [insert, lookup, sort, equal]
}

#[test]
#[ignore = "release benchmark"]
fn benchmark_digest_bytes() {
    let suite = SuiteId(1);
    let bytes = random_bytes(KEYS);
    let current: Vec<Digest> = bytes.iter().map(|b| Digest::from_slice(suite, b)).collect();
    let small: Vec<SmallDigest> = bytes
        .iter()
        .map(|b| SmallDigest {
            suite,
            bytes: SmallVec::from_slice(b),
        })
        .collect();
    let names = ["insert", "lookup", "sort", "eq"];
    let [a, b] = [measure(&current), measure(&small)];
    let line: Vec<String> = names
        .iter()
        .zip(a.iter().zip(&b))
        .map(|(name, (a, b))| {
            format!(
                "{name} {:.2}/{:.2} ms",
                a.as_secs_f64() * 1e3,
                b.as_secs_f64() * 1e3
            )
        })
        .collect();
    println!(
        "{KEYS} 32-byte digests, DigestBytes/SmallVec: {}",
        line.join(", ")
    );
}
