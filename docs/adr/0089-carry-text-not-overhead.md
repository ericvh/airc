# ADR 0089: Carry text, not overhead: a route to cut sync memory, bytes and the hybrid gap

## Status

Proposed on 2026-12-13, extended the same day with a trace of every path
an entry takes. Nothing is implemented. This ADR orders the work and sets
the measurements that gate each step. Steps 1 to 3 change no format; step
4 changes local storage formats, with upgrade steps; steps 5 to 9 change
the sync, API or envelope format and each needs a design of its own before
it starts.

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

### Repeated and unnecessary work per entry

Traced through the code; counts per hybrid or classic entry:

| Path | Verifications | Key decodes | AEAD | Encode and decode passes | Copies of the signed bytes |
|---|---:|---:|---|---|---:|
| Authoring | 0 (1 signature) | 0 | 1 seal; 1 open for the author's own view | payload, header again | 2 |
| Ingest of a new entry | 1 | 1 | 1 open; 2 once a retraction is held or the reference index is built | 2 decodes (datagram, payload), 2 canonical re-encodes, header re-encode, journal record, checkpoint row | 5, plus a deep copy of the decoded envelope |
| Ingest of a duplicate | 0 | 0 | 0 | 2 decodes, header re-encode | 2 |
| Restart, journal tail | 1 | 1 | 1 | as ingest | |
| Restart, checkpoint rows | 0 | 0 | 0 until first read | 1 decode | |
| Local API read | 0 | 0 | 0 (cached plaintext) | | |

Release simulator benchmarks (`benchmark_retractions`, 1,000 and 3,000
messages) and a CPU sample of hybrid ingest, from a build of 06:02 that
may predate `d53480be`:

- **Checkpoint state repeats the author key per entry.** The index from
  author and position to entry (`slots`), and the idempotency index, are
  keyed by the full key and written whole into each checkpoint: 4,306
  bytes per hybrid entry, 267 classic. Two 2,049-byte keys make the
  difference.
- **Each entry is written to the journal twice:** as a tail record when
  stored, then as a checkpoint row, with the tail record overwritten.
- **Restart verifies the journal tail again:** 847–867 µs per hybrid
  record, 49 µs classic, against 7–9 µs per checkpoint row, which is not
  verified again. The record was written after its envelope verified.
- **Verification precedes drops that need only header fields:** channel
  not tracked, mailbox not authorized, sub-channel not requested, owner
  quota, outside retention or the archive, author forked at or before the
  position. History import verifies entries it already holds; a fork
  proof is verified before the node checks whether it holds it.
- **P-384 dominates signing as well as verification:** signing takes
  1.5 ms per hybrid entry, P-384 49% of it; in hybrid ingest, signature
  verification is nearly all the time, P-384 83% of it, ML-DSA 7.6%,
  decoding the verifying key 7.9%.
- **The X-Wing decapsulation key is derived from its seed on every call,**
  and every key operation addressed to a local identity is decapsulated
  again at each start.
- **Body decryption runs twice** once a retraction is held or the
  reference index is built: once to note the stored entry, once for the
  views. The cache of opened bodies has no bound.
- **Encoding passes no guarantee needs:** the unsigned datagram is
  re-encoded to check it is canonical, although the signed payload's
  check already gives each value one ID; reading the header copies the
  whole envelope, ciphertext included, and encodes it; framing copies the
  header again; storing deep-copies the decoded envelope.
- **Rare control paths verify bytes already verified:** an introduction
  coordinator verifies its own first request two to four times per step,
  and opens requests only to read their IDs; a mailbox registration is
  verified twice; fork envelopes are verified again on each check of a
  disputed seat rotation; a rotation consent is verified to read one
  field.
- **The author key is carried once per envelope where one per container
  would do:** in each `Wire::Envelopes` batch of up to 8, in journal
  records and in checkpoint rows. The signed payload can be rebuilt byte
  for byte from an encoding without the key, so IDs and signatures are
  unchanged; this applies to entries already written, of every envelope
  version.
