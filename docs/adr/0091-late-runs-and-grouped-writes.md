# ADR 0091: Bring single writes into runs without delaying them

## Status

Proposed on 2026-12-14. Accepted on 2026-12-22, with the break for mixed
channels that writing single hybrid and post-quantum entries at envelope
version 23 brings: 0.4.0 cannot read that version, 0.5.0 reads it. Not
implemented.

## Context

[ADR 0090](0090-signed-runs.md) signs a run only over the entries that one
request writes, as `message_send_batch` does. A signing window was agreed
against on 2026-12-13: a client that waits for each reply before its next
write would form runs of one and wait out the window every time.

Most writes are one message per request: MCP `send`, the desktop
composer, and `airc message send` without `--batch`. Each such entry
carries its own signature. Messages from people, and from agents that
compose each message, are seconds apart, so a window short enough to
leave live delivery unaffected would still group none of them.

The figures in ADR 0090 compare the two forms on its catch-up harness,
with a hybrid member returning to 4,000 messages:

| Per hybrid message | Signed alone | In runs of 64 |
|---|---:|---:|
| Bytes on loopback | 5,121 | 1,757 |
| Receiver CPU | 778 µs | 125 µs |
| Receiver state on disk | 4,193 B | 1,310 B |

The 0.5.0 release figures come from batches. Traffic written one message
per request still costs about what the left column shows.

A member that is online when a message is written receives it in a push
of its own. That push carries the author's key (2,049 bytes for hybrid)
and the signature (3,413 bytes) beside about 600 bytes of header and
ciphertext. That makes about 6.1 KB per message to each peer, an estimate
that has not been measured.

