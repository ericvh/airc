# ADR 0015: Checkpoint changed envelope rows and compress replica state

## Status

Accepted. Implemented in journal 18 and node checkpoint 4.

## Context

Each checkpoint used to rewrite a single value containing every held
signed envelope and all replica indexes. Old pages and the write-ahead
log (WAL) were reclaimed only after a change to retention.

## Decision

Keep one row per held envelope keyed by entry ID. Write rows only for
entries added, pruned, or fetched again since the previous checkpoint.
Keep indexes, cursors, and local policies in a separate state value
compressed with zstd level 3. Store rows and append-only tail records as
given. Commit the new state, changed rows, and tail deletion atomically.
Set SQLite's `journal_size_limit` to 1 MiB and reclaim pages and truncate
the WAL after every checkpoint in the daemon and mailbox.

## Consequences

With 600 chat messages among three Classic members, the previous 526 KB
checkpoint contained 349 KB of signed envelopes and 177 KB of indexes.
zstd reduced the whole value by 54%, individual envelopes by 4%, and
the indexes alone by 78%. Row compression offered little gain. A trained
dictionary reached 30% on the same envelope data and required its own
storage and versioning. Dropping indexes would require replay to recover
local arrival and per-identity read order.

On Apple M1 Pro, one release run per count with rustc 1.100.1 and checkpoints
every 256 records compared revision `a0c5543` with the new layout:

| Messages | Database plus WAL, before → after | Checkpoint input, before → after | Checkpoint time, before → after |
|---:|---:|---:|---:|
| 5,000 | 14.9 → 5.3 MB | 40.6 → 15.3 MB | 158 → 100 ms |
| 20,000 | 52.9 → 17.3 MB | 658 → 214 MB | 3.4 → 1.5 s |

Opening 20,000 entries rose from 12 to 24 ms because startup reads
individual rows and decompresses the state value. The state still
grows with history. [Next measurements](../roadmap.md#journal-growth)

## Verification

The simulation compares row-based checkpoints with full checkpoints at each
step through writes, cursor updates, pruning, refetch, and restart.
The daemon's SQLite test restores a checkpoint with a replayed tail.
[Checkpoint simulation](../../crates/node/tests/sim/checkpoints.rs) · [Daemon checkpoint tests](../../crates/daemon/src/state/journal.rs)

```sh
AIRC_JOURNAL_MESSAGES=20000 cargo test --release -p airc-daemon --lib benchmark_journal_growth -- --ignored --nocapture
```

The benchmark uses one Classic channel with locally authored messages
and defaults to 5,000. The journal 19 baseline used macOS arm64 and rustc
1.100.1, one run per count. Sizes use decimal MB. The final WAL is
measured before close. Peak size is sampled after appends, checkpoints,
and compaction. Checkpoint input includes encoded state and changed row
keys and values before compression. Checkpoint time includes encoding
and SQLite commits. Open time includes reading and decoding before node
restore.

| Messages | Final database | Final WAL | Peak database + WAL | Checkpoint input | Checkpoint time | Open time |
|---:|---:|---:|---:|---:|---:|---:|
| 5,000 | 3.94 MB | 1.37 MB | 7.09 MB | 15.27 MB | 58 ms | 6.4 ms |
| 20,000 | 16.94 MB | 0.33 MB | 24.88 MB | 213.52 MB | 1,018 ms | 23.7 ms |

At 20,000 messages, three alternating runs per version gave the timing
medians below. Journal 20 added 43,394 bytes of checkpoint input across
78 checkpoints.

| Journal | Final database | Peak database + WAL | Checkpoint time | Open time |
|---:|---:|---:|---:|---:|
| 19 | 16.94 MB | 24.884 MB | 997 ms | 23.5 ms |
| 20 | 16.91 MB | 24.888 MB | 997 ms | 24.0 ms |

## Checkpoint interval

The state value grows by about 270 uncompressed bytes per entry, so a
fixed interval made the total rewrite cost grow with the square of the
history: at 20,000 messages, compressing and writing the state took 68%
of the benchmark's cycles. A checkpoint is now due once the tail holds the
larger of 256 records and one sixteenth of the entries held. The rewrite
then costs about the same per record however long the history, and the
tail stays shorter than the larger of 256 records and one sixteenth of
the entries held.

Release build, Apple M1 Pro, two runs per figure at revision `c5a6910`
with the change applied; startup is split into restoring the checkpoint
and replaying the tail:

| Messages | Interval | Checkpoints | Checkpoint input | Checkpoint time | Tail | Replay | Peak resident memory |
|---:|---|---:|---:|---:|---:|---:|---:|
| 5,000 | 256 | 19 | 15.3 MB | 51 ms | 137 | 6.4 ms | 57 MB |
| 5,000 | growing | 19 | 15.4 MB | 54 ms | 31 | 1.6 ms | 58 MB |
| 20,000 | 256 | 78 | 213.6 MB | 877 ms | 33 | 1.7 ms | 339 MB |
| 20,000 | growing | 40 | 82.2 MB | 342 ms | 752 | 37 ms | 211 MB |

Replay costs about 49 µs per record, most of it signature verification,
so the longest tail at 20,000 entries, 1,250 records, adds about 61 ms to
startup. Restoring the checkpoint takes 38 ms at 20,000 entries either
way. Lowering the zstd level to 1 or −1 made the benchmark slower and the
database larger, so level 3 is kept.