- **Transport bindings travel in every `Sync` frame,** about 5.5 KB per
  identity per frame hybrid, although the receiver keeps a binding until
  it expires. Summaries are sent whole each round, unchanged or not.
- **Key updates name each recipient by full signing key:** 2,052 of about
  3,283 bytes per recipient hybrid, about 525 KB of the 840 KB update for
  256 recipients, at every membership change.
- **Local API messages carry `author` and `owner` as full hexadecimal
  keys:** 8.2 KB per hybrid message, 138 bytes classic. A page of 1,000
  hybrid messages is therefore about 1.6 MB.

Layers that are needed: the per-entry signature, since transport
authentication covers one hop and relayed entries and transferable fork
proofs need it; per-entry encryption and body commitment, for reading by
key possession, detachable bodies and retraction; inner signatures on
quorum statements and rotation consents, which have other signers or are
transferable evidence; the mailbox proof, once per connection.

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
no format; step 4 changes local storage formats with upgrade steps; steps
5 to 9 change a sync, API or envelope format.

### Step 1: do each piece of work once, and only where its purpose needs it

- **Keys:** decoding an envelope takes the member's existing `PublicKey`,
  whose bytes and prepared verifying form are shared. Hybrid verification
  keeps the decoded verifying key with the key, as signing keeps the
  signing key; the X-Wing decapsulation key is kept likewise.
