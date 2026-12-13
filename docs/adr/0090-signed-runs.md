# ADR 0090: Sign runs of entries once

## Status

Accepted on 2026-12-13 as the design that step 8 of
[ADR 0089](0089-carry-text-not-overhead.md) calls for, with the break for
mixed channels that its envelope version brings. Implemented on
2026-12-13: see [Outcome](#outcome).

## Context

After ADR 0089, the catch-up harness (`scripts/measure-catch-up.py`, 4,000
messages of 130 characters) carries 5,126 bytes per hybrid message on the
wire against 1,301 classic: 3.9 times. The gate is twice. Of a hybrid
entry's bytes, the signature is 3,413 (ML-DSA-65 3,309, P-384 about 104);
the author's key is already sent once per batch (sync 11) and kept once per
channel on disk (journal 38). What remains per entry beside the signature
is about 600 bytes of header and ciphertext. To reach twice classic, a
hybrid entry must carry at most about 2,600 bytes, so one signature must
cover two or more entries on average.

Signatures also cost the receiver: 249 µs per hybrid verification, a third
of the receiver's CPU per message in the harness. ADR 0089 weighed
verifying at the head of a hash-linked run and did not adopt it: an entry
admitted on a successor's signature keeps signature bytes no one checked,
which relaying it alone and fork proofs rely on.

Constraints:

- Every entry stays verifiable alone: relayed singly, kept by a peer that
  holds no other entry of the run, or used in a fork proof.
- An entry's ID covers its header, not its signature, so the ID of an
  entry does not depend on how it was signed.
- Retraction discards a body and keeps the header; whatever authenticates
  the header must survive that.
- Entries written by earlier builds stay valid.
- An author's live message is not delayed by more than a short, bounded
  window.

## Decision

An author signs a run of its own entries in one channel once: a Merkle root
over their IDs. Each entry carries the run's signature and the path from
its ID to the root.

- **Run.** Consecutive entries of one author in one channel that one
  request writes: up to 64 entries. A `message_send_batch` operation of
  the local API (version 2) writes many messages in one request; the CLI's
  `--batch` and MCP use it. A single send is a run of one, signed as today
  in form and cost, and waits for nothing. Agreed on 2026-12-13 in place of
  a signing window, since a client that awaits each reply before its next
  write would form runs of one and wait out the window each time.
- **Where runs pay.** A node signs a request's writes as runs only where
  that carries fewer bytes than signing each entry: where an entry's
  share of the run's signature and its path, a hash per level of the
  tree, are shorter than a signature of its own. Hybrid and post-quantum
  signatures are long enough; classic ones, 64 bytes, never are, and a
  classic batch signs each message. Measured on the catch-up harness, a
  classic run carried 1,508 bytes per message against 1,215 signed
  singly, for 32 µs less receiver CPU per message. Added on 2026-12-13
  from that measurement.
- **Root.** The binary Merkle tree over the run's entry IDs in log order,
  with leaves and nodes hashed under separate domains of the suite hash.
  The signature covers `(domain, channel, author, first seq, count, root)`,
  so a path cannot place an entry at another position or in another run.
- **Envelope.** A new envelope version, the first after 22, signs runs: its
  signed form is the payload and a run proof, `RunProof { first, count,
  path, signature }`, instead of a signature alone. `Signed<Envelope>`
  keeps its payload bytes and ID; verification folds the path and checks
  the one signature. An envelope of an earlier version keeps its single
  signature.
- **Write path.** A request that writes a run builds every entry's header
  and ID, signs the root, attaches each entry's proof, and stores, journals
  and pushes the run as one event: a journal write still precedes every
  send, and the request is answered after it, as today.
- **Wire.** Sync batches carry a run's signature once and each entry's
  path: with 64 entries, a path is 6 hashes of 48 bytes, 288 bytes, and
  the signature's share 53 bytes per entry. The batch of sync 11, not yet
  released, carries a table of run signatures, as it carries a table of
  keys, in place of a sync 12. Its bound of eight, which ADR 0038 set to
  bound one datagram's work, counts signatures to verify, a run's once,
  and a batch holds up to 64 envelopes: a run travels whole. Batches of
  eight envelopes carried 2,470 bytes per hybrid message, as each eighth
  of a run carried its signature and its author's key again. A batch is
  split into eights when it is sent to a peer of an earlier sync version.
  A datagram checks each run signature it holds once: an entry that
  claims a signature for a root it does not sign fails without another
  check, and what a datagram failed with is forgotten at the next one.
- **Storage.** A row keeps an entry's path and names its run; one row per
  run holds the signature, as author rows hold keys (journal version 40).
- **Verification.** A receiver verifies a run's signature once per batch and
  folds each entry's path to it; an entry that arrives alone is verified
  with its own proof, at the cost of one signature check.
- **Forks.** A fork proof is two entries at one position, each with its run
  proof. Each verifies alone, so fork proofs keep their form.

Alternatives weighed:

- **Verifying at the head of a hash-linked run** saves verification, not
  bytes, and leaves unchecked signature bytes; see ADR 0089 step 8.
- **Stripping covered signatures on the wire** (each entry still signed;
  a batch drops the signatures that a later entry in it covers by hash)
  saves bytes in catch-up responses without a new envelope version, but a
  receiver then holds entries without their own signature: it cannot serve
  them to an earlier build or put them in a fork proof without the chain
  that covers them, and live pushes, which carry one entry each, save
  nothing.

## Consequences

- Hybrid bytes per entry in a run of 64: about 600 bytes of payload, 288 of
  path and 53 of signature, about 950 in all against 1,301 classic today.
  Runs of one cost what entries cost now.
- One signature and one verification per run: signing and verifying cost
  per entry falls with run length.
- Only writes that arrive as one request share a signature: an agent that
  sends one message per request gains nothing until it batches.
- Builds before the new envelope version refuse run-signed entries: a
  break for mixed channels, as envelope version 22 was.
- A run's entries are journaled together, as one request's writes are now.
- Review if runs in practice stay short: the path then costs more than it
  saves, and the bound should change.

## Outcome

Implemented on 2026-12-13. Measured with
[`scripts/measure-catch-up.py`](../../scripts/measure-catch-up.py), whose
source writes its backlog through `message send --batch`: 4,000
messages of 130 characters, medians of three alternating runs, against
`8cf8d2e9`, the build before this ADR.

| Per message, 4,000 messages | Classic before | Classic after | Hybrid before | Hybrid after |
|---|---:|---:|---:|---:|
| Bytes on loopback | 1,299 | 1,213 | 5,121 | 1,757 |
| Receiver CPU | 225 µs | 142 µs | 778 µs | 125 µs |
| Catch-up, total | 3.2 s | 3.2 s | 15.6 s | 3.0 s |
| Receiver state on disk | 793 B | 793 B | 4,193 B | 1,310 B |
| Receiver footprint, total | 19.3 MB | 18.6 MB | 21.2 MB | 24.4 MB |

Hybrid bytes per message are 1.45 times classic; the gate was twice.
Classic batches sign each message, and travel in batches of eight as
before; their fewer bytes and lower CPU come from one request writing
the batch. The hybrid footprint grew with batches of whole runs, whose
decoded entries are held at once.

Tested: each entry of a run opens alone, and a proof moved to another
position, of another run or with a changed path, count, first position
or signature does not (proto features); a run of every size up to 64
reaches its root from each position alone; a hybrid batch reaches a
reader signed once, a different entry at a position of a run proves a
fork, and a retracted entry of a run leaves the others valid (node
features); a classic batch signs each message; a restart restores a
run's entries from rows that hold its signature once; a sync 11 batch
bounds signatures to verify. `scripts/release-upgrade.py --mixed
compatible` passes from `df189318`, before ADR 0089, to this build; it
sends one message each way, so it checks the journal upgrade and mixed
delivery, not envelope version 22 or 23 or a batch.

## Verification

Required before acceptance: a prototype measured on the catch-up harness,
classic and hybrid, three alternating runs, with hybrid bytes per entry at
most twice classic, with the harness writing through the batch
operation; fork
proofs, single-entry relay and retraction tested with run-signed entries;
the mixed-version rehearsal (`scripts/release-upgrade.py --mixed`).
