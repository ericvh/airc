# Rust development best practices

Toolchain, workspace-wide rules, and the standard commands are in the root
[AGENTS.md](../AGENTS.md). Follow the owning crate's `AGENTS.md` and the
workspace's [architecture](architecture.md) and [trust model](trust.md).

## Build profiles

| Profile | Debug information | Output | Use |
|---|---|---|---|
| `dev` (default) | File and line for workspace crates, none for dependencies | `target/debug` | Everyday builds and tests. Backtraces name file and line |
| `debugging` | Full, for every crate | `target/debugging` | A debugger session that inspects variables |
| `release` | Cargo's default | `target/release` | Measurements, installs and packages with cross-crate ThinLTO |

```sh
cargo build --profile debugging -p airc-cli
cargo test --profile debugging -p airc-node -- --nocapture
```

- `debugging` inherits `dev`, including the optimized Argon2 and BLAKE2.
- `--release` uses ThinLTO across Rust crates. Allow extra time for
  linking. For a comparison with the previous release settings, run the
  same command with `CARGO_PROFILE_RELEASE_LTO=false`.
- A profile keeps its own copy of every artifact. Remove `target/debugging`
  when the session is over.
- Cargo never deletes artifacts of earlier dependency versions, toolchains,
  and feature sets. Run `cargo clean` when `target` has grown.

## Build and release versions

`[workspace.package].version` in `Cargo.toml` is the release version. Choose its
increment for the release's compatibility changes and refresh `Cargo.lock` when
preparing a release.

