//! The cost of the largest migration evidence. The rules of migration
//! evidence are in `features/migration/`.

use airc_crypto::suites::Classic;
use airc_crypto::{Digest, Registry, SeededEntropy, SuiteId};
use airc_proto::migration::{
    MigrationHead, MigrationHistory, MigrationOwner, MigrationRoster, MigrationSeat,
    MigrationStanding, SuccessorTerms,
};
use airc_proto::{ChannelId, HistoryAccess, MsgId, Role};

fn digest(registry: &Registry, id: SuiteId, value: &[u8]) -> Digest {
    registry.get(id).unwrap().hash(&[value])
}

/// Release benchmark of the largest migration evidence: a history of
/// `MAX_MIGRATION_HISTORY_HEADS` heads and a roster of
/// `MAX_MIGRATION_ROSTER_SEATS` seats, built, encoded, decoded, and
/// committed to, with the classic and the hybrid suite. A hybrid seat is
/// about 5.3 KB, so a hybrid roster of 2,048 seats stays under
/// `MAX_MIGRATION_ROSTER_BYTES`.
#[test]
#[ignore = "release benchmark"]
fn benchmark_largest_migration_evidence() {
    use airc_crypto::suites::Hybrid;
    use airc_proto::limits::{MAX_MIGRATION_HISTORY_HEADS, MAX_MIGRATION_ROSTER_SEATS};
    use std::time::{Duration, Instant};

    /// The result of `f` and the time it took.
    fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
        let start = Instant::now();
        (f(), start.elapsed())
    }

    let registry = Registry::default();
    for (name, id) in [("classic", Classic::ID), ("hybrid", Hybrid::ID)] {
        let suite = registry.get(id).unwrap();
        let mut entropy = SeededEntropy::new(name.as_bytes());
        let count = MAX_MIGRATION_HISTORY_HEADS.max(MAX_MIGRATION_ROSTER_SEATS);
        let keys: Vec<_> = (0..count)
            .map(|_| {
                let (_, signing) = suite.sig_keygen(&mut entropy).unwrap();
                let (_, kem) = suite.kem_keygen(&mut entropy).unwrap();
                (signing, kem)
            })
            .collect();
        let source = ChannelId::Group(digest(&registry, id, b"source"));
        let heads: Vec<MigrationHead> = keys[..MAX_MIGRATION_HISTORY_HEADS]
            .iter()
            .enumerate()
            .map(|(index, (author, _))| MigrationHead {
                author: author.clone(),
                seq: index as u64,
                id: MsgId(digest(&registry, id, &index.to_le_bytes())),
            })
            .collect();
        let (history, history_new) =
            timed(|| MigrationHistory::new(source, heads, &registry).unwrap());
        let bytes = history.to_bytes().unwrap();
        let (decoded, history_decode) =
            timed(|| MigrationHistory::from_bytes(&bytes, &registry).unwrap());
        let (_, history_commit) = timed(|| decoded.commitment(&registry).unwrap());

        let seat_count = if id == Hybrid::ID {
            2048
        } else {
            MAX_MIGRATION_ROSTER_SEATS
        };
        let seats: Vec<MigrationSeat> = keys[..seat_count]
            .iter()
            .enumerate()
            .map(|(index, (identity, kem_key))| MigrationSeat {
                owner: MigrationOwner::Legacy(identity.clone()),
                identity: identity.clone(),
                kem_key: kem_key.clone(),
                standing: if index == 0 {
                    MigrationStanding::Creator
                } else {
                    MigrationStanding::Member {
                        role: Role::Writer,
                        history: HistoryAccess::Full,
                    }
                },
            })
            .collect();
        let terms = SuccessorTerms {
            name: "successor".into(),
            nonce: [1; 16],
            max_hops: 4,
            sub_lifetime_ms: 60_000,
            max_subs: 0,
        };
        let (roster, roster_new) =
            timed(|| MigrationRoster::group(terms, seats, &registry).unwrap());
        let roster_bytes = roster.to_bytes().unwrap();
        let (decoded, roster_decode) =
            timed(|| MigrationRoster::from_bytes(&roster_bytes, &registry).unwrap());
        let (_, roster_commit) = timed(|| decoded.commitment(&registry).unwrap());
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        println!(
            "suite={name} heads={MAX_MIGRATION_HISTORY_HEADS} history_bytes={} \
             history_new_ms={:.1} history_decode_ms={:.1} history_commit_ms={:.2} \
             seats={seat_count} roster_bytes={} roster_new_ms={:.1} \
             roster_decode_ms={:.1} roster_commit_ms={:.2}",
            bytes.len(),
            ms(history_new),
            ms(history_decode),
            ms(history_commit),
            roster_bytes.len(),
            ms(roster_new),
            ms(roster_decode),
            ms(roster_commit),
        );
    }
}
