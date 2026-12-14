# Workflow measurements for ADR 0084

These are synthetic release workloads for [ADR 0084](adr/0084-end-to-end-performance.md).
The local API and signed peer formats remain unchanged.

## Attachment delivery

On 2026-12-12 a 4 MiB transfer used about 13 MiB less peak combined
physical footprint on classic and hybrid loopback channels. The ranges
did not overlap. Most of the instruction reduction was in the receiver.

| Suite and build | Peak MiB, median (range) | Verified ms, median (range) | CPU ms | Million instructions | Million cycles |
|---|---:|---:|---:|---:|---:|
| Classic before | 163.1 (160.5–165.0) | 381 (366–436) | 462 | 2,959 | 1,218 |
| Classic after | 149.8 (148.9–151.1) | 314 (290–328) | 381 | 2,481 | 1,015 |
| Hybrid before | 163.5 (162.3–163.9) | 791 (707–854) | 780 | 6,654 | 2,240 |
| Hybrid after | 150.5 (149.6–151.2) | 587 (544–739) | 646 | 6,029 | 1,941 |

Four transfers per build and suite in ABBA then BAAB order on an Apple
M1 Pro, macOS 27.2.1, aarch64-apple-darwin, Rust 1.100.1, release with
thin LTO and default CLI features. The baseline was a6828c45f1ad with
the driver added, the candidate 4c4b53f07815 with this change. The
intervening commit changed documentation. Both checkouts had unrelated
edits. The CLI builds differed in size (53,713,568 and 54,013,552 bytes,
SHA-256 prefixes ebedc47e2767 and eed1592e57de). The candidate build also
built other test targets. Do not attribute the binary size difference to
the transfer code alone. Concurrent builds and ACL profiling raised system
load. The hybrid latency and instruction ranges overlapped.

A 1 ms stack sample on the receiving daemon showed chunk decryption under
`Channel::assemble` during an incomplete transfer. Each arrival could
cause a waiting read to reopen the same prefix. The receiver now checks
availability, validity and epoch before allocating the output and opening
pieces. Disassembly of the linked arm64 CLI with `xcrun llvm-objdump`
shows the validity loop ahead of the loop calling `held_body`. The
receiver went from 1,338 to 851 million median instructions on classic
and 2,682 to 2,044 million on hybrid. The sender's medians rose by about
1% with overlapping ranges. Classic median attach reply time was 120
and 122 ms, hybrid 376 and 310 ms.

The client serialises a borrowed request directly to JSON. The daemon drops
the hex input before taking the write lock, serialises attachment results
directly, and writes pre-encoded results of at least 64 KiB between a
prefix and a suffix. This saves a second result buffer at the cost of
two more writes. Both directions still carry hex, and both encryption and
socket I/O still involve copies.

### Reproduce

```sh
probe_dir=$(mktemp -d)
xcrun clang -O2 -Wall -Wextra -Werror scripts/transfer-counters.c -o "$probe_dir/probe"
AIRC_BENCH_PROBE="$probe_dir/probe" AIRC_BENCH_SUITE=hybrid \
  AIRC_BENCH_MODE=direct AIRC_BENCH_BYTES=4194304 \
  cargo test --release --locked -p airc-cli --test cli benchmark_attachment_delivery -- --ignored --nocapture
cargo test --release --locked -p airc-cli --test cli benchmark_offline_attachment -- --ignored --nocapture
```

The optional probe uses macOS process counters. Omit it to time the same
operation without sampling. Run classic and hybrid with 1,024, 32,768,
32,769, 1,048,576 and 4,194,304 bytes. Each run uses fresh state, a
retry key scoped to that state and byte i modulo 251. Start before file
read, observe the message after the attach reply via successive one-second
long polls, wait up to 20 seconds for retrieval, decode and compare every
byte. The visible timestamp includes the wait for the reply. A timeout
or missing ID fails the test.

The probe samples the driver and both daemons in sequence about every
millisecond and takes the largest sum. Shared pages may count twice and
short peaks may be missed. CPU and hardware counters end at the stop
marker after verification and thread joins. The separate settled sample
follows a 250 ms delay. The candidate checks for matched send completions
before that delay, whereas the original probe started the delay at stop.
The driver now also requires 50 ms of quiet across peers, added after
the comparison. Activity cannot see work still waiting for a send slot.
The settled values are not directly comparable. No allocation trace was
collected and the timings do not separate journal, signing and sync costs.

### Controls

All 66 runs passed, including a baseline client with candidate daemons
and the reverse for both suites. No failed send attempts were observed.
A single run per suite without sampling took 292 and 551 ms. The probe
overhead cannot be isolated from scheduling noise with those counts.

- `fanout` verified the two recipients at 369 and 455 ms on classic
  (18.4 MB/s aggregate), 608 and 617 ms on hybrid (13.6 MB/s).
- `retry` repeated an upload with the same key and checked the message
  ID, disconnected during the reply to retrieval, then retrieved the
  entire file over a fresh connection in 419 and 679 ms total.
- Separate classic mailbox run, sender offline after storage and mailbox
  restarted. Storage took 328 ms through confirmation of every piece.
  Reader startup through verified retrieval took 328 ms.
