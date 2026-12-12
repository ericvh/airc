# Rust development best practices

Toolchain, workspace-wide rules, and the standard commands are in the root
[AGENTS.md](../AGENTS.md). Follow the owning crate's `AGENTS.md` and the
workspace's [architecture](architecture.md) and [trust model](trust.md).

## Build profiles

| Profile | Debug information | Output | Use |
|---|---|---|---|
| `dev` (default) | File and line for workspace crates, none for dependencies | `target/debug` | Everyday builds and tests. Backtraces name file and line |
| `debugging` | Full, for every crate | `target/debugging` | A debugger session that inspects variables |
| `release` | Cargo's default | `target/release` | Measurements and installs |

```sh
cargo build --profile debugging -p airc-cli
cargo test --profile debugging -p airc-node -- --nocapture
```

- `debugging` inherits `dev`, including the optimized Argon2 and BLAKE2.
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

Release benchmarks are ignored tests. Each prints one line of results.
Their measurements are recorded with the change that motivated them.

| Workload | Command | Record |
|---|---|---|
| Journal growth, checkpoints, open time, restore and replay | `AIRC_JOURNAL_MESSAGES=20000 cargo test --release -p airc-runtime --lib benchmark_journal_growth -- --ignored --nocapture` | [ADR 0015](adr/0015-incremental-checkpoints.md) |
| Addressed waits | `cargo test --release -p airc-daemon --lib benchmark_addressed_waits -- --ignored --nocapture` | [ADR 0020](adr/0020-addressed-waits.md) |
| Reads of edited and retracted messages through the local API | `cargo test --release -p airc-daemon --test benchmark benchmark_reads -- --ignored --nocapture` | [Request latency](daemon.md#request-latency) |
| `peer_list` with named and unconnected peers; idle CPU with `AIRC_BENCH_IDLE_SECONDS` | `cargo test --release -p airc-daemon --test benchmark benchmark_peer_list -- --ignored --nocapture` | [Request latency](daemon.md#request-latency) |
| A member's delivery and local requests while other endpoints send costly input; `AIRC_BENCH_FLOODERS`, `AIRC_BENCH_ADD_MEMBER=0` | `cargo test --release -p airc-daemon --test benchmark benchmark_busy_ingress -- --ignored --nocapture` | [ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md#verification) |
| Connection setup with `airc/1` and `airc/2` peer authentication | `cargo test --release -p airc-net --features test-utils --test connection_benchmark -- --ignored --nocapture` | [Peer authentication](daemon.md#peer-authentication) |
| Live delivery, catch-up sync, unread counts | `AIRC_SYNC_MESSAGES=8000 cargo test --release -p airc-node --test sim benchmark_delivery -- --ignored --nocapture` | Commit history of `crates/node/tests/sim/benchmark.rs` |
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
