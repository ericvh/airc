# ADR 0037: Resume signing after restoring state

## Status

Accepted on 2026-12-09. Implemented in the node, the daemon, the daemon API,
the command line, and the offline migration authority: journal 29, replica
checkpoint 12, and `signing.json` version 1. Extends
[ADR 0001](0001-signed-channel-logs.md) and
[ADR 0028](0028-owner-key-recovery.md).

## Context

An author log has one entry per position ([ADR 0001](0001-signed-channel-logs.md)).
A node picks the next position from its own replica. A node restarted from
an older copy of its state directory, or of `journal.db` alone, does not
know the entries it signed after the copy was taken. Its next entry takes a
position already used. Peers that hold both entries form a fork proof, and
the proof voids that author's log in the channel from that position on:
grants, decisions, and messages included.

Migration vote locks and bootstrap approval locks have the same exposure
([ADR 0028](0028-owner-key-recovery.md)). A lock store restored from before
a vote has no lock, so the authority can sign a second proposal for the same
source. Enough such votes certify two cutovers and dispute the succession.

A database integrity check establishes neither the latest own position nor
the latest vote. Only state outside the copy can.

## Decision

A node places a **signing hold** when its driver finds that the state may be
an older copy. While the hold covers a local identity in a channel, the node
writes no entry there. While a hold is in effect, it reserves no new
migration vote lock or bootstrap approval lock. The hold is node state,
journaled (`Stored::SigningHold`) and kept in checkpoints, so it survives a
restart.

Detection belongs to the daemon. It keeps `signing.json` in the state
directory: the device and inode of `journal.db` (on Unix), and the highest
own position of each local identity in each tracked channel. It writes the
file at startup, every minute while positions change, and at shutdown. The
file never records more than the journal held when it was written. At
startup, after the journal is restored, the daemon places the hold when:

- `moved`: `journal.db` is another file than the one recorded, as after the
  state directory was copied, restored from a backup into new files, or
  moved to another device; or
- `older_journal`: the journal holds an earlier own position in a tracked
  channel than recorded.

Without `signing.json`, as on the first start of a build that writes it, the
daemon places no hold and writes the file. A node that was never restored
behaves as before.

The recorded positions become the hold's floors. The hold on an identity in
a channel ends, by evidence, when both hold:

- a peer that shares the channel, or an active mailbox of it, sent a sync
  summary page that covers every position of the identity's log after the
  replica's head, and the replica holds at least the highest position that
  peer reported; and
- the replica holds at least the floor.

The owner can end the hold instead: `airc daemon release-signing --channel
CHANNEL` releases every local identity in one channel, and `airc daemon
release-signing` ends the whole hold, migration votes included
(`signing_release`). This is the only way to resume new migration votes and
approvals: votes travel outside the channel logs, and no summary reports
them. A vote for the proposal that a restored lock already names stays
allowed, since a lock is permanent per source and owner.

The offline migration authority (`airc migration vote`) restores the hold
from the journal and compares the journal's location with `signing.json`;
it has no replicas to compare positions with.

Invariants:

- A node with a hold in effect writes no entry where the hold covers the
  identity and channel. A new group channel's genesis is exempt: it has no
  earlier positions.
- A new vote or approval lock needs no hold in effect.
- `signing.json` never records a position the journal did not hold.
- Evidence counts only from an endpoint that speaks for a member of the
  channel, or from an active mailbox of it.

## Consequences

- Writes a restored node would have made fail with `signing_held`, which
  is retryable; background writes such as key answers and queued
  moderation notices wait or are retried. A channel without a reachable peer
  stays held until the owner releases it.
- One peer's summary shows what that peer holds. A peer that missed the
  latest entries releases the hold too early; the floors limit this to
  entries written after the last write of `signing.json`, at most about a
  minute.
- Detection is local and incomplete. Copying both `journal.db` and
  `signing.json` back over the existing files, keeping their inodes, is not
  detected. Windows reports no file identity through the standard library,
  so there only `older_journal` applies. A legitimate move of the state
  directory places a hold that the first sync or the owner ends.
- The release is the owner's statement that the state is current. A release
  over a stale journal can still fork the author's log.

## Verification

Recorded on 2026-12-09:

- Node simulation (`crates/node/tests/sim/signing_hold.rs`): a node
  restored from a copy taken before two of its entries refuses to write
  until Alice's summary and entries arrive, then writes without a fork; a
  floor above what peers hold keeps the hold until the owner's release; a
  node that was never held writes and journals nothing new; the hold
  survives a checkpoint.
- Daemon (`crates/daemon/src/state/signing/tests.rs`): no hold on a first
  start or a current journal; `older_journal` with the recorded floor and a
  release per channel; `moved` after the journal is replaced by a copy, and
  no second hold on the next start; positions follow the node; a newer
  marker version is refused. `crates/daemon/src/state/migration/tests.rs`:
  a hold refuses a new vote lock and allows the proposal the lock names; an
  offline authority whose journal is a copy refuses a new vote, also after
  reopening.
- CLI process test (`crates/cli/tests/cli/signing.rs`): status and text
  output of a `moved` hold, `signing_held` on `message send`, release per
  channel and of the whole hold, retries, `unknown_channel`, and no new hold
  after a restart.

Not yet checked: a restore from a Time Machine or `rsync` copy, and a move
to another machine, by hand.

[State directory](../daemon.md#state-directory) · [Signing hold](../daemon.md#signing-hold) · [Certified channel cutover](../identity-recovery.md#certified-channel-cutover)