- `mixed` and `text` schedule 100 messages 10 ms apart and include
  sender queueing. Median per-run p99 during transfer went from 321 to
  146 ms on classic and 1,230 to 789 ms on hybrid. Hybrid ranges
  overlapped. During builds, text-only p99 went from 21 to 10 ms on
  classic and 7 to 14 ms on hybrid. Repeating the 16 text-only runs
  after compilation gave 7.3 to 6.3 ms and 7.7 to 7.5 ms, with overlapping
  ranges. There is no reliable text-only latency change.

## Representations and sharing

```sh
cargo test --release --locked -p airc-api --test representations -- --include-ignored --nocapture --test-threads=1
cargo test --release --locked -p airc-cli --test cli benchmark_invitation_delivery -- --ignored --nocapture
```

A Unix socket pair echoed the same verified 4 MiB payload eight times
after warm-up. Medians were 125 ms with an intermediate JSON value,
100 ms with direct hex JSON, 40 ms with unpadded Base64url JSON, 15 ms
with binary and copied pieces, and 11 ms with binary and borrowed slices.
The last variant borrows only at the split into 32 KiB pieces. It still
allocates receive buffers. The ranges for the binary cases overlapped.
The experiment excludes encryption, persistence and peer transport.

For 160 synthetic hybrid-width author and owner fields, JSON took
656,961 bytes. A binary key table and references took 2,215, 8,371 and
328,484 bytes for one, four and 160 distinct keys. At four keys, mean
encode through reconstruction of all owned tokens took 92 µs against
811 µs over 100 pages. The test checks every recovered token. These are
columns alone. No protocol change or encoding inference follows from
the experiment. Test a negotiated binary operation before migration.

Two hybrid CLI issues per format with local API redemption confirmed
membership in 153–185 ms for full invitations and 143–159 ms for compact.
Length fell from 8,433 to 228 characters. Prefer compact when both ends
support online resolution. This sample does not establish a latency win
or justify changing the meaning of existing operations.

## Other baselines

```sh
cargo test --release --locked -p airc-gui --no-default-features --lib profile_composer_input -- --ignored --nocapture
cargo test --release --locked -p airc-cli --test cli benchmark_local_history -- --ignored --nocapture
cargo test --release --locked -p airc-cli --test mcp benchmark_client_requests -- --ignored --nocapture
cargo test --release --locked -p airc-node --lib benchmark_ancestry_layout -- --ignored --nocapture
AIRC_ACL_OPERATIONS=10000 cargo test --release --locked -p airc-node --test sim benchmark_membership_history -- --ignored --nocapture
AIRC_ACL_OPERATIONS=10000 AIRC_ACL_HYBRID=1 cargo test --release --locked -p airc-node --test sim benchmark_membership_history -- --ignored --nocapture
```

- Composer with a 4 KiB draft and 512 permuted names through CPU
  tessellation, 30 warm-ups then 100 frames per case. Across four runs
  each in ABBA then BAAB order, mention p50 fell from 1,146–1,180 µs to
  638–687 µs by folding each name once and sorting borrowed names.
  Typing and paste p50 stayed near 500 and 640 µs. Native presentation
  and preview upload remain unmeasured.
- Single classic channel, 30 searches per query, limit ten. At 80 and
  800 entries, p50 in µs was 87 and 1,495 for absent, 86 and 1,423 for
  rare Unicode, 115 and 3,212 for frequent Unicode. Empty start to status
  took 44 ms, stop 43 ms, restart through a checked read 71 ms.
- Listing the same 16 channels 30 times took 271/693 µs p50/p95 over
  the API, 409/1,191 µs with persistent MCP and 12,698/18,701 µs with
  the CLI. Initialisation took 9 ms and MCP tool listing 5 ms (68,370 bytes).
- At 10,000 signed ACL operations (seed 17), a single classic and hybrid
  replay took 9.65 and 35.66 seconds. Checkpoint restore took 172 and
  427 ms before the first query. Separately, with synthetic IDs, the sum
  of Roaring's reported container byte statistics grew from 60,024 for a
  chain to 252,608,560 for two interleaved branches and 49,950,200 for
  eight, identical for both suites. These library estimates include
  capacity and do not measure resident memory. Signed branching replay
  needs a separate measurement.
- Set `AIRC_WEB_PROFILE=1` when running the [browser smoke test](browser.md).
  Headless Chrome with software WebGL, 30 refreshes after three warm-ups,
  gave p50/p95 of 0.2/0.3 ms for the WebSocket handler, 16.9/20.9 ms
  through the next canvas draw and 49.1/53.3 ms through the following
  animation callback. JS heap snapshots were 3.37 and 4.85 MB. After eight
  writes during simulated hiding, reconnect through a frame following the
  last row took 103 ms. This does not measure physical display latency,
  actual background suspension, Wasm memory or steady-state retention.

Open work includes sub-channel search under contention, native refresh and
activity inspection, coordination, relay and loss, long-running compaction
and mailbox pressure, forge fixtures and concurrent subscriptions.
