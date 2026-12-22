# ADR 0084: Profile complete AiRC workflows before optimising individual stages

## Status

Proposed on 2026-12-12. The component measurements below exist. The
short-contact catch-up workload runs in the node simulator, and the
[bounded recent share](#catch-up-results) of a sync response is
implemented. The release-daemon measurement over a controlled link,
batching by encoded size, and the end-to-end attachment benchmark are
pending. The order applies to performance work only.

## Context

[Sharing transport buffers](../rust-development.md#shared-transport-buffers)
reduced the median instruction count for encoding four hybrid sync frames
from 36,387 to 11,135. Delivery of a 5,514-byte frame varied from 3.5%
fewer instructions to 4.6% more across paired runs. The benchmark excludes
signing, verification, journal I/O and fan-out. It cannot establish how
much CPU a participant saves sending a file.

Other measurements cover [journal replay](../rust-development.md#journal-replay-and-writes),
[idle daemons](../daemon.md#idle-measurements), [local reads](../daemon.md#request-latency)
and [native scrolling with four authors](../gui-development.md#native-scroll-profile-with-author-changes).
The [image preview profile](../gui-development.md#image-preview-profile)
covers decoding and pixel preparation on the CPU. Fetching the file,
uploading the texture and presenting the frame fall outside that timing.

The [SQLite index audit](../rust-development.md#journal-indexes-and-row-layout)
found that keyed journal operations already use primary keys. A covering
index and a `WITHOUT ROWID` table each saved about 6% of the instructions
to read 2,559 checkpoint rows. Read cycle ranges overlapped. Inserting
256 rows took 3.6–4.6 times as many cycles with those layouts. Use the
current schema as the baseline for long sessions and startup. Compare
durable writes, WAL growth and recovery together when revisiting it.

## Decision

Use a completed participant operation as the unit of performance work.
The benchmark driver measures elapsed time through the observable result.
Each participating process accounts for its own work.
Use focused benchmarks to explain a cost observed in that workflow. Repeat
the complete operation to decide whether to keep a change.

### First workload — catch up during a 30-second connection

Measure how much of a recent conversation a returning participant can read
during a brief connection. The current [sync response](../protocol.md#sync)
prioritises conflicting heads. When more than 256 positions are missing,
[selection starts at the beginning of the log](../../crates/node/src/channel/replication.rs),
where older history and attachment pieces can fill the response.

1. Seed a hybrid channel with a returning member, more than 256 eligible
   missing envelopes in a requested page, older history and attachment
   pieces, a missed key rotation, and a recent conversation under the new
   epoch. Record the recent message IDs in the fixture. Start the clock
   when the route becomes available and cut it after 30 seconds. Run with
   a member as the source and with an authorised keyless mailbox as the
   only reachable source. Give the fixture link a reproducible byte rate
   that prevents the full backlog from fitting in the window.
2. Record time to the first readable recent message and the count of
   fixture messages readable through the recipient's local API at cutoff.
   Count attempts with zero readable messages and measure bytes transferred
   during the window. On a later reconnect, verify that the backlog converges
   and the recipient can retrieve and verify attachments. Compare the
   baseline and candidate with the same fixture, route, and budget.
3. After measuring the baseline, test a bounded share of the response for
   recent entries and the dependencies needed to read them. Preserve fork
   evidence priority and send the required membership, key, and author-log
   records ahead of dependent entries. Give eligible older history and
   attachment pieces a share of successive responses so repeated reconnects
   continue to make progress.

Start with existing sync frames and envelope metadata. A keyless mailbox
can use encoded size as a scheduling hint while carrying the same encrypted
envelopes. Preserve membership, subscription, history, retention, and
retraction rules when choosing entries. Leave
[rarest-first scheduling](../adr-review.md#bittorrent-techniques-applicable-to-these-findings)
for a follow-up after measuring this workload.

#### Catch-up results

`benchmark_catch_up_in_a_short_connection` in the
[node simulator](../../crates/node/tests/sim/catch_up.rs) seeds a hybrid
channel with four members and an authorised keyless mailbox. Bob holds
the start of the conversation, then misses 1,200 messages, four 1 MiB
attachments in 32 KiB pieces, the removal of Dave, which starts a new
epoch, and 120 messages under that epoch. Bob then reaches one source
over a link of 131,072 bytes per second in each direction with 40 ms
one-way latency. Each side starts a sync round on connection and every
two seconds after it. Datagrams still queued at 30 seconds are lost.
Node processing takes no simulated time, and the run is deterministic.

```sh
cargo test --release --locked -p airc-node --test sim \
  catch_up::benchmark_catch_up_in_a_short_connection -- --exact --ignored --nocapture
```

At revision `4fe8783c2b0c` with Rust 1.100.1 on an Apple M1 Pro, both
sources gave the same result.

| Response order | First recent message readable | Recent messages readable at 30 s | Envelopes delivered | Of those, new | Bytes delivered to Bob |
|---|---:|---:|---:|---:|---:|
| Arrival order from the start of the log | never | 0 of 120 | 648 | 256 | 3.91 MB |
| Membership and keys, then 128 newest, then from the start | 0.61 s | 120 of 120 | 560 | 256 | 3.93 MB |

After the window, Bob reconnected without a byte limit and converged in
four rounds from Alice in both orders. From the mailbox it took four
rounds with the old order and five with the new one. Bob retrieved and
verified all four attachments in every case.

The new order is kept. It applies only when a page lacks more than one
response of 256 entries. Fork evidence still goes first, and the walk
from the start fills the rest of each response, so repeated connections
advance both ends of the backlog. The
[catch-up scenario](../../crates/node/tests/features/sim/sync/catch-up.feature)
fails with the old order.

Cost, from eight alternating release runs of the delivery and catch-up
benchmark with 8,000 messages under a load average near 18: the run
retired 16.84 G instructions with the old order and 17.31 G with the new
one, a 2.8% increase with under 0.1% spread within each variant. The
late member's unrestricted catch-up took 19 rounds instead of 17, and
its time per message rose from 69–72 µs to 79–82 µs, excluding one
baseline run at 90.5 µs. The extra rounds are unexplained.

Each two-second round re-sends the response that is still in transit.
At this rate the first 256 entries take longer than the window to
drain. 60% of the envelopes delivered under the old order, and 54% under
the new one, repeated entries already sent. Repeats queued behind them
accounted for about 500 datagrams lost at the cutoff. The repeats come
from the sync schedule: timer rounds and counter-summaries answer the
same page again while its response is in transit, and the daemon queues
every send at once in one unbounded queue.
[ADR 0086](0086-paced-catch-up.md) proposes answering each summary once
and queuing sends per peer. It is the next experiment for this workload.

Release daemons through the local API, with ADR 0086 steps 1 to 3 in
place: [`scripts/field/catchup.py`](../../scripts/field/catchup.py) ran
the workload with the 0.5.1 release image (tag `v0.5.1`) on a two-core
x86-64 Debian host in the
[three-NAT topology](../network-test.md#three-nats-on-one-linux-host),
where every packet crosses the topology's iroh relay. Bob holds 8
messages, then misses 1,325 entries and 128 attachment pieces: 1,200
messages, four 1 MiB attachments, the removal of Dave, which starts a new
epoch, and 120 messages under it. The mailbox journal holds 6.49 MB. Bob's
router shapes each direction to 131,072 bytes per second with 40 ms
delay and a 64-packet `netem` queue. The window opens when Bob's
`peer list` first reports the source connected, 5.0–5.2 s after the
daemon starts, and closes 30 s later. Medians of three alternating runs
per source, range in brackets, 1-minute load 1.04–1.48:

| Source | First recent message readable | Recent messages readable at 30 s | Runs with none | Bytes to Bob in the window | Unlimited reconnect to all entries |
|---|---:|---:|---:|---:|---:|
| Alice, a member | 10.92 s (10.61–11.14) | 7 of 120 in every run | 0 of 3 | 3.09 MB (3.07–3.20) | 8.1 s (8.0–10.0) |
| Restarted mailbox | 11.65 s (11.14–12.18) | 7 of 120 in every run | 0 of 3 | 3.51 MB (3.08–3.81) | 8.3 s (7.9–10.1) |

Bob retrieved and verified all four attachments after every reconnect.
The simulator read 120 of 120 under the same budget. In one further run
per source with `AIRC_LOG=airc_node=debug`, Bob's node completed one
datagram of 8 envelopes in the window, 9.7 s (Alice) and 11.7 s
(mailbox) after the source's first response, and no other. Each source
put all 1,453 entries in transit within 0.1 s of that response. Bob's
next summary covering them, 3.1 s and 3.8 s later, marked all 1,453
lost, and the source queued the backlog again. Each datagram is a QUIC
stream, and a send ends when QUIC accepts the bytes
([`send_frame`](../../crates/net/src/iroh.rs)), so the 64 KiB per-peer
bound does not bound bytes on the link. Up to 16 streams are open at
once, and iroh schedules streams of equal priority round robin. The
probable effect is that both copies share the link and datagrams finish
late and together, where the simulator delivers each datagram whole in
send order. Stream tracing confirmed this, except that up to 84 streams,
not 16, were open at once; the
[proposed amendment of ADR 0086](0086-paced-catch-up.md#proposed-amendment-a-send-ends-when-the-receiver-acknowledges-it)
records the trace and the runs with sends that end on acknowledgement. Single
supplementary runs from Alice: at 262,144 bytes per second the first
recent message was readable at 4.96 s and all 120 by the cutoff, with
121 of 1,325 entries held; at 524,288 bytes per second the first was
readable at 2.42 s, every entry arrived within the window, and Bob
received 3,154 envelopes for 1,453 stored, 54% repeats, after two loss
declarations.

These runs have no baseline build, so they do not compare response
orders or ADR 0086 against earlier behaviour. All peers share two cores
with the relay and Bob's poller, which reads Bob's history every 0.2 s,
so first-readable times have about 0.3 s resolution. The relay runs in
`--dev` mode over plain HTTP. No direct path, real wide-area route,
repeated short connections or conflicting heads were exercised, and the
queue length and delay are one choice. Restored state directories make
each daemon log that its journal may be an older copy; no source writes
during the window.

#### Batch by encoded size and priority

[Sync already packs](../../crates/node/src/node/sync.rs) up to eight signed
envelopes into a datagram, within a 2 MiB limit and with one peer proof
requirement per batch. Each [iroh datagram](../../crates/net/src/iroh.rs)
uses a QUIC stream. The receiver reads each stream in full before taking
the next on that connection, so bulk already submitted can delay a newly
ready priority batch.

- Compare the current batching with priority ordering alone, then try
  priority ordering with soft targets of 64 and 128 KiB per data batch.
  Count encoded bytes including signatures and framing. Batch entries
  at the same priority and proof requirement, and dispatch a ready
  priority batch without waiting for it to fill. Send a valid envelope
  above the soft target by itself within the existing hard limits.
- Bound the bulk bytes offered per peer before the sender can reconsider
  priority. At each boundary, give ready fork evidence, dependencies, and
  recent entries their turn while reserving progress for bulk. Keep the
  peer proof and send revocation checks on each batch. On reconnect, use
  the peer's next summary to select what remains missing.
- Measure readable messages at cutoff, encoded bytes, datagram and stream
  counts, p99 local request latency during catch-up, and time to drain
  the backlog. Inject a new message once bulk transfer has started to
  measure whether it gets through before cutoff. Use the results to set
  the byte targets.

### Second workload — send and retrieve an attachment

The [client](../../crates/api/src/attachment.rs) expands a 4 MiB file into
8 MiB of hexadecimal text. The [request writer](../../crates/api/src/client.rs)
then builds a JSON value and serialises it into a line buffer. The
[daemon](../../crates/daemon/src/server/attachments.rs) decodes it and the
[node](../../crates/node/src/node/attachments.rs) copies each of
[128 pieces of 32 KiB](../../crates/proto/src/limits.rs) into an encrypted
stream entry. [Retrieval](../daemon.md#attachments) crosses the local API
as hexadecimal again. These sizes describe representations. Peak live
memory, bytes sent between peers and the cost of each copy need measurement.
The known expansion and bounded input make the copy costs reproducible.

For the first copy reduction experiment, use peak combined physical
footprint during a 4 MiB transfer as the primary metric. Track elapsed time
to verified bytes, sender and receiver CPU time, and small-message latency
to detect work shifted elsewhere. Keep the driver’s reference data and
sampling overhead constant across runs.

1. Start two release daemons with separate temporary state directories and
   an established direct connection on loopback. Use seeded files of 1 KiB,
   32 KiB, 32 KiB plus one byte, 1 MiB and 4 MiB. Run classic and hybrid
   channels separately. Use a fresh retry key for each new upload.
2. Have one driver operate both clients on a single monotonic clock. Start
   before the sender reads the file. Record the `message_attach` reply,
   the recipient's first observation of the message and the completion of
   `attachment_get` after decoding. Compare the result byte for byte with
   the input. Record the observation method and its polling interval.
   Count failed attempts and timeouts separately.
3. Attribute CPU time, allocations and copied bytes to local encoding,
   request parsing, piece creation and signing, journal writes, sync,
   verification, reassembly and client decoding. Measure peak footprint
   per process and retained footprint after queues drain. Sum the driver
   and daemon footprints at each sample and take the maximum of those sums.
   Report the sampling interval and any shared pages counted twice.
4. Repeat with multiple recipients, an interrupted transfer and an offline
   recipient catching up through a mailbox. Report time to the first and
   last verified recipient, useful bytes per second and retries. Measure
   p99 delivery time for small text messages sent alongside the transfer
   against a text-only run at the same offered rate.

Preserve [ADR 0013](0013-encrypted-attachments.md). Keep pieces in the
message's stream and key epoch, hidden from conversation cursors. Verify
piece IDs, length and digest before returning bytes. Preserve retry
semantics, journal durability before transmission, bounded queues and
keyless mailbox operation.

### Representation and copying experiments

First eliminate repeated data. Within a process, borrow existing bytes
or transfer ownership. Share immutable storage when consumers need
overlapping lifetimes. Across a binary boundary, send the bytes directly
with bounded framing. Where text is required, prefer canonical unpadded
Base64url for new opaque values. Preserve existing hex contracts for
clients and scripts that use them.

Compare the following payloads in each direction for the same 4 MiB file.
The counts exclude framing, metadata and any intermediate allocations.

| Local API experiment | Payload bytes | Cost to isolate |
|---|---:|---|
| Current hex in JSON | 8,388,608 | Baseline including the intermediate JSON value |
| Hex written directly into the request buffer | 8,388,608 | Removing the intermediate value while preserving the current format |
| Unpadded Base64url in JSON | 5,592,406 | Text conversion and parsing with the same direct writer |
| Length-delimited binary body | 4,194,304 | Removing text conversion and separating metadata from the body |

For the binary case, compare owned per-piece buffers with slices of a
single bounded input. Count copies through encryption and verified
retrieval. A zero-copy claim must name the boundary and demonstrate
buffer reuse there. Raw bytes still cross the local socket or pipe.
Keep [canonical protocol bytes](../../crates/proto/src/encoding.rs)
unchanged. Reject oversized bodies before allocating, and test truncated
input, cancellation, backpressure and slow readers.

For [message pages](../../crates/daemon/src/server/presentation.rs), measure
the benefit of sending each distinct key once per response. An 80-message
page with [hybrid](../crypto.md#hybrid-suite) authors and owners carries
160 key fields. At 2,049 bytes per key, the key material alone takes
655,680 hex characters or 437,120 Base64url characters. With four distinct
keys, a page table needs 8,196 raw key bytes plus suite tags and references.
Compare one author, four alternating authors and distinct delegated
authors. Check that the client recovers every author and owner exactly.
Include the cost of client reconstruction.

Keep the experiments separate from a rollout. A new [local API](../daemon.md#local-api)
representation needs explicit capability negotiation or a versioned
operation under [ADR 0017](0017-versioned-upgrades.md). Test old and new
clients in both directions. Never infer an encoding from the alphabet.
Check avatars, history archives and migration evidence for the same costs.

### Compact sharing defaults

[Compact invitations, contacts and fingerprints](../../crates/api/src/text/compact.rs)
already use unpadded Base64url. [ADR 0069](0069-compact-post-quantum-key-sharing.md)
also removes full keys from the shared text by resolving them online.
The [desktop](../../crates/gui/src/channel_window/forms.rs) selects compact
invitations for hybrid groups. The [CLI](../../crates/cli/src/commands/channels.rs)
requires `--compact` and [MCP](../../crates/mcp/src/catalog.rs) exposes
separate tools. [New CLI identities](../../crates/cli/src/args.rs) default
to classic, which cannot issue a compact invitation today.

Evaluate compact issuance as the preferred path for eligible hybrid groups
across clients. Measure token length, issuance and redemption together.
Check expiry, use limits, route hints and older recipients. Keep explicit
full export for compatibility and full contacts for offline use. Preserve
the existing behaviour of named operations and avoid automatic reissue
after an unsuccessful exchange. Extending compact sharing to other suites
requires a protocol decision.

### Subsequent workloads in priority order

| Order | Workload | Comparison and result to record |
|---|---|---|
| 3 | [Desktop refresh](../../crates/gui/src/daemon.rs) | Compare idle, one visible change and bursts across many channels and authors. Count API calls, bytes and unchanged views rebuilt per change. Measure wakeups while minimised and time to the presented frame while visible. Repeat with [activity inspection](0083-daemon-activity-observability.md) closed, live and replaying a full capture. |
| 3 | Composer and image display | Time typing, pasting and mention completion in long drafts through presentation. Separate verified image retrieval, texture upload and first visible preview. Compare cold and warm caches. |
| 4 | [Search](../../crates/daemon/src/server/search.rs) and history | Vary history depth and sub-channel count. Compare absent, rare and frequent Unicode matches at a fixed result limit. Count entries scanned, lock time and concurrent read latency. Check ordering, omissions, ignored and retracted content, and participant scope. |
| 5 | Message submission and fan-out | Trace submission through durable local write, peer read and desktop presentation. Separate lock wait from hold time. Compare direct and [relayed routes](../network-test.md), loss and reconnects under load. Measure receive and tick delays during compaction. |
| 5 | [Coordination](../coordination.md) and membership | Measure contended leases, votes and queue progress. At 10,000 ACL operations compare sequential and branching histories for classic and hybrid channels. Isolate ancestry memory and replay time as required by the [library review](../roadmap.md#library-and-performance-review). |
| 6 | [Mailbox](../mailbox.md#storage-ceiling), [journal](../rust-development.md#journal-indexes-and-row-layout) and long sessions | Sustain forwarding and catch-up near the storage ceiling. Cycle disconnects, subscriptions and transfers. Track oldest queued work, database and WAL growth across compactions, post-quantum storage, retained memory, idle CPU, wakeups and energy after each drain. |
| 7 | Startup and shutdown | Compare fresh and populated state with cold and warm caches. Separate key loading, replay, discovery and subscription from time to first interaction. Exclude human prompt time. Time durable shutdown and verify restart. |
| 7 | CLI, [MCP](../mcp.md) and [forge](../forge.md) | Compare equivalent direct API calls, CLI invocations and persistent MCP sessions with concurrent subscriptions. Account for process startup, schema and JSON work. Use a local fixture for forge polling and preview cache hits and misses. |
| 7 | [Browser](../browser.md) | Measure WebSocket receipt through Wasm processing and paint, memory after repeated refreshes, and catch-up after a background tab resumes. |

## Consequences

Cross-process measurements take longer and introduce scheduling noise.
Keep the focused [benchmarks](../rust-development.md#benchmarks) for quick
comparisons. A reduction in copies can keep a large backing buffer alive
behind a slow recipient. Include that case before extending buffer sharing.
Reorder the work if a representative trace identifies a larger cost or a
regression. The relative costs of these workflows remain unknown.

## Verification

Use the [node simulator](../../crates/node/tests/sim.rs) to exercise the
scheduling policy across repeated partitions, including a missed key
rotation and conflicting heads. The
[catch-up results](#catch-up-results) cover one partition with a missed
key rotation. Repeated short connections, conflicting heads and
mixed-version peers remain to be exercised. Check that old history still advances
and that both mixed-version directions converge. Measure the 30-second
workload with release daemons through the local API over a controlled
link. Repeat on an iroh relay and through a restarted mailbox. Record
connection setup as part of the elapsed time and note when it consumes
most of the window.

Existing checks cover retry and restart, MCP retrieval and checkpoint
preservation. Run them alongside any attachment change.

```sh
cargo test --locked -p airc-cli --test cli a_multichunk_attachment_survives_sync_and_restart
cargo test --locked -p airc-cli --test mcp tools_write_and_read_a_verified_attachment
cargo test --locked -p airc-node --test sim a_checkpoint_preserves_attachments_without_exposing_the_plaintext_digest
```

Add the attachment workload as an ignored release benchmark alongside the
[CLI process tests](../../crates/cli/tests/cli/attachments.rs). Check that
an input one byte over the limit fails, retries preserve the message ID,
missing pieces yield no partial file and restart preserves verified bytes.
Reject comparisons that lose messages, skip verification or leave work
queued at the end of a run.

Follow the [profiling procedure](../rust-development.md#performance-on-critical-paths).
Record the revision, toolchain, release profile and LTO settings, features,
host, seed, route, load, sample counts and drain interval. Alternate baseline
and candidate runs in ABBA and BAAB order. Report variation, latency
percentiles, CPU time and available instruction and cycle counts per
completed operation. Inspect the linked release assembly for hot CPU paths.
Check measurement overhead with tracing disabled.

Publish the command, results and limitations in the owning reference.
Claim an improvement only when the primary metric improves beyond run
variation. Report any cost in tail latency, footprint, idle time or binary
size. Record inconclusive results before selecting the next experiment.
