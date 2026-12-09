# Library and performance review

Review of 2026-12-08. Every crate was compared with maintained Rust
libraries that could replace hand-written code, under the rule in
[dependencies.md](dependencies.md): code that implements a published
standard, a platform convention, or a common testing technique comes from
a library; code that defines this system's own contracts stays here.
Defects found during the review are recorded with the library findings.

Each finding states the location, the evidence, the decision, the risks,
and the state of the work. Line numbers refer to commit `e7b46c1`.
Libraries kept out, and the reason, are at the end and in
[dependencies.md](dependencies.md#written-here).

States: **Verified** (the workspace build, `cargo test --workspace`, fmt,
and clippy pass on the merged result: 513 tests passed, 9 ignored, on
macOS), **Decided** (no code change).

## Summary

The workspace already took most standard work from libraries: about fifty
are listed in [dependencies.md](dependencies.md) with what each replaced.
The review found seven library replacements worth making, two defects, two
memory-growth problems in the ACL graph, and several hot-path costs in the
node. Five of the replacements use crates already present in `Cargo.lock`
through other dependencies and add no compile cost.

| # | Area | Finding | Decision | State |
|---|---|---|---|---|
| [N1](#n1-read-pacing-loses-sub-millisecond-time) | `airc-net` | Read pacing loses sub-millisecond time | Nanosecond accounting | Verified |
| [N2](#n2-acl-ancestor-sets-grow-with-the-square-of-the-operation-count) | `airc-node` | ACL ancestor sets are quadratic | `roaring` bitmaps, rebuilt on load | Verified |
| [N3](#n3-the-acl-resolution-cache-is-unbounded) | `airc-node` | ACL resolution cache is unbounded | `hashlink` LRU | Verified |
| [N4](#n4-hot-path-costs-in-the-node) | `airc-node`, `airc-proto` | Allocations and quadratic scans on hot paths | Fix in place | Verified |
| [N5](#n5-public-keys-are-cloned-as-map-keys) | `airc-crypto`, `airc-node` | 1,952-byte public keys cloned as map keys | Shared bytes | Verified |
| [N6](#n6-digestbytes-is-a-hand-written-small-buffer) | `airc-crypto` | `DigestBytes` is a hand-written small buffer | Keep: `smallvec` was slower | Decided |
| [D1](#d1-owner-connections-read-lines-without-a-limit) | `airc-daemon` | Owner connections read unbounded lines | `tokio-util` `AnyDelimiterCodec` with limits | Verified |
| [D2](#d2-state-files-can-roll-back-after-power-loss) | `airc-daemon` | State replacement does not sync the directory | Sync the directory | Verified |
| [D3](#d3-disk-synchronization-blocks-the-event-loop) | `airc-daemon` | fsync and compaction block the event loop | Compaction on its own thread | Verified |
| [D4](#d4-the-private-backup-check-is-written-twice) | `airc-daemon`, `airc-store` | Backup and mode checks repeated | `airc_store::files` | Verified |
| [C1](#c1-the-launchd-definition-is-written-and-read-by-string-operations) | `airc-cli`, `airc-gui` | launchd plist by string operations | `plist` | Verified |
| [C2](#c2-airc_log-accepts-only-a-level) | `airc-cli` | `AIRC_LOG` accepts only a level | `filter::Targets` | Verified |
| [C3](#c3-mcp-tool-schemas-inline-definitions-by-hand) | `airc-mcp` | Schemas inlined by hand | schemars `inline_subschemas` | Verified |
| [C4](#c4-time-options-accept-only-unix-milliseconds) | `airc-cli` | Time options accept only milliseconds | RFC 3339 through `jiff` | Verified |
| [C5](#c5-service-commands-run-usrbinid--u) | `airc-cli` | `service` runs `/usr/bin/id -u` | `rustix` `getuid` | Verified |
| [G1](#g1-three-caches-are-written-by-hand) | `airc-gui` | Three hand-written caches | `hashlink` LRU | Verified |
| [G2](#g2-the-chooser-thread-hand-writes-block_on) | `airc-gui` | Hand-written `block_on`; fixed extension list | `pollster`; `image::ImageFormat` | Verified |
| [G3](#g3-bare-web-addresses-are-found-by-a-hand-written-scanner) | `airc-gui` | Hand-written address scanner | `linkify` | Verified |
| [G4](#g4-the-emoji-catalog-is-a-bundled-data-file) | `airc-gui` | Bundled 3,966-line emoji catalog; linear name lookup | `emojis` | Verified |
| [G5](#g5-icons) | `airc-gui` | 465 lines of hand-placed icon strokes | Keep | Decided |
| [T1](#t1-repeated-test-fixtures) | Tests | Repeated test fixtures | Shared test modules | Verified |

## Network, node, protocol, and cryptography

### N1. Read pacing loses sub-millisecond time

- **Where:** `crates/net/src/iroh.rs:301-338`, `ReadPacer::after`.
- **Evidence:** `after` computes the regained allowance from
  `elapsed.as_millis()` and then sets `refilled = now`. The fraction of a
  millisecond is discarded on every read, so reads that arrive less than
  1 ms apart regain nothing. Under many small datagrams the effective rate
  falls below `bytes_per_second`.
- **Options:** `governor` 0.10 computes with nanosecond GCRA and would
  replace about 35 lines. The documented reason for keeping the node's
  token bucket (the simulated clock) does not apply here, because this code
  reads `Instant`. `governor`'s `check_n` refuses a request larger than the
  burst, and datagrams reach 2 MiB, so `burst_bytes` would need a check
  against `MAX_DATAGRAM_BYTES`.
- **Decision:** fix in place: account in nanoseconds and keep the
  remainder. No new dependency.
- **Done:** the allowance is counted in nanoseconds with the sub-byte
  remainder carried; a pause is rounded up and its surplus kept. A read
  that arrives before the pause ends leaves `refilled` at the later time,
  so time is not counted twice. Tests:
  `sub_millisecond_reads_sustain_the_configured_rate` (100 bytes every
  30 µs at 1 MB/s: within 0.1%) and `reads_slower_than_the_rate_never_wait`.

### N2. ACL ancestor sets grow with the square of the operation count

- **Where:** `crates/node/src/acl.rs:349` (`ancestors: BTreeMap<MsgId,
  BTreeSet<MsgId>>`), `insert` 388-401, `covers` 433-437, `state_at`
  440-456, `historical` 489-498, and the `ancestors.contains` calls in
  `resolve` 584-794.
- **Evidence:** `insert` copies every parent's full ancestor set into the
  new operation's set. Memory and checkpoint size are O(A²) in the number
  of ACL operations A; about 10,000 operations gives on the order of 2 GB.
  `covers` and `state_at` run on every envelope authorization.
- **Options:** `fixedbitset` 0.5 (in `Cargo.lock`) stores dense bits:
  10,000 operations take about 12.5 MB. `roaring` compresses runs, and a
  mostly linear history costs a few bytes per operation.
- **Decision:** assign each operation a local `u32` index at insertion and
  store ancestors as `roaring::RoaringBitmap`. Indexes do not affect
  derived state: `linearize` orders by `(rank, id)`. The field is left out
  of the checkpoint and rebuilt on load from `ops` and `archive`, which
  changes the checkpoint encoding. Per [ADR 0017](adr/0017-versioned-upgrades.md)
  and [crates/store/AGENTS.md](../crates/store/AGENTS.md), `VERSION` is
  raised with an upgrade step from the previous version and a test.
- **Risk:** the checkpoint is postcard, which is not self-describing; the
  upgrade must read the previous layout explicitly.
- **Done:** `Ancestry` holds a `HashMap<MsgId, u32>` index and one
  run-optimized `RoaringBitmap` per operation. Resolution works on `MsgId`
  sets; index order does not reach it. The field encodes as a unit and is
  rebuilt on decode from `ops` and `archive` in depth-first topological
  order. Node checkpoint version 9; versions 3-8 are read and written with
  the inline map (`Node::checkpoint_version_8`). `airc_store::VERSION` is
  26 with the arm `25 => Ok(())`; `OLDEST` stays 17.
- **Tests:** proptest `acl::tests::ancestry::derived_ancestry_matches_arrival`
  (two random arrival orders, a version 9 and a version 8 round trip,
  before and after `remove_where`; `covers` against a reference walk,
  `state_at`, `historical`, `current`).
  `previous_migration_journals_keep_checkpoints_and_tail` includes store
  version 25 with checkpoint 8 and expects checkpoint 9 after the upgrade;
  `databases_with_rows_are_read_as_they_were` includes 25; a simulation
  test restores a version 8 checkpoint and re-encodes it identically.
- **Not measured:** memory with `roaring` alone; the delivery and
  journal benchmarks were not re-run.
- **Measured (2026-12-09, base `63973df`):** `benchmark_membership_history`
  in `crates/node/tests/sim/acl_benchmark.rs`. One node writes a valid
  history in one channel in cycles of 20 operations: a member admitted and
  removed, a sub-identity admitted and removed, and 16 promotions and
  demotions of 8 standing members; every admission also delivers the
  control keys of each earlier epoch, 128 per rekey. A second node
  receives it and shares an unrelated channel with the first. Apple M1
  Pro, 16 GB, macOS, rustc 1.100.1, release profile, classic suite, seed
  17, simulated network, one thread. Times are means over the last 100
  operations, largest in brackets; replay restores the receiver's journal
  into a new node; restore reads its checkpoint, followed by the first
  membership query. An unrelated message in an empty node took 89 µs
  after the change and 159 µs before it, which shows run-to-run noise.

  | ACL operations (rekeys) | Build | Author, ms | Receiver, ms | Unrelated message, µs | Journal replay | Checkpoint restore + first query |
  |---|---|---|---|---|---|---|
  | 1,000 (36) | before | 2.0 [5.5] | 1.8 [3.9] | 109 | 0.81 s | 13 + 1.6 ms |
  | 1,000 (36) | after | 0.42 [2.6] | 0.25 [0.69] | 108 | 0.12 s | 14 + 1.7 ms |
  | 5,003 (1,050) | before | 21.7 [105] | 21.2 [96] | 197 | 28.8 s | 65 + 13 ms |
  | 5,003 (1,050) | after | 2.3 [16] | 1.7 [7.9] | 229 | 2.1 s | 61 + 14 ms |
  | 10,000 (3,260) | before | 77 [424] | 76 [703] | 307 | 158.7 s | 124 + 32 ms |
  | 10,000 (3,260) | after | 6.3 [49] | 4.6 [25] | 307 | 8.6 s | 122 + 33 ms |

  The 10,000-operation history is 36 MB of ACL envelopes and 4.5 MB of
  checkpoint state; the whole run peaks at 1.36 GB resident, with four
  nodes and every datagram kept by the harness. Before the change, every
  ACL operation resolved every operation again when membership was next
  read (`AclGraph::current` from `recheck_retractions`): 81% of samples
  were in `AclGraph::resolve`, so each operation cost O(A) and a journal
  replay O(A²).
- **Fix:** the graph keeps the completed resolution pass of its current
  heads. An operation that cites every head of that pass and only
  operations it resolved is linearized after all of them, so it is placed
  on the kept pass instead of resolving every operation again; when it
  would void operations already applied, resolution starts over as
  before. Nothing is saved, so no format changes. Test: proptest
  `acl::tests::extension::extending_the_kept_pass_matches_a_full_resolution`
  (grants, removals with and without cutoffs, demotions, leaves, and
  rekeys by three authors, extending and concurrent; after each arrival
  the incremental result equals a full resolution, at the heads and at a
  random operation). Removing the placement or ignoring a restart in the
  extension makes it fail.
- **Remaining cost:** after the change, resolution is not the largest cost
  of an operation. Each ACL operation still clones the resolution
  (O(valid operations)), marks every local identity's view for a rescan of
  every held entry (`Channel::refresh`), and an admission delivers the
  control keys of every earlier epoch: at 10,000 operations about 2,700
  epochs, 21 rekeys per admission, and 33% of the operations are rekeys.
  The largest stall is an admission on its author (49 ms at 10,000
  operations); a receiver stalls other channels for at most 25 ms per
  operation. An unrelated channel's message costs 3.4 times more at 10,000
  operations than in an empty node. The numbers suggest no work limit up to
  10,000 operations. Beyond it, the next steps are, in order: a view
  rescan limited to identities whose membership or keys changed, key
  delivery to a new member that does not grow with the epoch count, and
  replay that resolves once per batch of journal records. None is
  implemented.

### N3. The ACL resolution cache is unbounded

- **Where:** `crates/node/src/acl.rs:353` (`memo: BTreeMap<Vec<MsgId>,
  Arc<Resolution>>`), 441-454.
- **Evidence:** one `Resolution` (members, cutoffs, a `BTreeSet` of valid
  IDs) is kept for each distinct frontier ever queried. Only
  `rebuild_heads` clears it, so it grows for the life of the node.
- **Decision:** a capacity-bounded `hashlink::LruCache` (0.12, already in
  `Cargo.lock` through `rusqlite`). `resolve` is pure, so eviction affects
  speed only and is deterministic.
- **Related:** `AclGraph::current()` allocates the heads as a `Vec` and
  looks up the cache with a `Vec` key on every call. It is reached once per
  entry and reader in `missing_for` (`channel/replication.rs:412`, through
  `sent_to`). The resolution for the current heads is kept separately and
  invalidated on insertion.
- **Done:** `hashlink::LruCache` with capacity 64 (`MEMO_CAPACITY`).
  `current` is cached as an `Arc`, cleared on insertion and on head
  rebuild; a repeated call allocates nothing.

### N4. Hot-path costs in the node

| Where | Evidence | Fix |
|---|---|---|
| `channel/replication.rs:117` `holds_more_than` | A linear `find` per held author: O(authors²) on peer input | Reuse the `have` map that `missing_for` builds |
| `channel/replication.rs:348` `holds` closure | Scans every range per entry | `partition_point` on sorted ranges. Peer lists can be unsorted or overlapping and stay tolerated: normalize once per call |
| `views.rs:103`, `channel.rs:569`, `social.rs:410` | `self.order.clone()` copies the whole arrival log to satisfy the borrow checker | Restructure the borrow |
| `quorum.rs:323` | The median sorts every time | `select_nth_unstable` with the same result for even counts |
| `proto/src/encoding.rs` `Detached::finish` | Re-encodes into a new `Vec` to compare | The existing `Matches` flavour compares without allocating |

Done: `holds_more_than` builds a first-wins author map once per call, so
duplicate authors behave as before. `holds` sorts and merges each peer's
ranges once per call (borrowed when already normalized; ranges with start
after end dropped) and uses `partition_point`; a unit test and a proptest
cover unsorted, overlapping, and invalid ranges. The three `order.clone()`
sites iterate by index. The median is `select_nth_unstable((len - 1) / 2)`,
the same lower median the sort gave; it has no dedicated test.
`Detached::finish` uses `Matches`.

### N5. Public keys are cloned as map keys

- **Where:** `crates/crypto/src/types.rs:43` (`PublicKey.bytes: Vec<u8>`);
  about 27 clones in `crates/node/src`, for example the range bounds in
  `replication.rs` `lacking` and the lookups in `summary_windows`.
- **Evidence:** an ML-DSA-65 or hybrid public key is about 1,952 bytes;
  each clone allocates and copies it.
- **Decision:** shared bytes (`Arc<[u8]>`) so a clone is a reference count.
  The serde encoding stays byte-identical, checked against a fixed vector.
- **Risk:** `bytes` is a public field; call sites across the workspace
  change mechanically.
- **Done:** `PublicKey.bytes` is `Arc<[u8]>` with a `shared_bytes` serde
  adapter over `crate::bytes`; `PublicKey::new(suite, Vec<u8>)` is
  unchanged. Test `a_shared_public_key_encodes_as_its_byte_vector` checks
  a fixed vector and equality with the `(suite, Vec)` encoding up to 1,952
  bytes.

### N6. DigestBytes is a hand-written small buffer

- **Where:** `crates/crypto/src/types.rs:203-345`: an inline-or-boxed enum,
  `as_slice`, a `u128` comparison fast path, and hand-written `Eq`, `Ord`,
  and `Hash` (about 60-70 lines).
- **Option:** `smallvec` 1.x `SmallVec<[u8; 32]>` (1.16.6 in `Cargo.lock`)
  with slice semantics. The serde implementations on `crate::bytes` stay,
  so the encoding is identical.
- **Risk:** the `u128` fast path is lost. `BTreeMap<MsgId, _>` lookups are
  hot.
- **Decision:** benchmark `MsgId` comparison, insertion, and lookup with
  both; switch only without a regression beyond noise.
- **Result:** keep `DigestBytes`. Benchmark
  `cargo test --release -p airc-crypto --test digest_bytes -- --ignored --nocapture`:
  100,000 32-byte keys, best of 7, three runs, Apple M1 Pro, rustc 1.100.1.

  | Operation | `DigestBytes` | `SmallVec<[u8; 32]>` |
  |---|---|---|
  | `BTreeMap` insert | 17.4-17.9 ms | 22.1-22.8 ms |
  | `BTreeMap` lookup | 11.4-11.7 ms | 15.3-15.4 ms |
  | Sort | 5.0 ms | 8.4 ms |
  | Equality | 0.27-0.28 ms | 0.27-0.28 ms |

## Daemon and store

### D1. Owner connections read lines without a limit

- **Where:** `crates/daemon/src/server/connection.rs:27-41`
  (`Connection::read`), `local.rs:176-199` (`read_helper_line`,
  `MAX_HELPER_LINE`), client reads in `client.rs:126-139` and 181-207.
- **Evidence:** helper connections read through `read_helper_line`, which
  caps a line at twice the largest attachment plus 1 MiB. Owner connections
  read with `read_until(b'\n')` and no limit; the client's `read_line`
  calls are unbounded too. The socket is owner-only, so the exposure is to
  the owner's own processes.
- **Decision:** `tokio-util` 0.7 `FramedRead` with
  `LinesCodec::new_with_max_length` on every connection, with the existing
  limit. `tokio-util` is already in `Cargo.lock`. The wire bytes do not
  change.
- **Behaviour to keep:** the codec skips to the next newline after an
  overlong line; the daemon closes the connection instead, as now. The
  current rule that a final line without a newline must leave room for the
  delimiter needs a test.
- **Done:** `local::Lines` wraps `AnyDelimiterCodec::new_with_max_length`.
  `LinesCodec` was not used: it closes the connection on invalid UTF-8,
  where the daemon answers `invalid_request`, and it cannot tell a cut-off
  reply from a complete one. Requests are limited to 9 MiB including the
  newline on every connection, owner included; an over-limit line closes
  the connection without a reply. Responses are limited to 256 MiB:
  nothing in the protocol bounds an owner `message_read`, and one
  attachment is 8 MiB in hex. The client drops an unterminated final
  reply; the blocking `Client::call` is bounded with `take`.
  `read_helper_line` is removed. Wire bytes are unchanged. Limits are in
  [daemon.md](daemon.md#local-api).
- **Tests:** four codec unit tests in `local.rs` (exact limit, over limit,
  unterminated final line, cut-off response) and the process test
  `an_owner_connection_accepts_a_line_of_the_limit_and_closes_on_a_longer_one`.

### D2. State files can roll back after power loss

- **Where:** `crates/daemon/src/state.rs:129-143` (`replace`).
- **Evidence:** the temporary file is synced and renamed over the target,
  but the directory is not synced. `keys.json`, `state.json`, `subs.json`,
  `profile.json`, and `daemon.pipe` can revert after a power loss.
  `store/backup.rs:46-53` (`sync_directory`) and `state/upgrade.rs:64-70`
  already sync the directory.
- **Decision:** sync the directory after the rename through one shared
  helper. `atomic-write-file` 0.2 would do this, but sets file modes
  differently from `NamedTempFile`'s 0600.
- **Done:** `airc_store::files::sync_parent` (no operation on Windows) is
  called after the rename in `state::replace`. `state/keys.rs` keeps its own
  directory sync because it reports the result as a `bool`.

### D3. Disk synchronization blocks the event loop

- **Where:** `crates/daemon/src/server.rs:378`, 450-465, 643;
  `server/channels.rs:371`; the event loop at `server.rs:774-835`;
  compaction retry at `state/journal.rs:239-253`.
- **Evidence:** journal appends and checkpoints (`synchronous = FULL`,
  zstd level 3, incremental vacuum, WAL truncation) run under a
  `std::sync::Mutex<Core>` on tokio worker threads. Datagram receive,
  ticks, and accept share one `select!` loop, so each sync stalls all
  three. Not measured before the change.
- **Decision:** run compaction off the event loop. Appends stay
  synchronous: a failed write stops the daemon.
- **Done:** `Journal::compact_if_due` runs compaction on a dedicated
  thread. The `Log` is behind its own `Arc<Mutex>`: appends and checkpoints
  stay synchronous on the caller and wait for a running compaction, so
  there is no new `SQLITE_BUSY` path. `compact` and `compact_or_warn` wait
  for a running compaction first, so the mailbox's final attempt at
  shutdown stays synchronous. Dropping the journal joins the thread. Retry
  and warning behaviour are unchanged.
- **Measurement:** `benchmark_compaction_on_caller_thread` in
  `state/journal.rs` (append, checkpoint when due, compaction), release
  build, three runs. Compaction time on the caller's thread:

  | Messages | Inline total | Inline longest call | Thread total | Thread longest call |
  |---:|---:|---:|---:|---:|
  | 5,000 | 48-53 ms | 3.8-7.6 ms | 0.9 ms | 0.04 ms |
  | 20,000 | 141-167 ms | 8.2-12.4 ms | 2.1-2.6 ms | 0.05 ms |

  Total flush time is unchanged within noise (20,000 messages: 1.9-2.1 s
  inline, 1.8-1.9 s on the thread). The longest single flush is a
  checkpoint, 30-75 ms, which stays synchronous.
- **Risk:** a panic on the compaction thread poisons the log mutex, and the
  next append panics.

### D4. The private backup check is written twice

- **Where:** `crates/store/src/backup.rs:56-84` and
  `crates/daemon/src/state/upgrade.rs:47-85` (private, non-clobbering
  upgrade backup); the `mode & 0o077` check also in
  `crates/daemon/src/discovery.rs:40-53`.
- **Decision:** one helper. No library applies.
- **Done:** `pub mod airc_store::files` with `sync_parent`, `owner_only`,
  and `private_file`, used by `backup.rs`, `upgrade.rs`, and
  `discovery.rs`.

## Command line, MCP, and launchd

### C1. The launchd definition is written and read by string operations

- **Where:** writer `crates/cli/src/service/launchd.rs:205-276` and
  `xml()` at 601-605; reader `crates/gui/src/service/job.rs:43-63`.
- **Evidence:** `xml()` escapes `&`, `<`, and `>` only, and passes control
  characters, which XML 1.0 forbids, from paths and `AIRC_LOG`. The reader
  splits on `<string>` and undoes five entities; CDATA and numeric
  references are not handled. The same-configuration check
  (`launchd.rs:301-303`) compares raw bytes.
- **Decision:** `plist` 1.10 (1.10.5 in `Cargo.lock` through `netdev`) on
  both sides. A `Serialize` struct is written by `plist::to_writer_xml`;
  definitions are compared as parsed `plist::Value`s, so a definition
  written by an earlier build that differs only in formatting still
  matches.
- **Done:** control characters in the label, arguments, log path, or
  `AIRC_LOG` are refused with `invalid_argument` before writing. Tests: the
  exact bytes of the previous writer compare equal; quotes, apostrophes,
  `&`, `<`, `>`, `]]>`, and non-ASCII paths round-trip; `\n`, `\r`, `\t`,
  `\u{1}`, and DEL are refused. The reader parses `ProgramArguments` with
  `plist`; the moved-definition check keeps its test.

### C2. AIRC_LOG accepts only a level

- **Where:** `crates/cli/src/commands/mod.rs:31-41`.
- **Evidence:** the value is parsed as a `LevelFilter`; a value such as
  `iroh=warn,airc_net=debug` falls back to `warn` without a message.
- **Decision:** `tracing_subscriber::filter::Targets`, available with the
  current features. `EnvFilter` would add `regex-automata` and `matchers`.
- **Done:** `Targets` reads a bare word as a target at every level, which
  would accept a misspelt level, so each part must be a level or
  `TARGET=LEVEL`. An invalid value prints one warning and uses `warn`.
  Documented in [daemon.md](daemon.md) and [mailbox.md](mailbox.md).

### C3. MCP tool schemas inline definitions by hand

- **Where:** `crates/mcp/src/lib.rs:78-99` (`inline()`) and the `$defs`
  handling near 193-206.
- **Decision:** `SchemaSettings { inline_subschemas: true, .. }` and
  `transform::RestrictFormats` with no allowed formats. The nullable and
  `oneOf`-to-`enum` rewriting in `simplify()` stays: schemars 1.x has no
  setting for it.
- **Done:** a snapshot of the full `tools/list` result was added first
  (`crates/cli/tests/snapshots/mcp-tools.snap`). It is byte-identical
  after the change.

### C4. Time options accept only Unix milliseconds

- **Where:** `crates/cli/src/args/coordination.rs:52`,
  `args/conversation.rs:250`, `args/channels.rs:94`.
- **Done:** `--deadline-ms`, `--since-ms`, and `--at-ms` accept Unix
  milliseconds or an RFC 3339 time with an offset, through `jiff`. A time
  without an offset or before 1970 is refused. The option names keep
  `-ms`.

### C5. Service commands run /usr/bin/id -u

- **Where:** `crates/cli/src/service/launchd.rs:184`.
- **Done:** `rustix::process::getuid()`. `rustix` 1.1.6 is in
  `Cargo.lock` through `tempfile`; only its `process` module is added.

## Desktop client

### G1. Three caches are written by hand

- **Where:** `crates/gui/src/previews/lru.rs` (113 lines),
  `syntax.rs:63-67` and 170-178, `emoji.rs:172-197`.
- **Evidence:** the preview cache is a hand-written LRU map. The syntax
  and emoji caches evict the oldest inserted entry, not the least recently
  used.
- **Done:** `hashlink` 0.12. Preview eviction stays byte-weighted: the
  first evictable entry from the least-recently-used end is removed. The
  syntax cache moves a hit to the back and never removes a pending ticket.
  Emoji textures evict the least recently drawn. Capacities unchanged.

### G2. The chooser thread hand-writes block_on

- **Where:** `crates/gui/src/picker.rs:90-107`; the extension list at
  56-58.
- **Done:** `pollster::block_on` (1.0.3 in `Cargo.lock` through eframe and
  rfd). Image extensions come from `image::ImageFormat::all()` filtered by
  `reading_enabled`, so the chooser follows the enabled `image` features.

### G3. Bare web addresses are found by a hand-written scanner

- **Where:** `crates/gui/src/markdown.rs:170-222`.
- **Done:** `linkify` 0.12 (MIT or Apache-2.0; depends on `memchr`),
  restricted to `http` and `https` with the scheme at a word start.
  Behaviour changes: a host that is not a domain name or IP address is not
  a link (`https://a..test`); a trailing `_` in a path stays in the link;
  bracketed IPv6 hosts are links. Message bodies are laid out once and
  cached; there is no per-frame parse.

### G4. The emoji catalog is a bundled data file

- **Where:** `crates/gui/src/emoji/data/catalog.txt` (3,966 lines) and its
  licence; parsing and lookup at `emoji/picker.rs:51-91`. `name()` scanned
  about 3,900 entries per call.
- **Condition:** adopt `emojis` only if its data covers Unicode 17.0.
- **Done:** `emojis` 0.9.1 carries Unicode 18.0. The picker offers emoji up
  to Unicode 17.0 (`NEWEST`), because the system font may not draw 18.0.
  The same 3,944 emoji; 347 positions moved (multi-person skin-tone
  variants within People & Body); three flag names are the longer CLDR
  names. `name()` is a constant-time lookup. `emojis` adds `phf` 0.13; on
  Linux it sits beside `phf` 0.14 from `accesskit_atspi`. The binary-size
  change is not measured.

### G5. Icons

- **Where:** `crates/gui/src/icons.rs:56-521`, about 465 lines for 38
  icons.
- **Option:** `egui_material_icons` or `egui-phosphor`: a larger set drawn
  as font glyphs.
- **Decision:** keep. egui is pinned at `=0.38.0` and these crates lag
  egui releases; the fonts add 0.3-1 MB; the icons would change visually.
  The painter calls have no dependency and no measurable cost.

## Tests

### T1. Repeated test fixtures

| Where | State |
|---|---|
| `crates/cli/tests/service.rs:116-149`, `tests/settings.rs:30-43` repeat `Party::raw/json/error` from `tests/common/mod.rs:104-135` | Verified: `parse_answer` and `succeeded` in `tests/common` |
| `key(n: u8)` in node `acl/tests.rs`, `leases/tests.rs`, `contract.rs` tests, and `id` in `subchannel.rs` | Verified: `crates/node/src/testing.rs` |
| `envelope`, `seeded_node`, `retry_key` in daemon `state/journal.rs` and `server/waiting/benchmark.rs` | Verified: `crates/daemon/src/fixtures.rs`. `state/migration/tests.rs` and `tests/owner_contacts.rs` had no copies; their node setups differ |

## Examined and kept here

| Candidate | Where it would apply | Reason |
|---|---|---|
| `service-manager` | `cli/src/service/launchd.rs` | Cannot express the readiness wait on the daemon socket, the log-offset error cause, `KeepAlive.SuccessfulExit`, or labels derived from the state path; would remove under 100 of 681 lines. Reconsider for systemd or Windows services |
| Parser for `launchctl print` | `parse_job` | The output is not a plist; no library parses it |
| `rusqlite_migration` | `store/src/lib.rs:203-311`, 361-382 | No step that rewrites the caller's contents, no verified `VACUUM INTO` backup first, no `OLDEST` window |
| `r2d2`, `deadpool-sqlite` | `airc-store` | One writer connection by design; readers open short-lived read-only connections |
| `fs4`, `fd-lock` | `state/upgrade.rs:31-44`, `local.rs:8-15` | std `File::lock` and `try_lock` are already used |
| `signal-hook` | `daemon/src/lib.rs:25-35` | `tokio::signal` is already used |
| PID files | `discovery.rs` | Registrations removed on drop plus a status probe matching pid and identity |
| `backoff`, `tokio-retry` | `journal.rs:239-253` | The only retry is a fixed compaction delay of about ten lines |
| `lru`, `moka` | daemon `server/waiting.rs:20-54` | A keyed set of `watch::Sender`s with pruning, not a cache |
| `fs-err` | 41 `io_at` sites | Covers only `std::fs`; most sites wrap `tempfile` and `sync_all`; the public `Error::Io` shape would change |
| `atomic-write-file` | `state.rs` | `tempfile` gives the rename and 0600 mode; only the directory sync was missing (D2) |
| `governor` | `node/quota.rs` | The bucket reads the node's clock, which the simulation drives |
| `petgraph` toposort | `acl.rs:509-547` | Needs a `(rank, id)` tie-break; Kahn's algorithm is 35 lines |
| `rangemap` | `replication.rs:428-500` | Ranges arrive from peers unsorted and overlapping; converting per call adds allocation |
| `indexmap` | `View.order` with `seen` | `seen` also holds tagged entries and blob chunks; would change the checkpoint |
| `foldhash`, `ahash`, `rustc-hash` | node maps | `BTreeMap` order is part of determinism; `MsgId` comparison is already a `u128` compare |
| `rand_chacha` | `net/src/sim.rs:117-123` | Seven lines of SplitMix64; would change every seed's sequence |
| `subtle` | crypto | No comparison of secret-dependent data outside the AEAD and signature libraries |
| `hkdf` | crypto | BLAKE3 `derive_key` is the KDF |
| `data-encoding` | crypto, net | No base32 or base64; two five-line hex `Debug` writers |
| Bloom filters, Merkle trees, range-based reconciliation | sync | The summary format is the sync protocol; a change is a wire change |
| `humantime` | CLI options | Options are integer seconds or milliseconds; `humantime` refuses a bare `30` |
| `bytesize`, `comfy-table`, `tabled`, `anstream`, `indicatif`, `which`, `shlex` | CLI | No sizes beyond help text, no tables, colour, progress, PATH lookup, or shell strings |
| `gix-discover` | `cli/src/skills.rs:47-54` | Six lines |
| rmcp client in tests, rmcp `#[tool]` | `cli/tests/mcp.rs`, `airc-mcp` | Tests check the MCP wire format directly; tools derive from the API schema |
| `assert_cmd` `.timeout()` | `cli/tests/common/process.rs:140-179` | Pipes inherited by daemon grandchildren would hang; temporary files avoid it |
| `egui_commonmark` | `gui/src/markdown.rs` | Rows are measured before layout; needs inert HTML, forge links, `++underline++` |
| `egui_extras` tables, `egui_virtual_list` | `message/body/table.rs`, `timeline.rs` | Measure-before-place, jump-to, and stay-at-end are specific to the timeline |
| `fast_image_resize` | `previews.rs:436-470` | The box filter writes `Color32` directly; the crate adds a copy and SIMD `unsafe` |
| Diff parsers (`diffy`, `patch`, `unidiff`, `git2`) | `gui/src/patch/parse.rs` | No maintained pure-Rust multi-file git diff parser; this one is bounded and fuzzed |
| `russh`, `openssh` | `gui/src/ssh.rs` | Running `ssh` keeps `~/.ssh/config`, the agent, and `ProxyJump` |
| `nucleo-matcher` | `panels.rs:382-415` | A feature, not a reduction; MPL-2.0 |

## Not verified

- D3: the benchmark measures time on the caller's thread, not datagram
  receive or tick latency in a running daemon.
- D1: the Windows named-pipe `Drop` in `server/connection.rs` changed and
  was not compiled for Windows.
- G4: binary-size change from `emojis` and `phf` is not measured.
- N2: the ancestry's own memory at 10,000 ACL operations is not measured
  apart from the whole benchmark (1.36 GB peak resident for four nodes and
  the harness); the effect of `roaring` alone is not measured. The
  benchmark uses one writer, so every operation extends the kept pass;
  concurrent ACL branches fall back to full resolution and are not
  measured at this scale. The hybrid suite is not measured.
- N4: the median change has no dedicated test.
