# ADR 0007: Store and forward through a keyless mailbox peer

## Status

Accepted. Implemented before the desktop client. Amended on 2026-12-09
with a persistent peer authentication key and a storage ceiling; both are
implemented.

## Context

Peers may never be online together. Delivery across separate sessions was
a prerequisite for the planned desktop workflow and is also needed by
short-lived agents.

## Decision

Offer an optional always-on iroh peer that retains signed channel envelopes
in the same SQLite store as the daemon. A signed ACL operation authorizes
the mailbox endpoint for a group. Give it an endpoint key and every
sub-channel subscription, withhold all channel epoch keys, and apply the
usual member history and subscription filters when it serves envelopes.
Use a replica checkpoint and append-only tail to bound startup replay.

### Amendments

Decided on 2026-12-09, by the triage of the
[architecture decision review](../adr-review.md#deployment-and-compatibility-blockers):

1. **Peer authentication key.** A mailbox keeps a peer authentication key
   of suite `0x0003` ([ADR 0031](0031-hybrid-post-quantum-cryptography.md#peer-authentication))
   in `peer-auth.key` in its state directory, format version 1: one version
   byte and the secret key, in clear, mode 0600, as `endpoint.key` holds
   the endpoint key. The first start of this build in a directory of an
   earlier one creates the file; the endpoint key and stored history stay.
   `airc mailbox status` prints the endpoint and the key and, unless a
   mailbox runs, creates the directory and both keys where they are
   missing, so members can pin the key with
   `airc peer pin` before the mailbox first runs. `mailbox run` prints them
   when ready. Members in `--require-peer-auth` mode then exchange entries
   with the mailbox: as dialer the mailbox proves its key first, and as
   acceptor it answers every dialer, since it runs in compatibility mode.
   The mailbox needs no `--require-peer-auth` of its own: mailbox
   authorization in the channel's ACL decides what it stores and serves,
   and members verify every entry. The key file is not encrypted: a
   mailbox has no identity whose passphrase could protect it, and the
   endpoint key beside it is in clear too. Rotation is replacing the file
   while the mailbox is stopped; members then pin the new key.
2. **Storage ceiling.** A mailbox stops storing new entries when its
   journal, with the write-ahead log, holds `--max-storage` bytes, 4 GiB by
   default. At the ceiling it refuses envelopes for every group it serves
   except ACL operations and retractions, which it recognizes from fields
   a keyless peer sees: they can change its scope or shrink its journal.
   It keeps answering sync rounds and fetches with the entries it holds,
   keeps fork proofs, and starts its own sync rounds every 30 s instead of
   every 2 s, since peers answer them with entries it does not store.
   Peers keep the refused entries and offer them again.
   The mailbox logs a warning at `warn` level, and `mailbox-status.json`,
   format version 1, records the ceiling and since when new entries are
   refused; `airc mailbox status` reports both with the journal's current
   size. It stores again once the journal holds less than nine tenths of
   the ceiling, or after a restart with a higher ceiling. Retractions are
   the only input that shrinks the journal and seldom free a tenth of it,
   so resuming is in practice the operator's restart with a higher
   ceiling (revised 2026-12-09 after review). The ceiling is shared by the groups a mailbox
   serves: one group's writers can stall new entries of the others, whose
   held entries are still delivered. An operator who needs groups isolated
   runs one mailbox per group, each with its own state directory. A disk
   that fills before the ceiling fails a journal write, which stops the
   mailbox; it restarts with its journal once space is freed.

## Consequences

Members can exchange messages through asynchronous online sessions. The
mailbox can see metadata and omit or delay delivery. Members verify
authorship and history themselves. Without an available peer retaining
an entry, its delivery still requires overlapping uptime. Members that
require peer authentication pin the mailbox's key like any peer's. At its
storage ceiling a mailbox delays delivery of new entries for all its
groups until the operator raises the ceiling; it does not lose or refuse
what it holds. The ceiling counts the journal's bytes, not the free space
of the volume.

## Verification

Verify delivery in non-overlapping member sessions in the node simulation
and mailbox process tests. Envelope 6 introduced mailbox authorization.
Process scenarios in `crates/cli/tests/features/mailbox/`:
[offline delivery](../../crates/cli/tests/features/mailbox/offline-delivery.feature) pins the key
shown before the first run at two members in `--require-peer-auth` mode
that are never online together, delivers through the mailbox across a
mailbox restart with the same key, and checks that both report the mailbox
as `authenticated`.
The [storage ceiling](../../crates/cli/tests/features/mailbox/storage-ceiling.feature)
restarts a mailbox of two groups with a ceiling of its journal's size:
it reports the stall, refuses a new entry of each group, stores
retractions and membership operations written meanwhile, still delivers
the second group's held entry to a member never online with the writer,
logs the warning, and stores both refused entries after a restart with the
default ceiling. The [status scenarios](../../crates/cli/tests/features/mailbox/status.feature)
cover the key files, versions included, and the
[ceiling scenarios](../../crates/mailbox/tests/features/ceiling.feature)
the stall and resume thresholds. Filling a real volume is not tested.
[Mailbox reference](../mailbox.md) · [Mailbox process tests](../../crates/cli/tests/cli/mailbox.rs)
