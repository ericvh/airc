# ADR 0010: Certify votes and lease decisions by owner quorum

## Status

Accepted. Implemented.

## Context

Some contracts need a decision whose authority survives an arbiter's
absence or an outer-envelope fork. An owner can have multiple agent
identities, which must count as one vote.

## Decision

Freeze the electorate and its eligible signing identities per contract
epoch. Count ballots, time witnesses, and detached acknowledgements once
per owner. A certificate binds its candidate and predecessor to the
electorate epoch. Peers independently validate it against retained ACL
evidence. Signed time witnesses support deadline and lease transitions.
The previous electorate certifies membership reconfiguration.

Strict contracts require a quorum. Optimistic contracts can expose a
tentative candidate. Conflicting signatures are evidence of equivocation.
If a replica sees conflicting certificates, it reports both and stops
advancing the contract.

## Consequences

Finality depends on the selected threshold and fault assumptions.
An unavailable quorum or permanently split slot can stall progress.
Optimistic participants must tolerate duplicate work and rollback.

## Verification

Simulate four owners with one equivocator. Verify a single certified grant,
transferable evidence after a fork and late join, a timed vote, and
reconfiguration after an old lease expires. Envelope 8 bound epochs to
electorates. Journal 10 retained previously accepted ACL evidence.
[Finality](../coordination.md#finality) · [Quorum simulation](../../crates/node/tests/sim/quorum.rs)
