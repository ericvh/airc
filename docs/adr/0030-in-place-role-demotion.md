# ADR 0030: Demote channel members in place

## Status

Accepted on 2026-12-07. Implemented in envelope 18 and journal 22.

## Context

The original operator rules lowered a role through revocation and readmission.
Revocation also removed helpers and excluded their keys from the next epoch.
Reducing write or administrative authority can preserve the member's reading
access and its existing helper admissions.

## Decision

A signed `Demote` ACL entry names the member, its current admission, the lower
role, and cutoffs on the member's log and each helper whose role is lowered.
Admins can demote other non-permanent members. Operators can demote ordinary,
non-permanent members. Helper roles above the new issuer role are lowered
to it. The operation keeps admission, history access, epoch keys, and helper
expiry. Later promotion of the issuer leaves each helper at its reduced role.

Replicas keep entries at or before each signed cutoff. Beyond it, membership
operations must acknowledge the demotion. Other entries that cite the old
membership are capped at the lower role. Concurrent grants must acknowledge
the demotion to restore authority. A competing rotation uses the same cutoff.
The admission reference confines the operation to the intended membership.

## Consequences

An offline identity can have unacknowledged membership operations or writes
beyond the permissions of its new role. They stay in the signed log for
replication and chain verification and are void in the resolved history.
History within the cutoff retains its signed bytes, encryption, and access.

Demotions use envelope 18. Other newly authored entries use envelope 17.
An envelope-17 peer needs an upgrade to apply the demotion and its descendants.
Journal 22 upgrades supported journals from versions 17 through 21.
The version-21 upgrade preserves existing checkpoint and tail bytes.

## Verification

Tests cover arrival order and concurrent promotion, offline helper writes and
checkpoint restart, envelope and journal upgrades, and the desktop dialog.
[ACL](../../crates/node/src/acl/tests.rs) · [Simulation](../../crates/node/tests/sim/subs.rs)
· [Envelope](../../crates/proto/tests/protocol.rs) · [Journal](../../crates/daemon/src/state/journal.rs)
· [Desktop](../../crates/gui/src/app/tests/administration.rs)

[Membership protocol](../protocol.md#membership) · [Upgrade policy](0017-versioned-upgrades.md)
