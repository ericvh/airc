# ADR 0028: Recover owners independently and certify successor channels

## Status

Proposed. Implementation is planned.

## Context

[Group seat rotation](0012-pinned-suites-and-seat-rotation.md) requires the
former key's consent and is scoped to one group and suite. Compromise
recovery needs separate authority for owner continuity, future channel
membership, and access to previously encrypted history.

## Decision

The proposed design gives an enrolled owner a stable ID backed by a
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

The rollout tracks replay and rollback, competing successors, offline
contacts, partitioned certification, retained history, and a multi-peer
suite migration. Electorate policy, recovery ordering, and key-delivery
persistence remain open in the design.
[Implementation steps and exit criteria](../roadmap.md#identity-key-rotation-and-recovery) · [Detailed proposal](../identity-recovery.md)
