# ADR 0089: Carry text, not overhead: a route to cut sync memory, bytes and the hybrid gap

## Status

Proposed on 2026-12-13. Nothing is implemented. This ADR orders the work
and sets the measurements that gate each step; steps 4 to 7 change formats
and each needs a design of its own before it starts.

> "So 606 MB of footprint went to exchanging 32 MB that carried 0.65 MB of
> text. Classic moved 6.0 MB with a 37 MB footprint."

The quotation is the project's yardstick for this work: cost is judged
against the text carried. The 606 MB was measured while the harness read
every message through the local API every 0.5 s; without that polling the
receiver's footprint was 251 MB, the baseline below.

## Context

### Baseline

Release build of the code at `d53480be` with a switch that turns the owner quota off
([ADR 0088](0088-owner-quotas-from-measured-capacity.md)), Apple M1 Pro,
macOS 27.2.1. Two daemons on loopback; one member returns to 5,000
messages of 130 characters written by its peer. Completion is detected
with the channel's unread count. One run per figure.

| Per 5,000 messages | Classic | Hybrid |
|---|---:|---:|
| Text carried | 0.65 MB | 0.65 MB |
| Bytes on loopback | 6.0 MB (9 × text) | 31.9 MB (49 × text) |
| Receiver state on disk | 4.0 MB | 31.1 MB |
| Receiver live heap | 21 MB | 61 MB |
| Receiver footprint after catch-up | 37 MB (57 × text) | 251 MB (386 × text) |
| of which freed large blocks the allocator keeps | 1.3 MB | 171 MB |
| Receiver CPU | 1.2 s | 7.2 s |
| Catch-up time | 3.3 s | 25.9 s |

### Where it goes