Cargo stamps builds from a Git checkout with the commit, such as
`0.1.0+g0123456789ab`. Modified or untracked files in `crates`, `Cargo.toml`, or
`Cargo.lock` add `.dirty`. A source archive uses the manifest version. The
stamp is automatic and read-only. SemVer precedence uses the release version
and any prerelease suffix. [Semantic Versioning](https://semver.org/)

`airc --version` and `airc-gui --version` identify the executables.
`airc daemon status` reports the running daemon, which may have been started
from an earlier build. Peers advertise their release version, without the
commit, and protocol versions
([disclosure](protocol.md#version-notices)). The macOS package uses the manifest release version for its bundle
version and disk image name.

The [release runbook](release.md) covers preparation, packaging, and publishing.

## Responsibilities, dependencies, and control flow

- Give each invariant and state transition one owner. Trace the normal entry
  point through validation, state changes, persistence, and outward effects.
  Identify which layer makes each decision and which layer carries it out.
- Keep stateless protocol validation in `airc-proto` and decisions about channel
  state in `airc-node`. The node receives time and messages explicitly and
  produces effects for the daemon to drive. Keep storage concerned with opaque
  records and frontends concerned with the daemon API and presentation.
- Place an abstraction in the crate or module that owns its rule. Keep interfaces
  narrow and implementation details private. Introduce an explicit extension
  point when a known variation can be added without scattering edits across
  callers. Preserve the workspace's dependency direction and update the
  architecture document when ownership or dependency direction changes.
- Keep commit points, retries, and error paths visible. Preserve idempotency,
  deterministic replay, transaction ordering, and actionable errors during
  refactors. Preserve canonical bytes, persisted data, and public API output
  for internal changes. Apply the owning crate's versioning and compatibility
  rules when a format changes.

## Standard library first

Before writing a helper, look for it in this order, and use the first that
fits:

1. The standard library at the workspace's `rust-version`.
2. A helper the workspace already has. Clock and token forms are in
   `airc_api::text` (clients) and `airc_runtime::driver` (the daemon and the
   mailbox); state-directory files are in `airc-state`.
3. A maintained library, under the rule in [dependencies.md](dependencies.md).

Two checks hold the rule:

- `[workspace.lints.clippy]` in `Cargo.toml` enables, beside clippy's default
  groups, the pedantic and nursery lints that name a standard method in
  place of hand-written code (`map_unwrap_or`, `assigning_clones`,
  `format_collect`, `manual_let_else`, `manual_midpoint`,
  `duration_suboptimal_units`, and others). Lints that fire on correct code
  are left out: `or_fun_call` (cheap constructors), `needless_collect`
  (collections that end a borrow), and the documentation and visibility
  groups.
- `clippy.toml` names the standard calls the workspace wraps once:
  `SystemTime::now`, `hex::encode` and `hex::decode`, and `DefaultHasher`,
  whose output may change between Rust releases. Each entry's reason names
  the helper to use. The helper itself, and a crate that cannot depend on
  it, carries `#[allow(clippy::disallowed_methods, reason = "…")]`.

Clippy reads `rust-version` from `Cargo.toml` and suggests standard methods
up to that version, so raising it widens what the lints find. When the
toolchain is raised, run
`cargo clippy --workspace --all-targets -- -W clippy::pedantic -W clippy::nursery`,
count the warnings by lint, and add the lints that name a standard method
and fire only on code that should change.

## Types, dispatch, and generated code

- Use newtypes for distinct IDs, units, and bounded values. Use enums with
  variant-specific data for runtime states and exhaustive matches for their
  transitions. Use typestate when ownership can enforce an operation's order and
  callers benefit from the stronger guarantee. Keep invariant-bearing fields
  private and route construction, deserialization, and mutation through the
  code that establishes and preserves the invariant.
- Use generics, associated types, associated constants, and const generics when
  policy, representation, or size is known at compile time. Carry that fact in
  the type so callers can drop redundant flags and guards. Use `#[cfg]` to
  exclude items for unsupported targets or disabled features. For a closed set
  of runtime choices, an exhaustive `match` can select a worker once per batch
  or operation. Keep dynamic dispatch at boundaries that need runtime selection
  or extensibility, such as cipher-suite lookup. Check that specialization earns
  its cost in binary size, instruction cache use, and compile time.
  [Rust generics](https://doc.rust-lang.org/stable/book/ch10-01-syntax.html) ·
  [Conditional compilation](https://doc.rust-lang.org/reference/conditional-compilation.html)
- Validate at the boundary that has the input and context needed to establish
  the invariant. Pass the validated value to downstream code and eliminate
  checks it already makes redundant. Keep input validation and checks whose
  truth depends on live state, such as membership and quotas, at their relevant
  boundaries. Change the shape of a loop when it helps the compiler prove bounds
  from slices, iterators, or fixed-size arrays. Measure whether the bounds checks,
  conditional branches, or indirect calls actually disappear.
- Use typed functions, traits, and data tables to share behaviour. Use derives
  or a small `macro_rules!` macro to generate repeated declarations or impls
  from one source of truth. Keep business rules in typed code and make generated
  items and input evaluation clear at the call site. Introduce a procedural
  macro when its syntax or diagnostics justify the maintenance and build cost.
  Inspect the expansion for duplicated evaluation, repeated guards, hidden
  control flow, or unnecessary dispatch. Check emitted code when the expansion
  affects a hot path.
  [Macros by example](https://doc.rust-lang.org/reference/macros-by-example.html)

`Signed<T>` shares canonical decoding and signature verification across signable
types and obtains the signing domain from `T::DOMAIN`. Its suite lookup uses the
suite ID supplied by the signed value. The byte-type macros generate uniform
implementations for distinct crypto types, with redacted formatting and
zeroization for secrets. [Signing implementation](../crates/proto/src/signed.rs) ·
[Crypto types](../crates/crypto/src/types.rs)

## Refactoring and file size

- Treat code cleanup as technical-debt work. Refactor across functions, modules,
  or crates when that gives a duplicated rule one owner, removes a layer of
  indirection, or makes state and control easier to follow. Apply DRY to shared
  knowledge and rules. Keep independent rules explicit when they can evolve
  independently.
- Introduce a shared abstraction or generalization when it reduces maintenance
  across its implementations, call sites, and tests. Favour a domain name, a
  small interface, fewer concepts to learn, and a clear path for a likely change.
  Move existing callers onto the shared implementation and remove redundant
  paths. Preserve observable behaviour throughout a behaviour-preserving refactor.
- Plan a split around **1,500 lines** and keep hand-written Rust source and test
  files at or below **2,000 lines**. Split existing oversized files as part of
  refactors that touch their responsibilities. Extract cohesive modules or test
  suites around invariants, lifecycle, or behaviour. Keep files smaller when
  separate responsibilities become clear sooner.

## Performance on critical paths

See [workflow measurements](workflow-performance.md) for the ADR 0084
attachment driver, process counters, client costs and representation experiments.

1. **Establish a baseline.** Use an optimized build with production features and
   representative input sizes and mixes. Measure a relevant end-to-end metric
   such as p99 delivery latency, sync throughput, or replay time. Repeat runs and
   use a focused benchmark to isolate the suspected cost. Record the revision,
   workload and seed where applicable, Rust version, target, CPU, build profile,
   feature flags, and run-to-run variation.
2. **Find the bottleneck.** Sample the running workload and distinguish time on
   CPU from waiting on I/O, locks, or scheduling. Follow the evidence through
   algorithmic work, allocations and copies, data layout and locality, and
   repeated parsing, validation, or dispatch. Start with `perf record` on Linux
   or Instruments Time Profiler on macOS.
   [Linux perf recording](https://www.man7.org/linux/man-pages/man1/perf-record.1.html) ·
   [Instruments CPU profiles](https://developer.apple.com/documentation/xcode/analyzing-cpu-profiles-with-call-tree-views)
3. **Inspect optimized machine code.** For example, run
   `cargo rustc --release -p airc-proto --lib -- --emit=asm` to emit assembly for
   the protocol crate. Inspect the concrete instantiation and caller that are hot
   in the shipping build. Disassemble the final binary when cross-crate inlining
   or link-time optimization matters. Look for redundant checks and branches,
   indirect calls, missed inlining or vectorization, spills, and code duplication.
   Confirm that removing the suspected cost improves the workload.
   [Cargo compiler arguments](https://doc.rust-lang.org/cargo/commands/cargo-rustc.html) ·
   [rustc output options](https://doc.rust-lang.org/rustc/command-line-arguments.html#--emit-specifies-the-types-of-output-files-to-generate)
4. **Use hardware events to test the hypothesis.** Use the processor's
   performance monitoring unit (PMU) through `perf stat` on Linux or CPU Counters
   in Instruments on supported Macs. Choose events that match the bottleneck,
   such as cycles and retired instructions, branch misses, or cache and TLB
   misses. Use counter-overflow sampling via performance monitoring interrupts
   (PMIs) where supported to locate costly events. Check event definitions and
   availability for the CPU, counter multiplexing, and sampling skid. Normalize
   counts per unit of work and use smaller event groups or lower sampling rates
   when measurement overhead or multiplexing affects the result.
   [Linux PMU events](https://man7.org/linux/man-pages/man1/perf-list.1.html) ·
   [Instruments CPU Counters](https://developer.apple.com/videos/play/wwdc2025/308/) ·
   [Counter-overflow sampling](https://www.intel.com/content/www/us/en/docs/vtune-profiler/user-guide/2024-2/hw-event-based-sampling-collection.html)
5. **Verify the gain.** Compare before and after on the same workload and target.
   Check the primary metric alongside relevant tradeoffs such as tail latency,
   memory, binary size, and compile time. Preserve validation, cryptographic
   guarantees, backpressure, and durability. Record the measurements and their
   limits with the change so a later reader can reproduce them.

### Benchmarks

Release benchmarks are ignored tests. Each prints its results.
Their measurements are recorded with the change that motivated them.

| Workload | Command | Record |
|---|---|---|
| Journal growth, checkpoints, open time, restore and replay | `AIRC_JOURNAL_MESSAGES=20000 cargo test --release -p airc-runtime --lib benchmark_journal_growth -- --ignored --nocapture` | [ADR 0015](adr/0015-incremental-checkpoints.md) |
| Journal appends, checkpoints and compaction without and with `PRAGMA fullfsync` (macOS); `AIRC_SYNC_ROUNDS`, `AIRC_SYNC_APPENDS` | `cargo test --release --locked -p airc-store --lib benchmark_full_sync -- --ignored --nocapture` | [Journal sync on macOS](#journal-sync-on-macos) |
| Addressed waits | `cargo test --release -p airc-daemon --lib benchmark_addressed_waits -- --ignored --nocapture` | [ADR 0020](adr/0020-addressed-waits.md) |
| Reads of edited and retracted messages, and sends, through the local API | `cargo test --release -p airc-daemon --test benchmark benchmark_reads -- --ignored --nocapture` | [Request latency](daemon.md#request-latency) |
| `peer_list` with named and unconnected peers; idle CPU with `AIRC_BENCH_IDLE_SECONDS` | `cargo test --release -p airc-daemon --test benchmark benchmark_peer_list -- --ignored --nocapture` | [Request latency](daemon.md#request-latency) |
| Two connected daemons at rest without chat traffic, 24 s after a 14 s warm-up. Set `AIRC_BENCH_IDLE_SECONDS` for a different interval. | `cargo test --release --locked -p airc-daemon --test benchmark benchmark_idle -- --ignored --nocapture` | [Idle measurements](daemon.md#idle-measurements) |
| A member's delivery and local requests while other endpoints send costly input; `AIRC_BENCH_FLOODERS`, `AIRC_BENCH_ADD_MEMBER=0` | `cargo test --release -p airc-daemon --test benchmark benchmark_busy_ingress -- --ignored --nocapture` | [ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md#verification) |
| Connection setup with `airc/1` and `airc/2` peer authentication | `cargo test --release -p airc-net --features test-utils --test connection_benchmark benchmark_connection_setup -- --ignored --nocapture` | [Peer authentication](daemon.md#peer-authentication) |
| Established connections, periodic traffic, peer state and delivery | `cargo test --release --locked -p airc-net --features test-utils --test connection_benchmark benchmark_connected_transport -- --ignored --nocapture` | [Connected transport](#connected-transport) |
| Cached binding encoding and delivery | `cargo test --release --locked -p airc-net --features test-utils --test connection_benchmark benchmark_sync_buffers -- --ignored --nocapture` | [Shared transport buffers](#shared-transport-buffers) |
| Receive scheduling without QUIC | `cargo test --release --locked -p airc-net --features test-utils --lib benchmark_ingress -- --ignored --nocapture` | [Transport assembly and ThinLTO](#transport-assembly-and-thinlto) |
| Live delivery, catch-up sync, unread counts | `AIRC_SYNC_MESSAGES=8000 cargo test --release -p airc-node --test sim benchmark_delivery -- --ignored --nocapture` | Commit history of `crates/node/tests/sim/benchmark.rs` |
| Recent messages readable by a returning member during a 30-second connection over a byte-rate link, from a member and from a mailbox, with the daemon's per-peer send queues; `AIRC_CATCH_UP_OLD`, `_FILES`, `_FILE_BYTES`, `_RECENT`, `_RATE`, `_LATENCY_MS`, `_WINDOW_MS`, `_INJECT_MS`, `_QUEUES=0` for unqueued sends; `AIRC_LOG=airc_node=debug` logs each sync decision with simulated time | `cargo test --release --locked -p airc-node --test sim catch_up::benchmark_catch_up_in_a_short_connection -- --exact --ignored --nocapture` | [ADR 0084](adr/0084-end-to-end-performance.md#catch-up-results), [ADR 0086](adr/0086-paced-catch-up.md#step-2-measure) |
| One member catching up a backlog of one owner between two loopback release daemons (macOS): time, CPU of both, bytes over `lo0`, the member's live heap, footprint, freed large blocks and state per message; `--allocations` sums every allocation the member makes by subsystem from `malloc_history`. 4,000 messages by default, within the default owner quota | `python3 scripts/measure-catch-up.py ~/.cache/cargo-target/release/airc --suite hybrid [--allocations]` | [ADR 0089](adr/0089-carry-text-not-overhead.md) |
| One missing entry near either end of a log | `cargo test --release -p airc-node --lib profile_sparse_sync -- --ignored --nocapture` | [Sparse sync](#sparse-sync) |
| Timeline rendering | `cargo test --release -p airc-gui --no-default-features profile_timeline -- --ignored --nocapture` | [Timeline profile](gui-development.md#timeline-profile) |
| Image previews | `cargo test --release -p airc-gui profile_image_previews -- --ignored --nocapture` | [Image preview profile](gui-development.md#image-preview-profile) |
| Retractions, edits, an ACL operation, catch-up, journal replay, and a checkpoint, classic and hybrid | `AIRC_REVISION_MESSAGES=2000 cargo test --release -p airc-node --test sim benchmark_retractions -- --ignored --nocapture` (`AIRC_SUITE=classic` or `hybrid` selects one) | [ADR 0031](adr/0031-hybrid-post-quantum-cryptography.md#verification) |
| ACL resolution over long membership histories: live latency, journal replay, checkpoint restore, an unrelated channel | `AIRC_ACL_OPERATIONS=1000,5000,10000 cargo test --release -p airc-node --test sim benchmark_membership_history -- --ignored --nocapture` | [Library review N2](library-review.md#n2-acl-ancestor-sets-grow-with-the-square-of-the-operation-count) |
| Read pages of 80 with edits and retractions | `cargo test --release -p airc-node --test sim benchmark_read_pages -- --ignored --nocapture` | [Edits and retractions](protocol.md#edits-and-retractions) |
| History archive export and import | `AIRC_ARCHIVE_EPOCHS=180 cargo test --release -p airc-node --test owner_migration benchmark_history_archive -- --ignored --nocapture` | [History archive](succession.md#limits) |
| Largest migration history and roster | `cargo test --release -p airc-proto --test migration benchmark_largest_migration_evidence -- --ignored --nocapture` | [Evidence](succession.md#evidence) |
| Sign, verify, encapsulate, and key display per suite | `cargo test --release -p airc-crypto --test suite_costs -- --ignored --nocapture` | [Hybrid suite](crypto.md#hybrid-suite) |
| Digest map keys against `SmallVec<[u8; 32]>` | `cargo test --release -p airc-crypto --test digest_bytes -- --ignored --nocapture` | Commit history of `crates/crypto/tests/digest_bytes.rs` |

Peak memory at revision `aa365a5` unless a row names another (release
build, Apple M1 Pro, macOS 27; `/usr/bin/time -l` for peak resident
memory, `heap PID` for a running daemon). Each figure includes the
harness. Repeated runs of each benchmark differ by less than 5%:

| Workload | Peak resident memory |
|---|---|
| Journal benchmark, 5,000 / 20,000 messages, then a restore (`2e6434d`) | 57 / 210 MB |
| Delivery and catch-up, four replicas, 2,000 / 8,000 messages (the harness keeps every datagram) | 64 / 217 MB |
| Daemon holding 5,000 messages | 22 MB of heap in 46,000 allocations; 34 MB physical footprint |
| Idle daemon, empty / 5,000 messages | 18 / 45 MB resident; under 0.3% of a core |
| Timeline profile | 30 MB |
| Image preview profile (images up to 7979 × 2298) | 133 MB |

Profiling tools on macOS. Build with
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` for symbols without
changing code generation.

| Question | Tool |
|---|---|
| Instructions, cycles, peak resident memory of a run | `/usr/bin/time -l` |
| Allocations of a running daemon by size | `heap PID` |
| Where time goes, with call stacks | `xctrace record --template 'CPU Profiler'` (samples on cycle-counter overflow; needs developer mode, `DevToolsSecurity -enable`), or `samply record --save-only --unstable-presymbolicate` |
| Counter totals and ratios per interval | `xctrace record --template 'CPU Counters'` |
| Where another hardware event occurs | CPU Counters overflow sampling, attributed by [`scripts/attribute-pmi.py`](../scripts/attribute-pmi.py) |

For overflow sampling on an event such as `L1D_CACHE_MISS_LD_NONSPEC`,
pass `--recording-options FILE` with the options that
`--show-recording-options` prints, `sampleByTime` false, a manual
configuration, and the event's name from the processor's database in
`/usr/share/kpep`. On the M1 Pro these samples carry no call stacks, even
in developer mode, and are throttled below a threshold of about 50,000
events. Recorded with `--instrument 'Time Profiler'`, the script gives each
one the stack of the nearest time sample on its thread and reports each
frame's share of the events against its share of the time.

At revision `fc4e97d`, L1D load misses on the delivery and catch-up
benchmark follow time: verification and ingest have 0.86–0.93 times their
share of the time. Signing has 1.4–1.7 times, from the Ed25519 base-point
table, and reading 2.3–3.5 times, at under 1% of the time.

A Time Machine backup or other system activity shares the cores during a
run. Repeat each measurement and compare runs made in the same conditions.

### Journal sync on macOS

`fsync` on macOS leaves data in the drive's write cache. `PRAGMA fullfsync`
makes SQLite sync with `F_FULLFSYNC`, which flushes that cache
([#121](https://github.com/hugoferreira/airc/issues/121)). It adds about
4 ms to each commit on the machine below.

Apple M4 Max, internal SSD, APFS, macOS 27.3, rustc 1.100.1, release
profile, on AC power. Other work ran throughout, with load averages of
13–277, so the tail figures are noisy.

`benchmark_full_sync` alternates the setting within one build. Entries are
4 KiB. The ranges are the medians of three runs:

| Operation | Without | With |
|---|---:|---:|
| Append of one entry | 82–85 µs | 4.2–4.3 ms |
| Append of 64 entries in one commit | 0.59–0.63 ms | 6.2–6.6 ms |
| Checkpoint | 0.13–0.15 ms | 4.3–4.7 ms |
| Compaction | 0.98–1.02 ms | 12.7–13.3 ms |

The remaining rows compare `e0e13846` with `420a374b`, three runs each in
the order A/B/B/A/A/B:

| Workload | Without | With |
|---|---:|---:|
| `message_send` through the local API, median | 0.16–0.20 ms | 4.0–4.2 ms |
| `message_send`, 99th percentile | 0.6–5.0 ms | 16–61 ms |
| 5,000 messages, one commit each, total | 0.47–0.82 s | 20.0–23.0 s |
| Catch-up of 4,000 messages, two loopback daemons | 3.16–3.18 s | 3.17–3.45 s |

Appends hold the caller's thread, so a daemon that commits once per event
is limited to about 200–250 commits per second. Catch-up of 10 messages took
1.63–1.80 s, and the script polls every 0.25 s, so the last row cannot
resolve a small difference. Reads showed no consistent change. No
measurement cut the power. External drives, battery power, iOS and a
mailbox with many writers were not measured.

### Journal replay and writes

The baseline was `f088c1ad` on an Apple M1 Pro, macOS 27.2.1, arm64,
Rust 1.100.1, release profile, `airc-runtime` with `test-utils` for seeded
entropy. A temporary probe used a SQLite backup of the default daemon's
version 36 journal. The checkpoint held 2,559 rows and 656,271 bytes of
uncompressed state. Two tail records brought the restored count to 2,561.
The probe loaded no identity keys. The private table was empty.

For each process, start from a fresh disposable copy of the same backup.
Warm the file with `Log::open`. Measure process PMU deltas around each loop,
excluding preparation. Interleave baseline and candidate in A/B/B/A order
four times. Values below are medians per operation across eight processes
per build. Cycle ranges are the smallest and largest process results.

| Operation per process | Retired instructions before → after | Cycles before → after (range) |
|---|---:|---:|
| Open and drop the journal, 20 times | 35.16M → 34.88M | 14.35M (13.3–15.5) → 12.81M (12.3–13.2) |
| Open, replay into a fresh node and drop, 10 times with a second connection open | 83.17M → 82.66M | 27.81M (27.4–28.4) → 26.56M (26.3–26.8) |
| Driver event with no records, 200,000 times | 837 → 364 | 154 (154–155) → 62 (61–63) |
| Private key miss, 3,000 times | 25.62k → 17.74k | 6.69k (6.57–6.96) → 5.14k (5.04–5.24) |
| First private page, 48-byte keys, limit 32, 3,000 times | 103.8k → 18.48k | 23.03k (22.6–28.9) → 5.39k (5.31–5.48) |

Opening the journal took 4.82 → 4.21 ms. Replay alone varied from the
combined result, with 52.57M → 52.10M instructions and 14.14M → 14.44M
cycles. In separate fresh processes holding the journal and restored node,
physical footprint after replay was 20.15 MiB (19.92–20.77) → 17.96 MiB
(17.81–18.31). This measures neither peak memory nor a running daemon.
The startup scan uses a 256 KiB SQLite page cache, then restores the
connection's normal budget. The driver releases the encoded checkpoint
after replay. The private page query keeps one plan across limit changes.
Check the SQLite recompile counter with
`cargo test --locked -p airc-store --lib private_pages_reuse_one_query_plan`.

To isolate redundant writes, repeat the two existing records on a scratch
copy with an unchanged restored node. Include compaction in the measured
driver call. Preload 255 records outside the interval and time the last
record 12 times per process. Median instructions stayed at 25.72M and
cycles moved from 7.64M to 7.38M with overlapping ranges. For a single
batch of 256 repeated records from an empty tail, 15 times per process,
instructions fell from 36.08M to 14.87M and cycles from 9.95M to 4.24M.
This isolates the avoided append and deletion. It excludes adding 256
distinct entries to the replica. Ordinary single appends and 128-record
appends showed no clear improvement. Check recovery at both thresholds
and rollback on a failed checkpoint with `cargo xtask scenario runtime-journal restart`.

### Journal indexes and row layout

The [ADR 0084](adr/0084-end-to-end-performance.md) startup and long-session
workloads share a storage tradeoff. Keep the current schema as the baseline.
On a fresh backup of the default daemon's version 36 journal, SQLite 3.54.1
used the integer primary key for the checkpoint and the existing BLOB
primary keys for keyed lookups, conflict checks and deletes.
`EXPLAIN QUERY PLAN` showed that replay reads the entire tail in position
order without a separate sort. Restoring the replica needs every checkpoint
row. The [store](../crates/store/src/lib.rs) scans the table sequentially
and sorts the unique keys in Rust.

A temporary release probe used the queries at `a6828c45` (published as
`b7c5f8dc`) with bundled SQLite, rusqlite 0.43.0 and the same M1 Pro and
Rust toolchain as the [replay measurements](#journal-replay-and-writes).
The tables give median PMU counts in millions and the range of cycles.

For each read, collect all 2,559 key/value pairs in key order with a 256 KiB
page cache. Verify identical output across layouts. Rotate and reverse the
order over eight rounds, warming each variant before 20 measured reads.

| Read path | Retired instructions (M) | Cycles (M) | Cycle range (M) |
|---|---:|---:|---:|
| Table scan and Rust sort | 12.65 | 3.76 | 3.60–4.11 |
| Existing key index with `ORDER BY key` | 13.60 | 4.67 | 4.44–4.98 |
| Covering index on `(key, value)` | 11.86 | 3.67 | 3.54–4.08 |
| `WITHOUT ROWID` table | 11.85 | 3.71 | 3.59–4.24 |

For writes, set aside every tenth row in scan order starting with the first.
Load the other 2,303 rows into a fresh database and truncate the WAL.
Measure one transaction inserting the 256 reserved rows in key order with
the store's upsert, `synchronous=FULL` and `secure_delete=ON`. Rotate and
reverse the order over 12 rounds. WAL sizes are from the first round.

| Row layout | Retired instructions (M) | Cycles (M) | Cycle range (M) | WAL bytes |
|---|---:|---:|---:|---:|
| Current table and primary key | 26.58 | 7.74 | 6.62–8.90 | 560,352 |
| Additional covering index | 119.91 | 35.71 | 33.93–37.85 | 2,678,032 |
| `WITHOUT ROWID` table | 95.40 | 27.52 | 24.81–29.97 | 2,138,312 |

These measurements isolate row access. They exclude checkpoint compression,
node replay and compaction. Read cycle ranges overlap for the current layout
and both alternatives that increased write costs.

Private-state pagination seeks past the cursor using the key index, then
filters by key length. An index on `(length(key), key)` allowed SQLite to
seek on both terms. The private table was empty. Revisit that index if a
populated journal shows many keys of other lengths skipped per page.

### Connected transport

The loopback benchmark runs a hub and 16 peers in one process on two
Tokio workers. It uses unpinned `airc/2` with authentication key seeds
0–16. After two seconds of warm-up, it checks that all peers proved
their keys. The quiet and periodic phases each last 12 seconds by
default (`AIRC_BENCH_IDLE_SECONDS`). Every six seconds in the periodic
phase, each peer exchanges one 512-byte frame in each direction with
the hub. The benchmark then reads peer state 80,000 times and delivers
8,192 individual 512-byte frames, checking each payload and the presence
of a proven key.

In a separate baseline profile, 379 of 380 samples at one call site
in `peer_state` were in endpoint key decompression. The optimized
binary looks up the bytes in maps of validated endpoint IDs. An
ordinary send on a live connection also skips copying the routes and
locking the dial table. A new dial still validates the ID. The proof
and pin requirements are unchanged.

Both release builds used `3771b381` with the same pending dial-retry
changes, Rust 1.100.1, `aarch64-apple-darwin`, Apple M1 Pro and macOS
27.2.1. The table gives medians from six interleaved runs per build.
Read `proc_pid_rusage` (`RUSAGE_INFO_V4`) on each `phase=` line, ending
at `phase=done`. Difference the process instruction and cycle counters
and convert the change in user plus system time with `mach_timebase_info`.
CPU time covers the whole phase, including both ends of every connection.

| Phase | CPU ms before → after | Instructions before → after | Cycles before → after |
|---|---:|---:|---:|
| Quiet, 12 s | 21.0 → 23.0 | 28.2M → 32.6M | 57.6M → 63.1M |
| Periodic, 64 frames in 12 s | 33.1 → 26.1 | 63.1M → 53.7M | 85.1M → 68.4M |
| Peer state, counters per read | 336 → 16.6 | 28,914 → 3,056 | 12,350 → 626 |
| Delivery, counters per frame | 927 → 796 | 334,379 → 297,990 | 313,596 → 257,487 |

Delivery used 328–337 thousand instructions per frame before and
287–322 thousand after. Other builds ran concurrently. Delivery p99
varied from 0.39–5.77 ms before and 0.22–5.75 ms after. Periodic CPU
time ranged from 27.7–41.0 ms before and 23.0–36.6 ms after.

The quiet runs show no consistent CPU saving. In two additional
concurrent pairs over 120 s, the baseline used 514 and 772 ms of CPU
and the changed build used 508 and 512 ms. Interrupt wakeups rose from
1,373–1,458 to 1,548–1,553. QUIC keep-alives are unchanged. These
measurements exclude daemon sync, relays and NAT traversal.

An empty receive queue starts without storage. After the first frame
on a single connection, it reserves one 80-byte slot instead of four on
this target. It can grow for concurrent connections. Whole-process
physical footprint at the end of the short quiet phase overlapped
(15.4–16.3 MiB before and 15.4–15.9 MiB after). Both benchmark binaries
had a 14,778,368-byte text segment.

### Transport assembly and ThinLTO

Use the final linked test executable for assembly inspection. The
`--no-run` option prints its path. On macOS, run
`xcrun llvm-objdump -d "$binary" | rustfilt` and inspect
`State::take`, `Transport::peer_connection` and their callees. Inlining
can move the work into the caller.

On ARM64, the original frame cost called `__udivti3` and the dequeue
path hashed the peer twice. The 2 MiB read limit bounds the product
of bytes and nanoseconds per second. A compile-time assertion checks
that it fits in 64 bits. The linked code uses `udiv` for this division.
Allowance refill and accumulated service still use wide arithmetic.
The scheduler reuses the selected flow. Peer status reads reuse the
connection's immutable TLS group and move the verdict into the result,
removing a second `ldadd` on the key reference count. Each read still
checks the current pins.

The focused ingress benchmark reuses one 512-byte frame across 16
named peers for one million enqueue, dequeue and charge operations.
Simulated time advances by 64 µs per frame with a 10 µs charge. A
standalone `rustc -O` probe of this loop with the ingress module and
an absent proof used 4,283 → 2,944 instructions and 1,021 → 742 cycles
per frame. Across four interleaved pairs, instructions fell 30–32%
and cycles fell 24–30%. This excludes QUIC, I/O and lock contention.

For synchronized process counters, run the connected benchmark executable
with `--ignored --exact benchmark_connected_transport --nocapture` and
`AIRC_BENCH_WAIT=1`. A controller must send a newline on stdin at
`phase=state`, `phase=delivery` and `phase=done`. Read the counters
before releasing each boundary. Both workers can still handle background
QUIC events. Leave the variable unset for an unattended timing run.

The comparison used `c9f40079` with the same benchmark markers in
all three builds, Rust 1.100.1, `aarch64-apple-darwin`, Apple M1 Pro,
macOS 27.2.1 and `test-utils`. With `AIRC_BENCH_IDLE_SECONDS=1`,
only state and delivery were measured. The table gives medians of
eight interleaved runs per build using `proc_pid_rusage`. The middle
column changes the release profile alone.

| Metric | Previous release settings | ThinLTO | ThinLTO and transport changes |
|---|---:|---:|---:|
| Instructions per peer-state read | 3,091 | 2,969 | 1,837 |
| Cycles per peer-state read | 681 | 636 | 448 |
| CPU ms per 80,000 reads | 20.3 | 17.7 | 13.1 |
| Instructions per delivered frame | 296,586 | 301,087 | 294,990 |
| Cycles per delivered frame | 234,363 | 279,854 | 243,985 |
| Delivery p99, ms | 0.40 | 1.24 | 0.89 |
| Benchmark executable, bytes | 21,090,096 | 21,771,440 | 21,773,408 |

Compared with the original build, the final build used 39–42% fewer
instructions and 12–56% fewer cycles per read across paired runs.
Delivery results varied with machine load. During concurrent builds
the median cycles per frame rose from 237,650 to 425,959. In the four
repeat runs after the benchmark builds finished, medians were 215,373
and 213,546, with p99 latency of 0.16 and 0.20 ms. The measurements
do not establish a delivery speedup. Warm benchmark rebuilds took
14 s without cross-crate LTO and 39–40 s with it under varying load.
These size and time figures apply only to the test executable.

### Shared transport buffers

Cloning a signed value shares one immutable owner of the original
payload and signature. Postcard counts byte strings by length before
allocating the output frame. A push encodes each distinct ordered batch
once per sync version. This reuse ends with the push. Each destination
still has its own eligibility check, proof requirement and queued send.

The daemon and mailbox hand QUIC a shared buffer. In `noq-proto` 1.6.0,
the send buffer retains supplied chunks larger than 1,452 bytes and
copies smaller chunks into combined segments. The threshold applies to
each accepted chunk, which can be shorter than the frame under flow
control. On receipt, one chunk can pass through ingress unchanged.
Fragmented frames still need a contiguous buffer for decoding. A slice
can keep a larger allocation alive until its last user drops it.

On ARM64 the inline size of `Signed<TransportBinding>` fell from 56 to
8 bytes. Each distinct signed value has one additional shared allocation
holding the two vectors and reference counts. `Datagram` grew from 72 to
80 bytes. Rust callers constructing a datagram from a vector now use
`bytes: bytes.into()`. The wire encoding and journal format are unchanged.

Run the benchmark above with `AIRC_BENCH_WAIT=1` to collect process
counters. Acknowledge each marker on stdin as for the connected
transport benchmark. The `encode` phase runs 50,000 rounds. Each round
clones one cached hybrid binding and uses it in four sync frames with
empty summaries. The `small` and `hybrid` phases each send 4,096
prebuilt frames sequentially on one established loopback connection.
The receiver checks every payload. Both endpoints use two Tokio workers
in one process. The default 8 MiB burst and 1 MiB/s read allowance
pace the hybrid phase. It measures CPU under that policy.

For a baseline on `f44b1092`, copy the new benchmark into the old
test target, pass the vector directly into `Datagram` and use
`hub.send_with_peer_proof_if(&frame.to, &frame.bytes, None, Some(&permit))`.
The measurements used Rust 1.100.1, ThinLTO, Apple M1 Pro and macOS
27.2.1. Each run used two fresh endpoints. In a separate loopback
probe, all 8,192 frames of 512 bytes arrived in one chunk, while each
of 1,024 hybrid frames of 5,514 bytes took four chunks. QUIC can split
frames differently on other paths.

These are medians from four runs of each release build, alternating
in ABBA then BAAB order. Instructions and cycles are per four-frame
round for encoding and per received frame for delivery. CPU time is
for the entire phase. The counters cover the whole process.

| Work | Instructions before → after | Cycles before → after | CPU ms before → after |
|---|---:|---:|---:|
| Encode four hybrid sync frames | 36,387 → 11,135 | 7,936 → 2,658 | 140.1 → 45.1 |
| Deliver 512 bytes | 299,292 → 291,607 | 372,913 → 342,062 | 608.9 → 542.1 |
| Deliver 5,514 bytes | 717,841 → 736,727 | 1,049,027 → 1,048,187 | 1,630.1 → 1,642.5 |

Encoding used 68–70% fewer instructions and 66–67% fewer cycles in
paired runs. Sharing alone saved 25% of median encoding instructions
in a separate comparison before pre-sizing. The size pass counts all
summary fields, so measure larger summaries separately. The benchmark
excludes signature generation and verification, journal I/O and fan-out.

Concurrent builds made delivery results noisy. Small-frame cycles
ranged from 317–407 thousand before and 268–363 thousand after.
Hybrid delivery used 2.6% more median instructions, with paired
changes from −3.5% to +4.6%. Physical footprint after hybrid delivery
overlapped at 5,840–6,240 KiB before and 5,824–6,144 KiB after.
These runs establish no consistent whole-process memory or delivery
speed improvement. An alternative reader using eight inline chunk
handles and `read_many_chunks` increased hybrid delivery instructions
by 2–6% in all four pairs against baseline, so it was dropped.

### Sparse sync

When a peer lacks at most one batch, `Channel::missing_for` sorts the
missing entries by arrival index. This avoids walking back through a long
log to find one old gap. Each entry carries a `usize` in memory. Restore
rebuilds the indices from the arrival order already in the checkpoint.

On an Apple M1 Pro with Rust 1.100.1, a single gap at position 1 in a
4,096-entry log took 22.78 µs per call before indexing and 0.79 µs after.
At position 4,094 the times were 0.77 and 0.73 µs. Each figure is the
median of six release runs of 1,000 calls. The benchmark uses one author
and eight-byte test IDs. It measures batch selection and checks the
returned payload. Total daemon CPU also depends on peer traffic and
other work.

## Verification

Run the workspace build, tests, format check, and warning-free Clippy from
[AGENTS.md](../AGENTS.md), with `cargo fmt --all -- --check` for a read-only
format check. Check affected targets and feature combinations, including the
normal production configuration. Exercise the changed invariant through normal
callers and cover the relevant rejection, retry, restart, or reordering paths.
Use the owning crate's simulation, protocol fixtures, API snapshot, or process
tests as applicable.

### Test suites

| Scope | Command |
|---|---|
| Full workspace | `cargo test --workspace` |
| Node on the simulated network | `cargo test -p airc-node --test sim` |
| Node through a loopback iroh relay | `cargo test -p airc-node --test iroh` |
| CLI command scenarios | `cargo test -p airc-cli --test cli` |
| One CLI command family | `cargo test -p airc-cli --test cli cases::batch` |
| MCP over stdio | `cargo test -p airc-cli --test mcp` |
| MCP protocol and task-exchange scenarios | `cargo xtask scenario mcp`, optionally with `protocol` or `task_exchange` |
| Settings files and default directories | `cargo test -p airc-cli --test settings` |
| Project skill installation | `cargo test -p airc-cli --test skills` |
| macOS login service (needs a launchd login session) | `cargo test -p airc-cli --test service` |
| Desktop with default features | `cargo test -p airc-gui --lib` |
| Desktop without the window backend | `cargo test -p airc-gui --no-default-features --lib` |
| Feature runner contract | `cargo test -p airc-testing` |

CLI command families live under `crates/cli/tests/cli` and share one test target.
The [CLI thread-watch feature](../crates/cli/tests/features/threads/watching.feature)
runs in the same target. The fixtures create isolated state directories, start loopback daemons, and
clean up child processes. Short commands capture input and output through
temporary files. The MCP and mailbox tests use a line reader with deadlines
for subprocess I/O and exit. [CLI fixtures](../crates/cli/tests/common) ·
[GUI fixtures](../crates/gui/src/app/tests/fixture.rs)

Run the opt-in LAN lookup test on a host with local multicast support.

```sh
cargo test -p airc-cli --test cli cases::discovery::lan_lookup_by_endpoint_key_finds_a_direct_address -- --ignored --exact
```

Release benchmarks are listed under [Benchmarks](#benchmarks).

### Verify user-facing documentation

Check CLI examples against the built `airc` command and its per-command
help. Compare local API examples with `airc schema`, the
[schema snapshot](api-schema.snap), and responses from a temporary daemon.
For MCP arguments and annotations, initialise `airc mcp` and inspect its
`tools/list` response. Copy settings examples into the real loader or a test
fixture so renamed fields and version changes surface during verification.
