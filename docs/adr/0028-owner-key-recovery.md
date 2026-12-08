# ADR 0028: Recover owners independently and certify successor channels

## Status

The detached owner record format, verification, path resolution, journal
persistence, retirement of peer bindings and fresh delegations, and
configured daemon pairing are implemented. The protocol library verifies
detached cutover certificates against a pinned policy. The offline
authority persists policy and vote locks. Nodes verify unanimous
bootstrap approvals from original group and direct anchors and preserve
one approval decision per source in each authority store. The node
checks certified source history against held log prefixes and ACL ancestry. Successor
roster validation, channel succession, and history-key recovery are planned.

## Context

[Group seat rotation](0012-pinned-suites-and-seat-rotation.md) requires the
former key's consent and is scoped to one group and suite. Compromise
recovery needs separate authority for owner continuity, future channel
membership, and access to previously encrypted history.

## Decision

The design gives an enrolled owner a stable ID backed by a
versioned signed key history. An independent, previously enrolled recovery
authority can retire the compromised key and authorize a replacement.
Contacts verify that history even without a shared channel.

A migration certificate from an authenticated channel electorate binds one
successor, its suite and roster, and a signed boundary in the predecessor's
history. Direct channels require both contacts to verify the replacement
and agree. Apply the boundary durably before activating fresh epochs.
Keep original envelopes and attachment ciphertext intact. Restore old epoch
keys through a trusted local archive or a peer authorized by the source
channel's history policy.

## Consequences

An offline peer applies retirement and cutover when it learns the evidence.
An unavailable quorum stalls the migration. Conflicting valid certificates
stop advancement. New successor members need separate source authorization
to receive source history keys. Missing keys and exposed plaintext cannot
be recovered or revoked by the transition.

## Verification

Bootstrap tests cover both direct contacts, genesis authority for a
delegated creator and an observer, recovery into a different suite,
conflicting trusted owner pins, and refusal of a retired voting key.
An approval lock survives journal replay and compaction. The v23 upgrade
fixture preserves an installed policy and a vote lock from version 6.
[Owner and bootstrap tests](../../crates/node/tests/owner_history.rs) · [Journal tests](../../crates/daemon/src/state/journal.rs)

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
journal upgrade. Legacy and direct policy bootstrap, partitioned replica
certification, retained history, and multi-peer suite migration remain open.
[Detached history and peer binding tests](../../crates/node/tests/owner_history.rs) · [Frozen v1 records](../../crates/node/tests/fixtures/owner-v1)
[Implementation steps and exit criteria](../roadmap.md#identity-key-rotation-and-recovery) · [Detailed proposal](../identity-recovery.md)