- **Verification after the cheap drops:** the checks that need only
  header fields, listed under [Repeated and unnecessary work per
  entry](#repeated-and-unnecessary-work-per-entry), run before the
  signature check, the owner quota among them
  ([ADR 0088](0088-owner-quotas-from-measured-capacity.md) step 2). History
  import passes over held entries before verifying, and a held fork proof
  is not verified again. Recording a fork stays after verification.
- **Verify once:** an entry the node verified and then wrote to its
  journal is restored at restart without verifying it again, as
  checkpoint rows are. Control paths verify each signed value once and
  read IDs and fields from verified or peeked values.
- **Decrypt once:** the body decrypted when an entry is stored is passed
  to the views; the cache of opened bodies is bounded.
- **Encode and copy once:** no canonical re-encode of an unsigned
  datagram, no envelope copy to read its header, no deep copy of a
  decoded envelope to store it, no copy of the member map per envelope,
  and journal records encoded into buffers of their final size.
- **Checkpoints** encode into a reused buffer and stream into the
  compressor. They stay due at the larger of 256 tail records and a
  sixteenth of the entries held.
- **Transport bindings** are sent once per connection and on renewal, not
  in every `Sync` frame.
- **Local API pages** are encoded to the socket in bounded chunks.

Gate: the receiver's footprint after catch-up at most 1.5 times its live
heap; allocations per hybrid entry at most 30 KiB; restart time per
journal tail record within twice that of a checkpoint row.

### Step 2: P-384 with AWS-LC on native targets

The hybrid suite signs and verifies its P-384 component with AWS-LC
where it builds and with `p384` on WebAssembly. The interoperability
vectors of [crypto.md](../crypto.md#hybrid-suite) pass with both.

Gate: hybrid receiver CPU per entry at most 1.0 ms, from 1.44 ms; hybrid
signing at most 1.0 ms per entry, from 1.5 ms.

### Step 3: keep signed bytes out of memory

The replica keeps, per entry, its ID, position, references and what the
read views need; the signed envelope stays in the journal. Responses,
forwarding and fork proofs name entries, and the driver reads their bytes
from the journal when it sends them.

Gate: live heap per held entry at most 1 KiB in both suites.

### Step 4: store each entry once, and each key once (journal and checkpoint versions)

- Checkpoint state names authors through a table of keys, so `slots`
  and the idempotency index hold each key once.
- An entry is written once, as its row, when it is stored; the tail
  records only its ID.
- Journal records and checkpoint rows omit the author key, which the
  table holds; the signed payload is rebuilt byte for byte before use.

Each format change lands with its upgrade step and a test of it.

Gate: checkpoint state per hybrid entry at most 300 bytes; one write per
entry; receiver state on disk per hybrid entry reduced by about 2 KB.

### Step 5: carry each key once per frame, and send what changed (sync version)

- `Wire::Envelopes` carries its authors' keys once per frame and each
  envelope without its key; the receiver rebuilds the signed payload byte
  for byte before verifying. Entries of every envelope version benefit.
- Summaries name authors by the digest of their key, and a peer skips a
  summary page that has not changed since it last sent it.
- Earlier sync versions keep the current forms.

Gate: hybrid bytes per entry on the wire reduced by about 2 KB; hybrid
summary bytes per author at most 120.

### Step 6: local API pages without repeated keys (API version)

Messages name their author and owner by fingerprint, and a page carries
each key it names once.

Gate: a page of 1,000 hybrid messages at most 300 KB.

### Step 7: key updates name recipients by position (envelope version)

A key update's recipient set is fixed by the membership it cites and is
sorted, so each wrap names its recipient by position or key digest; the
recipient stays bound in the wrap's associated data. Entries of earlier
versions stay valid.

Gate: a key update for 256 hybrid recipients at most 350 KB.

### Step 8: amortise signatures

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

### Step 9: forward each entry once per connection, not once per peer

A node forwards every entry it stores to every connected peer except its
source, so in a mesh each daemon receives each new entry from each
connected peer, and a returning member forwards its whole catch-up. A
design of its own replaces this with announcements and requests, or a
bounded fan-out.

### Invariants

- Read access remains key possession; no step changes who may read.
- An entry is verified once, when it first arrives, before it changes any
  state. A key shared or cached is the key the envelope names. A record
  the node wrote after verifying it is trusted at restart as checkpoint
  rows are: integrity of the local journal is the store's. An entry
  stored without its own verified signature is authenticated by a
  verified signature that covers it by hash.
- Bytes rebuilt from a keyless encoding are the signed bytes exactly, so
  IDs, signatures and fork proofs are unchanged.
- A journal write precedes the sends it enables.
- Earlier entries, summaries, journals and API clients stay readable and
  valid.

## Consequences

- Projected from the measurements, not measured: step 1 removes more
  than half of the receiver's allocations per hybrid entry, most freed
  large blocks and about 0.8 ms per hybrid journal tail record at each
  start; step 2 about 520 µs per hybrid verification and an estimated
  0.6 ms per hybrid signature; step 3 most of the live heap per entry;
  step 4 about 4 KB of checkpoint state and 2 KB of disk per hybrid entry,
  and one write; step 5 about a third of hybrid bytes per entry and 95% of
  hybrid summary bytes; step 7 about 60% of a hybrid key update.
- Step 2 adds AWS-LC as a direct dependency of `airc-crypto` on native
  targets; it is already in the build through the transport.
- Step 1 trusts the journal tail at restart as checkpoint rows are
  trusted: a node whose journal file is altered by someone with access to
  its state directory is outside the model, as it already is for rows.
- Step 3 makes sending a response read the journal; its cost is measured
  against the memory saved.
- Steps 5 to 9 change formats and need agreement first.

## Verification

Recorded: the measurements under [Context](#context), from the harness of
[ADR 0088](0088-owner-quotas-from-measured-capacity.md#step-1-measure-and-report),
`sample`, `vmmap`, `heap` and `malloc_history`, and the simulator
benchmarks `benchmark_retractions` and a CPU sample of hybrid ingest. The
simulator figures come from a build that may predate `d53480be` and are
to be repeated with step 1's baseline.

Required for each step: the baseline workload, classic and hybrid, three
alternating runs against the previous step on an otherwise idle machine,
reporting the table under [Baseline](#baseline), allocations per entry and
the step's gate.

Open questions to settle with step 1's measurements: why checkpoint state
of 6.2 MB compresses only to 4.4 MB when the same keys repeat in adjacent
rows; AWS-LC's P-384 signing time; the idle bytes per second that
bindings and summaries cost; and the cost of decrypting a whole history
again after new keys are installed.