**Bytes per hybrid entry.** A signed envelope carries its author's full
public key, 2,049 bytes hybrid against 32 classic, and a signature of up
to 3,413 bytes against 64. Header, references and the encrypted body add
about 450 bytes in both suites: about 5.9 KB signed, 6.4 KB on the wire
with framing and sync. A summary names each author by its full key: 2,090
bytes per author hybrid, 72 classic ([ADR 0088](0088-owner-quotas-from-measured-capacity.md#evidence)).

**Receiver CPU, hybrid, top-of-stack samples over 8 s of catch-up:**

| Work | Share |
|---|---:|
| P-384 arithmetic (`p384` 0.14, `crypto-bigint`) | 54% |
| ML-DSA-65 (`ml-dsa`, Keccak) | 11% |
| Journal writes (`pwrite`, `fsync`) | 8% |
| `memmove`, `memcmp` | 7% |
| Socket send and receive | 7% |
| Other | 13% |

P-384 ECDSA verification of a 600-byte message on the same machine:
681–710 µs with `p384` 0.14, 164–166 µs with AWS-LC (`aws-lc-rs` 1.19,
already linked through the transport's TLS).

**Allocations by the hybrid receiver**, all allocation events of a
2,000-message catch-up recorded with `MallocStackLogging=malloc`, local
API excluded: about 190 KiB allocated per 6.4 KB entry.

| Site | Per entry |
|---|---:|
| Decoding the author's verifying key on every verification ([`hybrid.rs`](../../crates/crypto/src/suites/hybrid.rs) `verifying_key`), 8 allocations | 42 KiB |
| Checkpoints: the whole replica state encoded (6.2 MB) and compressed (4.4 MB) at each of 7 checkpoints, and each changed row encoded again | 54 KiB |
| Journal record encoding, buffer grown by doubling | 10 KiB |
| Body decryption for the read views | 8 KiB |
| The channel's member map copied for each envelope's quota check (`Channel::members`) | 5.6 KiB |
| The signed payload encoded again to peek at it | 3.8 KiB |
| Transport | 15 KiB |

**Memory held per entry**, live heap by size class: the decoded author key
(its own 2 KB copy, since decoding does not share the member's key), the
signed payload (which contains the key again) and the signature: about 2.5
+ 2.5 + 3.5 KiB of the 12.5 KiB per hybrid entry; 4.3 KiB per classic
entry. The node keeps every held entry's signed envelope in memory.

**Freed memory.** After the catch-up, 171 MB of the hybrid receiver's
251 MB footprint are freed large blocks the allocator keeps. With the API
polling of the first runs, 1.6 MB JSON pages added 355 MB more: a client
paging through history causes the same.

### Constraints

- `unsafe` is forbidden, so the allocator cannot be asked through FFI to
  return memory.
- Formats carry versions; entries earlier versions wrote stay readable and
  valid ([ADR 0017](0017-versioned-upgrades.md)).
- The node owns no storage or clock; the driver owns the journal.
- AWS-LC does not build for `wasm32-unknown-unknown`
  ([ADR 0079](0079-browser-wasm-client.md)).

## Decision

Work in the order below. Each step lands with its measurement on the
baseline workload, classic and hybrid, and its gate. Steps 1 to 3 change
no format.

### Step 1: stop the churn and release memory

- Share decoded keys: decoding an envelope takes the member's existing
  `PublicKey`, whose bytes and prepared verifying form are shared, instead
  of a new copy. Hybrid verification keeps the decoded verifying key with
  the key, as signing already keeps the signing key.
- Checkpoints encode into a reused buffer and stream into the compressor,
  and during a burst of ingest they are due by bytes written and time, not
  every 256 records.
- Look up an author's member record without copying the member map; peek
  at a signed envelope without encoding it again; encode journal records
  into buffers of their final size.
- Check the owner quota before verification
  ([ADR 0088](0088-owner-quotas-from-measured-capacity.md) step 2).
- Local API pages are encoded straight to the socket in bounded chunks.

Gate: the receiver's footprint after catch-up at most 1.5 times its live
heap; allocations per hybrid entry at most 30 KiB; no block of 1 MB or
more allocated per checkpoint below 50,000 entries held.

### Step 2: verify P-384 with AWS-LC on native targets

The hybrid suite verifies, and signs, its P-384 component with AWS-LC
where it builds and with `p384` on WebAssembly. The interoperability
vectors of [crypto.md](../crypto.md#hybrid-suite) pass with both.

Gate: hybrid receiver CPU per entry at most 1.0 ms on the baseline
workload, from 1.44 ms.

### Step 3: keep signed bytes out of memory

The replica keeps, per entry, its ID, position, references and what the
read views need; the signed envelope stays in the journal. Responses,
forwarding and fork proofs name entries, and the driver reads their bytes
from the journal when it sends them.

Gate: live heap per held entry at most 1 KiB in both suites.

### Step 4: summaries name authors by key digest (sync version)

A summary names an author by the digest of its key; the key travels in
the membership entry that admitted it. Earlier sync versions keep the
current form.

Gate: hybrid summary bytes per author at most 120.

### Step 5: envelopes name their author by key digest (envelope version)

The signed header carries the digest of the author's key. Entries of
earlier versions stay valid and readable.

Gate: hybrid bytes per entry on the wire and on disk reduced by about
2 KB.

### Step 6: amortise signatures

The largest remaining hybrid cost is one 3.4 KB signature and one
verification per entry. A design of its own chooses between:

- Verifying at the head: an author's log is hash-linked by `prev`, so one
  verified signature on the latest entry of a contiguous run
  authenticates the run by hashes. Saves verification, not bytes.
- Signing batches: one signature over a Merkle root of a run of entries,
  each entry carrying its inclusion path. Saves bytes and verification for
  authors that write in runs, as agents do; changes the envelope format.

Fork proofs, retraction and forwarding of single entries constrain both.

Gate: hybrid bytes per entry at most twice classic, and hybrid CPU per
entry at most three times classic, on the baseline workload.

### Step 7: forward each entry once per connection, not once per peer

A node forwards every entry it stores to every connected peer except its
source, so in a mesh each daemon receives each new entry from each
connected peer, and a returning member forwards its whole catch-up. A
design of its own replaces this with announcements and requests, or a
bounded fan-out.

### Invariants

- Read access remains key possession; no step changes who may read.
- Verification is never skipped: a key shared or cached is the key the
  envelope names, and an entry stored without its own verified signature
  is authenticated by a verified signature that covers it by hash.
- A journal write precedes the sends it enables.
- Earlier entries, summaries and journals stay readable and valid.

## Consequences

- Projected from the measurements, not measured: step 1 removes more
  than half of the receiver's allocations per hybrid entry and most freed
  large blocks; step 2 about 520 µs of CPU per hybrid verification;
  step 3 most of the live heap per entry; steps 4 and 5 about a third of
  hybrid bytes per entry and 95% of hybrid summary bytes.
- Step 2 adds AWS-LC as a direct dependency of `airc-crypto` on native
  targets; it is already in the build through the transport.
- Step 3 makes sending a response read the journal; its cost is measured
  against the memory saved.
- Steps 4 to 7 change formats and need agreement first.

## Verification

Recorded: the measurements under [Context](#context), from the harness of
[ADR 0088](0088-owner-quotas-from-measured-capacity.md#step-1-measure-and-report),
`sample`, `vmmap`, `heap` and `malloc_history`.

Required for each step: the baseline workload, classic and hybrid, three
alternating runs against the previous step on an otherwise idle machine,
reporting the table under [Baseline](#baseline), allocations per entry and
the step's gate.
