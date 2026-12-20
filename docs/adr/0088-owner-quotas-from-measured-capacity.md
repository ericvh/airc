# ADR 0088: Derive owner quotas from measured capacity, and stop them throttling catch-up

## Status

Proposed on 2026-12-13. Step 2 is implemented, with step 1 of
[ADR 0089](0089-carry-text-not-overhead.md). The measurements below
were taken with a build that differs from the working tree only by a
switch that turns the quota off; step 1 commits the harnesses that took
them. Follows [ADR 0086](0086-paced-catch-up.md#results), whose release
measurement found that the quota, not the sync schedule, bounds catch-up.

## Context

### What the quota is

A node meters, per owner and channel, the envelopes it stores from peers
([`Quota`](../../crates/node/src/node/quota.rs),
[protocol.md](../protocol.md#quotas-node)). Each pair has a token bucket
of entries and one of bytes:

| Field | Default |
|---|---:|
| `burst_entries` | 4,096 |
| `entries_per_second` | 32 |
| `burst_bytes` | 16 MiB |
| `bytes_per_second` | 128 KiB |

An envelope that does not fit is dropped silently and offered again by a
later sync round. The daemon and the mailbox use the defaults; no setting,
command or API changes them. `Node::throttled` counts refusals, and
nothing reports the count.

### Where the numbers came from

The quota and these defaults arrived together in `06633a09` ("Harden the
protocol, node, transport, and daemon (phase 1)", 2026-12-06). Neither the
commit, its review `87dd337b`, nor any document gives a reason for the
values or a measurement behind them; the review changed when the bucket
is charged, not its values. [ADR 0002](0002-multi-owner-agent-guardrails.md)
names a per-owner quota as a guardrail without values. No benchmark has
measured ingest with the quota off in a daemon; `benchmark_delivery_and_catch_up`
turns the joiner's quota off in the simulator
([ADR 0031](0031-hybrid-post-quantum-cryptography.md)).

### What else bounds a node's work

[ADR 0038](0038-bound-node-wide-ingress-and-verification-work.md) and the
transport already bound what one peer endpoint costs, whoever authored
what it sends:

- 1 MiB/s read per connection after 8 MiB, and 16 MiB/s per node after
  32 MiB.
- 500 ms of node processing per second per endpoint after 4 s, measured
  per datagram, verification included.
- One datagram is processed at a time: node processing is serialized.

The owner quota is the only bound that follows an author's owner across
endpoints. It does not bound storage: every entry it refuses is offered
again and stored later, so replicas converge on the same history.

### How the quota acts on catch-up

- **It throttles history the receiver asked for.** A member returning to
  a backlog stores at most 4,096 entries of one owner in one channel at
  once, then 32 per second. Release daemons over loopback took 344 s to
  catch up 15,000 messages of one owner; (15,000 − 4,096) / 32 is 341 s
  ([ADR 0086](0086-paced-catch-up.md#results)).
- **It is checked after signature verification.**
  [`on_envelope`](../../crates/node/src/node/ingest.rs) verifies an
  envelope before it asks the bucket, so a refused envelope costs a full
  verification: 38 µs classic, 814 µs hybrid
  ([crypto.md](../crypto.md#hybrid-suite)). In the catch-up benchmark at
  unlimited bandwidth, 10,177 of the 19,265 envelopes a member received in
  30 s were verified and refused.
- **Refusals cost the sender too.** The source sends refused entries, and
  under ADR 0086 sends them again after two summaries.
- **The per-owner split hides it until one owner is prolific.** An absence
  during which 100 members each wrote 480 messages stays within every
  owner's burst. An agent's owner writing 15,000 does not.

## Evidence

Release build at `64e37341` with the ADR 0086 working tree, Apple M1 Pro
(8 cores, 16 GB), macOS 27.2.1. Two daemons on loopback; one member,
away, returns to a backlog its peer wrote in one channel: 130-character
messages from one owner. CPU time from `ps`, resident and peak memory
sampled every 100 ms, live heap from `heap`, footprint from `footprint`,
bytes from the `lo0` counters, state growth from `du`. One run per row;
the machine had a load average of 4 to 9 from other work.

| Suite, quota | Backlog | Catch-up | Entries/s | Receiver CPU per entry | Source CPU per entry | Bytes per entry on loopback | State per entry |
|---|---:|---:|---:|---:|---:|---:|---:|
| Classic, default | 15,000 | 343.8 s | 44 | | | | |
| Classic, off | 15,000 | 6.6 s | 2,274 | 203 µs | 253 µs | 826 | 0.9 KB |
| Hybrid, off | 15,000 | 75.1 s | 200 | 1,638 µs | 139 µs | 6,403 | 6.9 KB |
| Classic, off | 5,000 | 3.0 s | 1,671 | 220 µs | 300 µs | 1,206 | 1.0 KB |
| Hybrid, off | 5,000 | 24.1 s | 208 | 1,472 µs | 138 µs | 6,378 | 6.4 KB |

Catch-up times include about 2.5 s of daemon start-up and 0.5 s of
polling. To detect completion, these runs read every message through the
local API every 0.5 s; that costs the receiver about 6% of its CPU and
inflates its memory, so memory is reported from separate runs below. Hybrid catch-up ran at about 1.2 MiB/s, the per-connection read
limit with its burst, at about a third of a core. With the default quota
a hybrid backlog is bound by bytes: 128 KiB/s at 6.4 KB per entry is 20
entries per second after a 16 MiB burst of about 2,600 entries, so 15,000
hybrid messages of one owner would take about 600 s.

Memory, 5,000 entries held, from runs that detect completion with the
channel's unread count instead of reading messages; footprint and its
regions from `vmmap`:

| Suite | Live heap per entry held | Footprint, source (peak) | Footprint, receiver after catch-up | Freed large blocks held by the receiver |
|---|---:|---:|---:|---:|
| Classic | 4.3 KiB | 42 MB (42 MB) | 37 MB | 1.3 MB |
| Hybrid | 12.5 KiB | 127 MB (284 MB) | 251 MB | 171 MB |

The node holds every entry's signed envelope in memory, so memory grows
with history held. After a hybrid catch-up the receiver's footprint is
four times its live heap: the allocator keeps freed large blocks, among
them the buffers of each checkpoint's state encoding and compression. The
source held 1,086 MB resident after writing 15,000 hybrid entries.

Summary pages, `Wire::Sync` with one summary of N authors, measured from
the encoding:

| Suite | Bytes per author | Full page, 128 authors |
|---|---:|---:|
| Classic | 72 | 9.3 KB |
| Hybrid | 2,090 | 268 KB |

## A model for 10, 100 and 1,000 members

Per daemon, from the coefficients above. Assumptions: one channel; every
member writes at the stated rate; messages as in the measurements; a
full mesh, so each daemon has M − 1 connected peers and receives each new
entry once from each of them (a node forwards each entry it stores to every
connected peer except its source, [`push`](../../crates/node/src/node/sync.rs));
each peer gets at most four summary pages of 128 authors every 6 s when
quiet or 2 s when active; all history held stays in memory. A full mesh of
1,000 is not reachable today: a node keeps at most 256 connections that it
did not open or name. The cost of a duplicate copy, skipped before
verification, is not measured.

At one entry per minute per member:

| Members | Suite | Stored/s | CPU, cores | Entries in and out | Summaries out, quiet / active | Heap growth per day | Disk per day |
|---:|---|---:|---:|---:|---:|---:|---:|
| 10 | Classic | 0.2 | <0.001 | 1.2 KB/s | 1.1 / 3.2 KB/s | 63 MB | 13 MB |
| 10 | Hybrid | 0.2 | <0.001 | 9.6 KB/s | 31 / 94 KB/s | 184 MB | 99 MB |
| 100 | Classic | 1.7 | <0.001 | 136 KB/s | 119 / 356 KB/s | 634 MB | 130 MB |
| 100 | Hybrid | 1.7 | 0.003 | 1.1 MB/s | 3.4 / 10.3 MB/s | 1.8 GB | 994 MB |
| 1,000 | Classic | 16.7 | 0.003 | 13.8 MB/s | 6.1 / 18.4 MB/s | 6.3 GB | 1.3 GB |
| 1,000 | Hybrid | 16.7 | 0.027 | 107 MB/s | 178 / 535 MB/s | 18.4 GB | 9.9 GB |

At one entry per second per member:

| Members | Suite | Stored/s | CPU, cores | Entries in and out | Heap growth per day | Disk per day |
|---:|---|---:|---:|---:|---:|---:|
| 10 | Classic | 10 | 0.002 | 74 KB/s | 3.8 GB | 778 MB |
| 10 | Hybrid | 10 | 0.016 | 576 KB/s | 11 GB | 6.0 GB |
| 100 | Classic | 100 | 0.020 | 8.2 MB/s | 38 GB | 7.8 GB |
| 100 | Hybrid | 100 | 0.16 | 63 MB/s | 111 GB | 60 GB |
| 1,000 | Classic | 1,000 | 0.20 | 825 MB/s | 380 GB | 78 GB |
| 1,000 | Hybrid | 1,000 | 1.6 | 6.4 GB/s | 1.1 TB | 596 GB |

Ceilings that apply whatever the quota, taking the receiver's whole CPU per
entry as node time, so that the first and third are lower bounds: node
processing, serialized, stores at least about 4,900 classic or 610 hybrid
entries per second; one connection carries about 1,270 classic or 164
hybrid entries per second; one endpoint's work allowance covers at least
about 2,460 classic or 305 hybrid entries per second; the node reads at
most 16 MiB/s.

What the model shows:

- Storing entries costs little CPU at these rates. Memory, forwarding and
  summaries grow first: heap with history held, entries in and out with
  members times rate times connected peers, summaries with connected peers
  times authors times key size.
- Hybrid keys dominate summaries: 2 KB per author per page.
- The quota bounds none of these. 32 entries per second per owner lets
  one owner add 2.8 million entries a day; it slows the rate at which they
  arrive.

## Decision

The owner quota has one purpose: no single owner takes more than a set
share of a node's ingest capacity or of the forwarding that stored entries
cause. It is not a storage bound and not a defence of CPU or bandwidth per
endpoint, which ADR 0038 provides. Defaults follow from measured capacity
by a recorded formula, and every value can be set.

### Step 1: measure and report

- Commit the harnesses behind [Evidence](#evidence): a daemon benchmark of
  one member's catch-up with the quota on and off, classic and hybrid,
  reporting time, CPU, peak and live memory, bytes and state growth; a
  benchmark of summary bytes per author; a node simulator benchmark of M
  members with K connected peers each, reporting copies received per
  entry and summary bytes per round, run at M = 10 and 50 to check the
  model.
- Report refusals: per channel and owner in the daemon's inspection, and
  in the `airc_node=debug` log, which already counts envelopes refused
  over quota per received batch.

### Step 2: check the quota before verification

Look up the author's owner from the peeked header and ask the bucket
before the signature check; charge it only once the entry is stored, as
now. A refused envelope then costs a decode and a lookup instead of a
verification. Entries of non-members stay unmetered and are refused or
held back as now.

### Step 3: make the quota a setting

The daemon and the mailbox read the quota from their settings, per suite:
the four values, or `off`. The settings file gains a version with an
upgrade step from the current one ([ADR 0017](0017-versioned-upgrades.md)).
`daemon status` shows the values in force and the refusals counted.

### Step 4: derive the defaults

For each suite, from the benchmarks of step 1 on the reference machine:

- `entries_per_second` = a share S of the node's measured ingest ceiling
  for the suite. With S = 1/10, classic is about 490 and hybrid about 60.
- `bytes_per_second` = the same share of the node-wide read rate: 1.6 MiB/s.
- `burst_entries` and `burst_bytes` = what the sustained rate admits in
  B seconds. With B = 60, classic is about 29,000 entries and hybrid about
  3,600.

S and B are the values to agree on. S = 1/10 means ten owners writing at
their limit at once saturate the node; B = 60 means one owner's backlog of
up to a minute of its sustained rate arrives at link speed. Under these
values the 15,000-message classic backlog of [Evidence](#evidence) fits
one burst. A hybrid one of the same size takes its first 3,600 entries at
the per-connection limit and the rest at 60 per second: about 210 s,
against 75 s with no quota and about 600 s with today's defaults. The formula and the measured inputs are recorded
with the defaults, and the defaults are re-derived when a benchmark of
step 1 moves by more than 20%.

### Alternatives

- **Exempt entries that answer the node's own summaries.** The node asks
  for everything it lacks, a flooding owner's entries included, so the
  exemption removes the quota from every path but live pushes, which a
  flooder need not use.
- **Exempt entries older than the node's last connection.** Timestamps are
  written by the author and not trusted.
- **Remove the quota.** ADR 0038 bounds each endpoint, but an owner with
  many endpoints, or entries relayed by honest members, would take any
  share of ingest and forwarding.
- **Keep the values and raise only the burst.** The sustained rate would
  remain unexplained.

### Invariants

- A quota delays entries and never decides validity; replicas converge.
- Only a stored entry uses allowance. A refused or held-back entry uses
  none.
- Read access is unaffected: the quota decides when an entry is stored,
  never who may read it.

## Consequences

- Catch-up of one owner's history runs at the link, verification or
  endpoint-allowance limit, whichever binds first, up to the burst.
- A refused envelope no longer costs a signature verification.
- Operators can set or remove the quota per suite; defaults carry their
  derivation.
- The model's largest costs, memory per held entry, full-mesh forwarding
  and hybrid summary size, are outside this decision. At 100 members and
  above they need decisions of their own, informed by the step 1
  simulator benchmark.
- Review the defaults when the reference machine, the suites' costs or the
  ingest path change.

## Verification

Recorded: the measurements under [Evidence](#evidence), and the model
under [A model for 10, 100 and 1,000 members](#a-model-for-10-100-and-1000-members),
whose inputs are those measurements.

Required before acceptance:

- The step 1 benchmarks committed and re-run, three alternating runs each,
  on an otherwise idle machine.
- The simulator benchmark at M = 10 and 50 agreeing with the model's
  copies per entry and summary bytes within 20%.
- A node scenario: an owner over its sustained rate is refused before
  verification, and its entries are stored once the bucket refills.
- A daemon scenario: the quota set off, and set to custom values, takes
  effect after restart; status shows the values and refusals.
- Catch-up of 15,000 classic and hybrid messages of one owner with the
  derived defaults: time, CPU and peak memory recorded.