The daemon handles each request as one node event. The event signs its
entries, records them in one journal transaction and then sends them, so
requests that arrive together get separate signatures, transactions and
frames ([ADR 0089, Remaining](0089-carry-text-not-overhead.md#remaining)).

Constraints:

- No write waits for a later write.
- Every entry stays verifiable alone. An entry's ID covers its header and
  not its proof, so it does not depend on how the entry was signed (ADR
  0090).
- A journal write precedes every send. A request is answered once the
  journal holds its entries.
- A node whose signing is held signs nothing
  ([ADR 0037](0037-resume-signing-after-restoring-state.md)).
- Entries written by earlier builds stay valid. A break for mixed
  channels needs agreement.

## Decision

Each single write still leaves at once, signed alone. Two mechanisms bring
single writes into runs: the node groups writes that arrive together, and
it later signs runs over entries it has already sent. The node decides how
entries are signed. The daemon decides which requests form one event.

- **Single writes in run form.** In a suite where a run of
  `MAX_RUN_ENTRIES` pays ([`run_pays`], hybrid and post-quantum), an entry whose body envelope version 23 holds is written
  at that version, even alone. That covers chat messages, reactions, blob
  chunks and revisions. A lone entry is a run of one, with the proof
  `RunProof { first: seq, count: 1, path: [], signature }`. The proof is a
  few bytes longer than a bare signature and costs the same to sign and
  verify. Classic channels keep the versions they use today.
- **Late run.** An author's node signs a run over consecutive entries of
  its own log in one channel. The entries must already have been written
  and sent, each as a run of one. The signature is the run signature of
  ADR 0090, over `(channel, author, first, count, root)`. The late run is
  `LateRun { channel, author, first, count, ids, signature }`, where `ids`
  are the entries' IDs in log order, and it is sent to the peers that may
  read the channel. A late run covers at most `MAX_RUN_ENTRIES` (64)
  entries. It covers only entries of version 23 that are each a run of
  one, and never an entry that is already in a longer run.
- **When.** The node signs a late run once 64 entries are waiting. It also
  signs one when at least `MIN_LATE_RUN_ENTRIES` (8) entries are waiting
  and the author has written nothing in the channel for `LATE_RUN_QUIET`
  (60 s). The time is checked against the entries' timestamps, so a
  restart keeps it. The two values are starting points for measurement.
  The node signs no late run while its signing is held.
- **Applying a late run.** A replica first drops, unverified, any late
  run that covers no entry it holds as a run of one, or that covers fewer
  than `MIN_LATE_RUN_ENTRIES` entries. Each entry held as a run of one
  therefore causes at most one late-run verification. The replica then
  builds the root from `ids` and checks the signature once. For each entry
  it holds at one of those positions, it checks that the entry's ID is the
  late run's ID at that position. If one differs, the replica refuses the
  late run whole and changes nothing. Otherwise it replaces each held
  entry's proof with the run proof. A covered entry keeps its ID, so it is
  the same entry: no fork, and no change to order, arrival, read state or
  events for clients. A retracted entry is covered like any other, and
  keeps its header with the new proof. A mailbox applies late runs as any
  replica does.
- **IDs travel with the late run.** A replica can apply a late run to the
  entries of it that it holds, even when it holds only some of them, for
  example when the late run overtakes one of its entries on the way.
- **Wire.** Sync 12 adds the late run to the envelope batch, beside run
  signatures. A node sends late runs only to a peer that has sent or
  advertised sync 12, and writes sync 11 to a peer whose version it does
  not know. A late run is pushed once, as an entry is. A replica that
  misses it keeps entries that are runs of one, which stay valid. Catch-up
  and relay serve each entry in the form the replica holds.
- **Storage.** A late run is a journal record, so it needs a new journal
  version, 42. Version 41 carries route hints
  ([ADR 0094](0094-route-hints-in-introduced-contacts.md)), decided on
  2026-12-22. Replay applies the record as receipt does. Afterwards, the
  entries' rows name the new run and hold their paths. The run row of each
  run of one is deleted along with the last row that names it. The upgrade
  from journal 41 changes no row.
- **Grouped writes.** A request may write entries while the node is
  handling another event. Such requests wait for that event to end and are
  then handled together as the next event, with at most as many entries
  as one batch request may write (`MAX_BATCH_MESSAGES`, 256). In that
  event, the node prepares the entries in the order the requests arrived. It signs consecutive entries
  of one author in one channel as runs, where runs pay. The journal records
  them all in one transaction, and the pushes to each peer share frames.
  Each request is written whole or not at all, and is answered with its
  own result once the journal holds its entries. An entry the protocol
  refuses fails only its own request, and the others are signed without
  it. A request that arrives while the node is idle is handled at once.
- **Order of work.** First, single writes in run form, and late runs in
  the node, the store and sync 12. Then grouped writes in the daemon.
  Then the measurements under [Verification](#verification).

Alternatives weighed:

- **A signing window**, which holds a write for a set time so that others
  can join it. It was agreed against in ADR 0090: a client that waits for
  each reply would form runs of one and wait out the window each time.
- **Answering before signing.** The node journals the unsigned header,
  replies with the ID, and signs within a window. The writer then waits
  for nothing, but readers wait out the window. After a crash, the journal
  would hold entries it cannot send until they are signed. Messages that
  are seconds apart would still form runs of one.
- **A late run without IDs** would save 48 bytes per entry. But a replica
  that lacks one entry of the run cannot build the root, and so applies
  nothing.
- **Keeping version 21 for single writes while a member may run 0.4.0.**
  The node cannot know every member's version: a member that is offline or
  has never connected would block late runs in that channel. 0.5.0 already
  asks for every member to be upgraded together.

[`run_pays`]: ../../crates/proto/src/run.rs

## Consequences

- Late runs give ordinary traffic the savings of runs on disk and in
  catch-up. Projected from ADR 0090's table, not measured: a hybrid
  message would take about 1.8 KB in catch-up instead of about 5.1 KB,
  and about 1.3 KB on disk instead of about 4.2 KB, on every replica that
  applies the late run.
- Live pushes do not change per entry: each still carries its own
  signature and its author's key. A late run adds `3,413 / count + 48`
  bytes per entry for each peer on sync 12. That is about 100 bytes at 64
  entries and about 490 at 8. Leaving the author's key out of a push to a
  peer that holds it is a separate change.
- The author signs once more per late run. Each replica verifies once
  more per late run: about 250 µs per hybrid run.
- Until its late run, a run of one stores its signature in a run row, one
  row more per entry than a version 21 entry needs.
- 0.4.0 cannot read single hybrid or post-quantum messages, reactions or
  edits from a build that writes them at version 23. 0.5.0 reads them, and
  keeps them as runs of one, because it does not receive late runs.
- Two replicas may hold one entry in different forms. Both forms verify
  and share an ID. Fork proofs keep their form.
- Grouped writes help only requests that arrive while the node is busy.
  A client that waits for each reply gains from late runs alone.
- Review the design in these cases:
  - Most late runs are short.
  - Most entries stay runs of one, through quiet periods or missed late
    runs.
  - Waiting for an event to end raises reply times of a lone client.

## Verification

Required before acceptance:

- **Catch-up measurement.** Use `scripts/measure-catch-up.py`, with an
  option still to be added that writes the backlog one message per
  request. Measure classic and hybrid against `781bbdfd` (0.5.0), with
  medians of three alternating runs. Hybrid bytes per message must be at
  most twice classic, ADR 0090's gate. Hybrid state on disk per message
  must also be at most twice classic.
- **Live measurement.** Keep a member online while the same backlog is
  written. It must receive at most 5% more bytes per message with late
  runs than without. Once the late runs arrive, it must hold at most
  twice classic state on disk.
- **Grouped writes measurement.** Use a harness, still to be added, with
  concurrent clients that each wait for their replies, under one identity
  and under several. Journal transactions and frames per message must
  fall. A lone client's median reply time must not rise.
- **Features.** Each of these needs a scenario:
  - A single hybrid write is a run of one at version 23, and a classic
    one keeps its version.
  - A late run of each size from `MIN_LATE_RUN_ENTRIES` to 64 applies to
    every held entry.
  - An entry a late run covers verifies alone and is relayed alone.
  - A late run whose ID at a held position differs is refused and changes
    nothing.
  - A late run that overtakes one of its entries applies to the entries
    held.
  - A late run is dropped unverified when it covers no entry held as a
    run of one.
  - A covered copy of a held entry is not a fork.
  - A retracted entry is covered and stays retracted.
  - Two covered entries at one position prove a fork.
  - No late run is signed while signing is held.
  - A restart restores the rows of covered entries.
  - A peer of sync 11 receives no late run.
  - Concurrent sends of one author form one run.
  - A refused message in a group fails only its own request.
  - The journal holds every grouped entry before any is sent.
- **Mixed versions.** `scripts/release-upgrade.py --mixed compatible`
  from 0.5.0 to this build, with single messages both ways.

Owning references: [protocol](../protocol.md) for sync and envelope
versions, and [store](../../crates/store/AGENTS.md) for journal versions.
