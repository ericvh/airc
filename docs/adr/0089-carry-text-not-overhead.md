# ADR 0089: Carry text, not overhead: a route to cut sync memory, bytes and the hybrid gap

## Status

Accepted and implemented on 2026-12-13. Proposed the same day, and
extended with a trace of every path an entry takes. Steps 1 to 8 are
implemented; envelope version 22, which step 7 needs and earlier builds
cannot read, was agreed the same day. Step 3 met its gate without the
compact entry of its design. Of step 8, verifying at the head was weighed
and is not adopted; signing runs is decided in
[ADR 0090](0090-signed-runs.md). Step 9 is implemented in part. Of the
gates, step 1's three are missed: the footprint against the live heap,
allocations per entry, and tail replay against a checkpoint row. Closed
with them missed, by agreement on 2026-12-13: their routes are under
[Remaining](#remaining), and work on them goes on outside this ADR.
[Outcome](#outcome) gives the results, the gates met and missed, and what
remains.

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

Design for the gate, agreed on 2026-12-13. Once the
signed bytes left memory, a hybrid entry still held 2,064 bytes (catch-up
harness, between 1,000 and 4,000 messages of 130 characters): the decoded
envelope, 608 bytes inline of which 296 are a body sized by its largest
variant, with its ciphertext, about 270 bytes for this text and more for
longer ones; the entry table, about 150; indexes keyed by 48-byte IDs and
2 KB keys, about 290; each view's order and seen entries, about 100; the
inspection ring, about 120 until it is full.

- **Compact entry.** An entry keeps what the replica decides with: its
  author as an index into the channel's author table, sequence number,
  timestamp, hops, body kind, the sealed body's epoch and chain, its
  `prev`, `parents`, `auth` and sub-channel as arrival indices with a side
  table for IDs not held, and its flags. The ciphertext and the rest of the
  envelope stay in the entry's row; a path that needs the whole envelope,
  as decryption on a cache miss does, decodes it from the row. About 120
  bytes and the parents.
- **Indexes by arrival index.** Positions by author and sequence, the
  idempotency index and each view's order and seen set hold 4-byte arrival
  indices; seen sets become bitmaps (`roaring` is already a dependency).
- **Inspection ring.** Counted as the fixed cost it is once full, or held
  to recorded messages that carry no strings.

Projected: about 400 bytes per hybrid entry with a 130-character text. The
change touches every path that reads an entry's envelope, about 200 in the
replica, so it lands in steps: accessors on the entry with no change of
behaviour; the compact form; the indexes; then the measurement. The
checkpoint state keeps its form, and the indexes are rebuilt at restore as
now.

Measured on a first attempt: leaving the content ciphertext of stored
entries out of memory saved about 400 bytes per hybrid entry, and doubled
the time of `channel list` with 4,000 unread messages, from 24 to 48 ms.
An unread count decrypts every unread entry on each call, and the
ciphertext then comes from its row. Agreed on 2026-12-13: unread counts
become incremental first, kept as entries arrive and positions move, so
that counting decrypts nothing; the ciphertext leaves memory after.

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

Skipping unchanged summary pages is not implemented: a peer cannot tell
which pages the other holds without asking, which belongs to step 9's
design.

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

Implemented in two parts. Within sync 11, a batch carries each key once,
and each payload refers to the keys it repeats (`27ae235f`). Envelope
version 22 (`3c398bb7`), agreed on 2026-12-13 as a break for mixed
channels, names each recipient of a group channel's key update by the
SHA-384 fingerprint of its key, 48 bytes, bound in the wrap's associated
data. A replica resolves names among the identities the operation can
deliver to: the members at the membership it cites, a grant's subject, a
rotation's replacement and its author; the epoch's recipient set and
history-key delivery use the resolved keys. A direct channel's updates
keep the keys, which tell each party the other's. Builds before the
version refuse it, and a member on one cannot open the epochs these
updates create until it upgrades.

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

Verifying at the head is not adopted. An entry admitted on a successor's
signature keeps signature bytes this node never checked. Relayed alone or
put in a fork proof, they fail at a receiver that lacks the successor, and
a run that ends in such an entry cannot be authenticated: a relay that
alters signatures could stall a peer's catch-up and keep forks from being
proven. Making that safe needs a mark per entry kept across restarts,
verification before each send, and fork proofs that carry hash chains. The
CPU gate is met without it. Signing batches is the route to the bytes gate:
[ADR 0090](0090-signed-runs.md) proposes signing runs of an author's
entries once, under a Merkle root.

Gate: hybrid bytes per entry at most twice classic, and hybrid CPU per
entry at most three times classic, on the baseline workload.

### Step 9: forward each entry once per connection, not once per peer

A node forwards every entry it stores to every connected peer except its
source, so in a mesh each daemon receives each new entry from each
connected peer, and a returning member forwards its whole catch-up. A
design of its own replaces this with announcements and requests, or a
bounded fan-out.

Implemented in part: entries stored in one event are forwarded in shared
frames when the driver takes the outbound datagrams, and an entry from a
peer is forwarded only within 60 seconds of its timestamp, so a returning
member's catch-up reaches other peers through their own sync. The daemon
sends after each API request, so a sender's writes still leave one per
frame. Announcements and requests, or a bounded fan-out, remain.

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

## Outcome

Implemented on 2026-12-13 in `fe41ad81` to `a127bd17`. Measured with
[`scripts/measure-catch-up.py`](../../scripts/measure-catch-up.py) on the
machine of the baseline: two release daemons on loopback, a member
returning to 4,000 messages of 130 characters (0.52 MB of text), within
the owner quota's burst. Before is `df189318`, the commit this work
started from; after is `3fc9008f`, and `a127bd17` for allocations.
Medians of three alternating runs.

| Per message, 4,000 messages | Classic before | Classic after | Hybrid before | Hybrid after |
|---|---:|---:|---:|---:|
| Bytes on loopback | 1,324 | 1,301 | 6,388 | 5,126 |
| Receiver CPU | 223 µs | 240 µs | 1,290 µs | 662 µs |
| Catch-up, total | 3.1 s | 3.1 s | 15.9 s | 9.6 s |
| Receiver live heap, total | 19.2 MB | 14.9 MB | 53.3 MB | 15.2 MB |
| Receiver footprint, total | 33.6 MB | 23.8 MB | 198.8 MB | 25.1 MB |
| Local API page, per message | 520 B | 386 B | 8,593 B | 395 B |
| Receiver allocations (2,000 messages) | | | 196 KB | 79 KB |

With signed runs and the later steps (`1cedd3da`), against the same
`df189318`; bytes, CPU, catch-up, heap, footprint and state are medians
of three alternating runs:

| Per message, 4,000 messages | Classic before | Classic now | Hybrid before | Hybrid now |
|---|---:|---:|---:|---:|
| Bytes on loopback | 1,324 | 1,213 | 6,388 | 1,757 |
| Receiver CPU | 223 µs | 142 µs | 1,290 µs | 125 µs |
| Catch-up, total | 3.1 s | 3.2 s | 15.9 s | 3.0 s |
| Receiver live heap, total | 19.2 MB | 10.4 MB | 53.3 MB | 11.1 MB |
| Receiver footprint, total | 33.6 MB | 18.6 MB | 198.8 MB | 24.4 MB |
| Receiver state on disk | about 1,100 B | 793 B | about 6,400 B | 1,310 B |
| Local API page, per message | 520 B | | 8,593 B | 290 B |
| Receiver allocations (2,000 messages, one run) | | | 196 KB | 55 KB |

Receiver state on disk, as `du` reports it, was unchanged at `3fc9008f`:
about 1.1 KB per classic and 6.4 KB per hybrid message. Rows that leave
out the author key (`6b85b61e`) take the hybrid figure to 4.4 KB.

| Step | Gate | Result | Met |
|---|---|---|---|
| 1 | Footprint at most 1.5 times the live heap | 1.65 hybrid, 1.60 classic at `3fc9008f`; 2.19 and 1.79 at `f86d383f`: the heap fell and the footprint, the peak of catch-up, did not, and batches of whole runs raised the hybrid peak | No |
| 1 | Allocations per hybrid entry at most 30 KiB | 77 KiB at `a127bd17`; 55 KiB at `1cedd3da` | No |
| 1 | Restart per journal tail record within twice a checkpoint row | `benchmark_retractions`, 2,000 messages, tail replayed from rows as a daemon writes it: 5.1 µs per classic and 9.6 µs per hybrid record at `1cedd3da`, from 49 and 867, against 1.74 and 4.13 µs per row: 2.9 and 2.3 times; at 20,000 classic messages 2.3 times. With the first read, which decrypts what a row restore left sealed: 1.4 and 1.2 times | No |
| 2 | Hybrid receiver CPU per entry at most 1.0 ms | 662 µs | Yes |
| 2 | Hybrid signing at most 1.0 ms | 479 µs, with `p384`'s precomputed table of the generator; it keeps RFC 6979 nonces, which AWS-LC's signing does not | Yes |
| 3 | Live heap per held entry at most 1 KiB | What grows with each held entry, attributed from live allocations between 1,000 and 3,000 messages (`8cf8d2e9`): about 940 bytes hybrid and 965 classic, from 12.2 KB. Caches with fixed caps fill over that range and add 485 and 1,124 bytes per entry to the slope of the total: SQLite's page cache, the inspection ring and the zstd context | Yes, counting fixed caches as the fixed cost the design names them |
| 4 | Checkpoint state per hybrid entry at most 300 bytes | 116 bytes | Yes |
| 4 | One write per entry | Its row, with a tail record that names it | Yes |
| 4 | Receiver state on disk per hybrid entry about 2 KB less | 4,438 bytes per message from 6,373, rows naming their author (`6b85b61e`) | Yes |
| 5 | Hybrid wire bytes per entry about 2 KB less | About 1.8 KB less in a batch of eight at `3fc9008f`; 4.6 KB less with signed runs, 1,757 bytes per message from 6,388 (`f86d383f`) | Yes |
| 5 | Summary bytes per hybrid author at most 120 | At most 120 | Yes |
| 6 | A page of 1,000 hybrid messages at most 300 KB | 290 KB, with a chat message's kind and a self-owned author's owner left out too (`026c0e33`), from 395 KB | Yes |
| 7 | A key update for 256 hybrid recipients at most 350 KB | 327 KB, from 840 KB (`3c398bb7`) | Yes |
| 8 | Hybrid bytes per entry at most twice classic | 1.45 times with signed runs ([ADR 0090](0090-signed-runs.md#outcome)), from 3.9 | Yes |
| 8 | Hybrid CPU per entry at most three times classic | 0.9 times with signed runs, from 2.8 | Yes |

In the yardstick's terms: the hybrid receiver's footprint went from 199
MB to 24 MB, against 7.0 MB on the wire, from 25.6 MB, carrying 0.52 MB
of text.

### Remaining

- Per held entry: the decoded envelope with its parents, 592 bytes; the
  entry table, 108; the arrival order, 74; the indexes by position and by
  retry key, about 135. Views, indexes and the checkpoint state name
  entries by arrival index (`0f3d38ce`, `8cf8d2e9`). The decrypted bodies
  are bounded at 512 per replica.
- Allocations per hybrid entry, 55 KiB: joining a sync batch rebuilds each
  run entry's whole proof, the run's 3.4 KB signature included, about 19
  KiB, as `Signed` holds an entry's signature as bytes of its own; the
  envelope's signing input and its decoded author key, each holding the
  2 KB key, about 9 KiB; each decryption's associated data, which encodes
  the key too, 2 KiB. A `Signed` that shares a run's signature among its
  entries, and keys decoded once per batch, are the route to 30 KiB.
- Fixed costs: SQLite's page cache and the reused zstd context, 1 MB each,
  and the daemon's inspection ring of up to 32,768 events, about 250 bytes
  each for a recorded message. A journal opens by reading every row into
  memory.
- Each append now inserts into the rows table and its key index; a rows
  table without row IDs would halve that.
- The daemon sends after each API request, so a sender's writes leave one
  per frame. Grouping the appends and sends of requests that arrive
  together would let them share frames and keys.
- Replaying a tail record runs the admission of a received entry,
  decryption included, which revision state relies on; a checkpoint row
  restores the entry directly. Of what remains, Poly1305 over associated
  data that holds the author's full key is the largest part, fixed by the
  body encryption format.
- The content ciphertext leaves the decoded envelope once stored
  (`12e6a103`); unread counts are kept per stream position, so counting
  decrypts nothing (`f745708c`). The compact entry of the design, without
  the rest of the envelope, was not needed for the gate.
- The footprint is the peak of the dirty heap during catch-up: freed
  memory stays with the allocator. Sync responses decoded, joined and
  stored in one pass hold several copies of a response at once.
- Under load, live pushes to a peer were twice seen to arrive out of
  order, in about forty runs of builds from step 9 on: the outbox sends
  several datagrams to one peer at once. Whether earlier builds do the
  same is not established.
- The footprint: a hybrid catch-up decodes batches of up to 64 entries,
  each with its key and its run's signature joined, while the entries of
  the previous ones are stored; the peak, not the live heap, sets the
  footprint. Decoding a batch's entries one at a time as they are stored
  would bound it by one entry.
- The rest of step 9.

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
- Writing each entry as its row at append inserts into the rows table and
  its key index at every append: classic receiver CPU rose by about 9%.
- Envelope version 22 is a break for mixed channels: a member on an
  earlier build cannot open the epochs a version 22 key update creates.
- Sync 11 and API version 2 are new versions; journal version 38 and
  replica checkpoint version 17 are refused by earlier builds.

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
