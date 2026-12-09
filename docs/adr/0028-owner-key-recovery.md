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
([ADR 0037](0037-resume-signing-after-restoring-state.md)). Amended again
on 2026-12-09 for the recovery blockers of the architecture decision
review (tier 2), as recorded under [Amendments](#amendments): multi-part
history archives, the unlock of split votes, contracts left in the source,
successor activation without the creator seat, the dispute procedure, and
the recovery prerequisites. No change makes an entry of an existing
channel unreadable or invalid.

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

### Amendments

Decided on 2026-12-09, by the triage of the
[architecture decision review](../adr-review.md#blockers-to-recovery):

1. **History archives in parts.** A history archive whose evidence does
   not fit the 4 MiB of one local API request is a manifest and ordered
   parts. The manifest, archive format version 2, seals the epoch keys to
   the recipient and binds the source, the recovery boundary (the applied
   cutover, if any), the recipient, the total size of the parts, and each
   part's commitment, in order, as the associated data of that sealing.
   Each part, at most 4 MiB, is checked on its own against its commitment,
   so an interrupted import resumes with the missing parts and reports
   them. A key is installed only once it opens a held source envelope of its
   epoch, as before. Single files keep format version 1 and stay readable.
   The bounds are 256 parts and 256 MiB. See
   [Multi-part archives](../succession.md#multi-part-archives).
2. **Unlock of split votes.** An abandonment of migration proposals,
   signed by every voter of the pinned policy, is a migration unlock. Each
   signature also covers the proposal the signer's store is locked to, and
   an unlock is refused when an abandoned proposal's declared votes and the
   policy's fault bound reach its threshold: that proposal may already be
   certifiable from earlier votes. A voter's store commits its abandonment
   before signing it and never votes for an abandoned proposal again. A
   node that holds the unlock refuses every certificate of an abandoned
   proposal and frees each vote lock that names one. Given the threshold
   check, every further vote such a certificate needs comes from a signer
   of the abandonment, so none forms while each honest voter keeps its
   store. A compromised voting key or a restored store can still complete
   one at a node that lacks the unlock; the unlock is therefore distributed
   before voting again. See [Split votes](../identity-recovery.md#split-votes).
3. **Contracts left in the source.** The roster check's contract rule
   covers arbiter and quorum contracts. Arbiter leases whose arbiter is
   gone, arbiter contracts with lost control entries, and split quorum
   slots have no path to a settled state, so a voter may accept that the
   source's contracts end at the boundary instead (`--leave-contracts`).
   Applying a cutover checks no contract, as before. See
   [Successor roster](../identity-recovery.md#successor-roster) and
   [ADR 0010](0010-owner-quorum.md).
4. **Activation without the creator seat.** The creator seat alone signs
   a group successor's genesis, whose hash is the successor ID the roster
   determines. Once the migration is certified, its node may write the
   genesis and the member grants before the cutover applies, under the
   retry keys activation uses, and export them as a successor activation;
   any node that applied the cutover starts the successor from it, if the
   file holds exactly the genesis and one grant per member seat as the
   roster certifies. No roster version is needed and version 1 rosters
   are unchanged. See
   [Activation without the creator seat](../succession.md#activation-without-the-creator-seat).
5. **Disputed successions.** Two valid certificates for one source keep
   the source closed and start no successor. The operator procedure is in
   [Durable application](../succession.md#durable-application). Future
   work, not implemented: a later certificate from a strict superset of the
   electorates of both, under a policy that names both disputed cutovers,
   could select one successor. It needs a new certificate field and a
   policy succession rule, and is not safe while the fault bound that
   allowed the dispute is exceeded.
6. **Prerequisites.** The conditions that recovery depends on are one
   checklist: [Recovery prerequisites](../identity-recovery.md#recovery-prerequisites).

## Consequences

An offline node applies retirement and cutover when it learns the evidence.
An unavailable quorum stalls the migration. Split votes stay locked until
every voter signs an abandonment. Two different valid certificates for one
source stop the succession; resolving them needs the operator procedure,
and automatic resolution is future work. A group successor starts only
from its creator seat, live or through an activation it prepared. New
successor members need separate history access in the source to receive
its epoch keys. Keys that are lost and plaintext that was exposed are
neither recovered nor revoked by a migration. Contracts are never
transferred to a successor.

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

Amendment tests: a node test exports a source whose evidence exceeds
4 MiB as a manifest and parts, stops the import after the first part,
restarts from the stored records, and completes it; codec tests bind the
manifest to its parts and refuse other versions; a process test writes an
archive in parts, imports it with a part missing, reports the gap, resumes,
and imports it again on restart. A simulation splits the votes of a
two-owner policy, refuses one vote and a lone certificate, unlocks both
locks with both abandonments, refuses a forged certificate of an abandoned
proposal, certifies and applies a third proposal once, refuses a late
unlock, and keeps the unlock through a checkpoint; another refuses an
unlock of a two-of-three policy whose abandoned proposal had two votes; a
daemon test keeps an
offline abandonment through restart and compaction; a process test runs
`migration abandon` and `migration unlock` between two daemons and
certifies once. Simulations refuse a proposal over an arbiter lease whose
arbiter is gone and over a waiting quorum request, and apply the cutover
with the contract left in the source. A simulation and a process test start
a group successor from the creator seat's activation while its node is
offline, and the creator seat writes nothing more when it returns; the
simulation refuses an activation without a valid certificate and a file
with a further grant. The
journal upgrade test reads a version 29 journal with a version 12
checkpoint.
[Archive tests](../../crates/node/tests/owner_migration.rs) · [Unlock, contract, and activation simulations](../../crates/node/tests/sim/migration.rs) · [Process tests](../../crates/cli/tests/cli/recovery.rs)

Known limits: a device whose only peer in the source is its owner's retired
key does not learn the cutover from offers and applies the evidence files;
that retired key cannot deliver history keys to the new key, so a history
archive is needed; a direct channel whose two parties both rotated their
owner root keys stops syncing the source. An activation larger than 4 MiB
(about 800 hybrid member seats) needs the creator seat online. See
[succession limits](../succession.md#limits).
[Succession tests](../../crates/node/tests/sim/migration.rs) · [Archive codec tests](../../crates/proto/tests/migration.rs) · [Archive process test](../../crates/cli/tests/cli/channels.rs) · [Recovery process test](../../crates/cli/tests/cli/recovery.rs)
[Detached history and peer binding tests](../../crates/node/tests/owner_history.rs) · [Frozen v1 records](../../crates/node/tests/fixtures/owner-v1)
[Implementation steps and exit criteria](../roadmap.md#identity-key-rotation-and-recovery) · [Detailed proposal](../identity-recovery.md)
