# ADR 0028: Recover owners independently and certify successor channels

## Status

Accepted on 2026-12-09. Implemented. The detached owner record format, verification, path resolution, journal
persistence, retirement of peer bindings and fresh delegations, and
configured daemon pairing are implemented. Nodes verify migration
certificates against a pinned migration policy or the bootstrap approvals of
the original anchors, check the certified source history and successor
roster against their replica, apply cutovers durably, pass the evidence to
peers, start group successors, and deliver entitled history keys in the
successor. A node that applied a cutover serves source ciphertext inside the
boundary to entitled successor seats. History archives carry a holder's
source epoch keys to a recovered owner's new identity. The daemon API, command line,
and MCP expose owner enrollment, owner key rotation and recovery, recovery
policy changes, migration policy bootstrap, migration proposals, votes,
certificates, and conversation continuity. The desktop client lists a source
channel under its successor, shows the boundary, sends to the successor, and
offers pending resends. Migration between suites is implemented: group and
direct channels move from `0x0001` or `0x0002` to the hybrid suite `0x0003`,
and a node whose build lacks a successor suite authenticates the cutover and
reports it as a suite notice. Amended on 2026-12-09: a pending resend
publishes its attachments again in the successor
([ADR 0013](0013-encrypted-attachments.md)), and a node whose state may be
an older copy holds new votes and entries until it has evidence of its
latest position or the owner releases the hold
([ADR 0037](0037-resume-signing-after-restoring-state.md)).

## Context

[Seat rotation](0012-pinned-suites-and-seat-rotation.md) requires the
retired key's consent and is scoped to one group channel and suite.
Recovery from a compromised key needs separate authority for three things:
the owner's continuity, the membership of channels from now on, and access
to history that is already encrypted.

## Decision

An enrolled owner has a stable owner ID backed by a versioned, signed owner
key history. A recovery policy, enrolled before the compromise and
independent of the root key, can retire the compromised key and authorize a
replacement. Owner contacts verify that history without a shared channel,
through a pairing.

A migration certificate from an authenticated migration electorate binds
one successor channel, its suite and roster, and a signed boundary in the
source channel's history. In a direct channel both identities verify the
replacement and agree. A node applies the cutover durably before it
activates fresh epochs in the successor. Original envelopes and attachment
ciphertext stay intact. Source epoch keys are restored from a history
archive the owner trusts or from a peer that the source channel's history
access authorizes.

## Consequences

An offline node applies retirement and cutover when it learns the evidence.
An unavailable quorum stalls the migration. Two different valid
certificates for one source stop the succession. New successor members need
separate history access in the source to receive its epoch keys. Keys that
are lost and plaintext that was exposed are neither recovered nor revoked
by a migration.

## Verification

Bootstrap tests cover both direct contacts, genesis authority for a
delegated creator and an observer, recovery into a different suite,
conflicting trusted owner pins, and refusal of a retired voting key.
An approval lock survives journal replay and compaction. The v23 upgrade
fixture preserves an installed policy and a vote lock from version 6.
[Owner tests](../../crates/node/tests/owner_history.rs) · [Bootstrap tests](../../crates/node/tests/owner_migration.rs) · [Journal tests](../../crates/runtime/src/journal.rs)

Replica tests reconstruct a certified group boundary after retention and
restart, require both ACL heads after a simulated partition, and reject
missing direct log positions and epochs and known forked suffixes. Codec
tests check that the commitment binds the source and the exact ordered heads.
[Replica tests](../../crates/node/tests/sim/migration.rs) · [Codec tests](../../crates/proto/tests/migration.rs)

Detached history tests cover replay, conflicting ordinary and independent
successors, threshold changes, and recovery into a different operational
suite. Tests cover a reconnecting node completing an interrupted transfer
while the provider advances, fair scheduling across watches, and delivery
through an iroh relay with no shared channel. The daemon tests import an
independently signed recovery and restore its pin and routes on restart
despite a stale saved address. They verify that pairing-only endpoints
exchange only owner frames and stay out of discovery. Retirement tests
cover intermediate signers, grant retries, helper creation and renewal,
live and offline delegation adoption, and replay of grants after recovery.
Detached certificate tests cover incomplete quorums, duplicate authority,
statement substitution, independent pins, and mixed suites. Offline
signing tests require a committed lock before releasing a vote and cover
conflicting proposals, retired voters, restart, compaction, and v22
journal upgrade. Succession tests cover a direct channel migrating to the direct channel of
a recovered party after policy bootstrap by both original anchors, with
refused source writes, both parties reading the successor, the retired key
outside its first epoch, and peer delivery of source keys; a legacy group
bootstrap by creator and observer through a cutover that peers learn while
syncing; a replica partitioned from the cut that catches up, certifies, and
applies; an entry inside the boundary that arrives again after the cutover
and stays valid and readable, and an entry outside it that no replica passes
on; a device holding only a new key that is served the source, applies the
cutover, and checks keys delivered by a holder that applied retention; and
history archives: export, import without a cutover, refusal of foreign and
damaged archives, keys that open no envelope, reported missing epochs, and
import again on daemon start. A process test with six state directories
enrolls an owner with two recovery signers, recovers it onto a new state
directory, shows the retirement at a paired daemon, bootstraps a migration
policy from the original anchors, proposes, votes through migration
authorities, certifies, and applies a successor, reads across the boundary,
follows the successor on request, resends a pending entry once, and delivers
source history to the recovered identity. Desktop unit tests cover listing a
source under a tracked successor, a successor not yet tracked, a dispute, a
chain of successors, the boundary text, and routing a message to the
successor's main stream while refusing sub-channels and threads.

Suite migration tests move a group of four peers from `0x0001` and from
`0x0002` to `0x0003` while one peer is offline; it restarts from its journal
and joins the successor. A direct channel moves across a restart. Every peer
reads predecessor envelopes and an attachment with unchanged IDs and bytes,
and no source identity opens the successor's first epoch. A peer without the
successor suite authenticates the cutover, reports it, and joins after an
update. A substitute-suite roster or successor is refused. A process test
migrates a classic channel to `--suite hybrid` through the daemon.
[Suite migration tests](../../crates/node/tests/sim/suite_migration.rs)

Known limits: a device whose only peer in the source is its owner's retired
key does not learn the cutover from offers and applies the evidence files;
that retired key cannot deliver history keys to the new key, so a history
archive is needed; a direct channel whose two parties both rotated their
owner root keys stops syncing the source. See
[succession limits](../succession.md#limits).
[Succession tests](../../crates/node/tests/sim/migration.rs) · [Archive codec tests](../../crates/proto/tests/migration.rs) · [Archive process test](../../crates/cli/tests/cli/channels.rs) · [Recovery process test](../../crates/cli/tests/cli/recovery.rs)
[Detached history and peer binding tests](../../crates/node/tests/owner_history.rs) · [Frozen v1 records](../../crates/node/tests/fixtures/owner-v1)
[Implementation steps and exit criteria](../roadmap.md#identity-key-rotation-and-recovery) · [Detailed proposal](../identity-recovery.md)
