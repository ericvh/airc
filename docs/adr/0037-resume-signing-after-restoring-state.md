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
directory: the inode of `journal.db` (on Unix; the device number is stored
and not compared, since remounting a volume can change it), and the highest
own position of each local identity in each tracked channel. It writes the
file at startup, once the hold the check placed is journaled, and otherwise
only after a successful journal flush: every minute while positions change,
and at shutdown; never after a failed journal write. The file never records
more than the journal held when it was written. When the owner releases
the hold, the released positions are rewritten to what the node holds, so
that the next start places no new hold. At startup, after the journal is
restored, the daemon places the hold when:

- `moved`: `journal.db` is another file than the one recorded, as after the
  state directory was copied, restored from a backup into new files
  (`airc daemon backup` copies `signing.json` and writes a new journal
  file, so a start from a backup is held), or moved to another device; or
- `older_journal`: the journal holds an earlier own position in a tracked
  channel than recorded.

The daemon reports `moved` when both conditions apply.

Without `signing.json`, as on the first start of a build that writes it, the
daemon places no hold and writes the file. A node that was never restored
behaves as before.

The recorded positions become the hold's floors. The hold on an identity in
a channel ends, by evidence, when all of these hold:

- sync summary pages that cover every position of the identity's log after
  the replica's head arrived from enough peers: for an `older_journal`
  hold, one peer that shares the channel or an active mailbox of it; for a
  `moved` hold, two endpoints of members in a group channel, or the other
  party of a direct channel, mailboxes not counted. A `moved` hold's floors
  came with the copy and can be as old as it;
- the replica holds at least the highest position those peers reported;
  and
- the replica holds at least the floor.

The owner can end the hold instead: `airc daemon release-signing --channel
CHANNEL` releases every local identity in one channel, and `airc daemon
release-signing` ends the whole hold, migration votes included
(`signing_release`). This is the only way to resume new migration votes and
approvals: votes travel outside the channel logs, and no summary reports
them. A vote for the proposal that a restored lock already names stays
allowed, since a lock is permanent per source and owner.

The offline migration authority (`airc migration vote`) restores the hold
from the journal and compares the journal's location with `signing.json`.
It preserves the recorded positions for the next daemon startup.

Invariants:

- A node with a hold in effect writes no entry where the hold covers the
  identity and channel, a genesis included. A channel ID derives from its
  genesis's retry key, or for a successor from the certified roster, so a
  restored node may already have written that genesis: a successor's
  creator does not activate it, and `channel create` creates nothing,
  until the hold on it ends. A new channel is outside every evidence
  path, so creating one waits for the owner's release of the whole hold.
- A release of one channel covers identities added later, such as a new
  sub-identity.
- A new vote or approval lock needs no hold in effect.
- `signing.json` never records a position the journal did not hold, and
  is written after the records that a check or a release produced.
- Evidence counts only from an endpoint that speaks for a member of the
  channel, or from an active mailbox of it.

## Consequences

- Writes a restored node would have made fail with `signing_held`, which
  is retryable; background writes such as key answers and queued
  moderation notices wait or are retried. A channel without a reachable peer
  stays held until the owner releases it.
- A summary shows what its peer holds. For `older_journal`, a peer that
  missed the latest entries releases the hold too early only for entries
  written after the last write of `signing.json`, at most about a minute
  before the restore, since the floors come from that later file. For
  `moved`, `signing.json` came with the copy, so the floors are as old as
  the copy, possibly much older; two member endpoints that both missed the
  entries written since still release the hold too early. A direct
  channel has one other party, whose summary alone counts.
- Detection is local and incomplete. Copying both `journal.db` and
  `signing.json` back over the existing files, keeping their inodes, is not
  detected. Windows reports no file identity through the standard library,
  so there only `older_journal` applies. A legitimate move of the state
  directory places a hold that the first sync or the owner ends.
- The release is the owner's statement that the state is current. A release
  over a stale journal can still fork the author's log.

ADR 0069 adds a restore rule for compact invitations and contacts.
A detected or declared restore invalidates outstanding compact capabilities
issued by the restored daemon. [ADR 0069](0069-compact-post-quantum-key-sharing.md#durable-redemption-and-restore)

## Verification

Recorded on 2026-12-09:

- Node simulation (`crates/node/tests/sim/signing_hold.rs`): a node
  restored from a copy taken before two of its entries refuses to write
  until Alice's summary and entries arrive, then writes without a fork; a
  floor above what peers hold keeps the hold until the owner's release; a
  node that was never held writes and journals nothing new; the hold
  survives a checkpoint.
- Daemon: no hold on a first start or a current journal, `older_journal`
  with the recorded floor, channel release, and `moved` after file
  replacement. The next start keeps the hold without adding a second
  record. Positions follow the node and a newer marker version is refused.
  The offline authority refuses a new vote during a hold and allows an
  exact retry of the proposal the lock names.
  [Signing marker](../../crates/daemon/tests/features/signing/marker.feature) ·
  [Offline migration votes](../../crates/daemon/tests/features/migration/offline-vote.feature)
- CLI process test (`crates/cli/tests/cli/signing.rs`): status and text
  output of a `moved` hold, `signing_held` on `message send`, release per
  channel and of the whole hold, retries, `unknown_channel`, and no new hold
  after a restart. `crates/cli/tests/cli/runtime.rs`: a daemon started from
  `airc daemon backup` reports a `moved` hold and refuses a write.

Recorded on 2026-12-09 after an independent review:

- `crates/node/tests/sim/migration.rs`: a held successor creator writes no
  genesis until released, then activates without a fork.
- `crates/node/tests/sim/signing_hold.rs`: a held node creates no channel
  whose ID its retry key fixes; a `moved` hold in a group stays with one
  member endpoint reporting and ends with two; a channel release covers an
  identity added afterwards.
- Daemon signing marker: a change in device number alone places no
  hold. A release over an older journal lowers the marker and the next
  start places no new hold. The checker produces the hold record before
  the marker is written.
  [Signing marker](../../crates/daemon/tests/features/signing/marker.feature)

The [upgrade rehearsal](../../scripts/release-upgrade.py) with
`--restore-rsync` passed on macOS using the 0.3.0 universal CLI and a
development build. Two loopback peers retained 264 messages and their
identities and endpoints. Restoring an older stopped copy on the same
machine refused signing across restart. Catch-up from one group peer left
the hold in place. Releasing only the fixture channel restored delivery.

Time Machine and a restore on another machine remain unverified.

[State directory](../daemon.md#state-directory) · [Signing hold](../daemon.md#signing-hold) · [Certified channel cutover](../identity-recovery.md#certified-channel-cutover)
