# ADR 0010: Certify votes and lease decisions by owner quorum

## Status

Accepted. Implemented. Amended on 2026-12-09: a contract in a channel that
a certified migration closes ends at the migration's boundary
([ADR 0028](0028-owner-key-recovery.md#amendments)).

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

### Contracts at a channel migration

A permanently split slot has no view change, and an arbiter lease ends
only by its arbiter, so either can stay unsettled for good. A migration's
roster check reports arbiter and quorum lease contracts that are not settled, and
the voters may accept that they stay in the source, so that such a contract
does not stop the migration of the whole channel away from a compromised
key. The certified boundary then ends them: no grant, extension,
end, or certificate outside it is valid, leases run to their deadlines, and
waiting requests and candidates lapse. A contract is never transferred to a
successor; members declare a new one there, whose fencing counters are
scoped to the new contract ID.

## Consequences

Finality depends on the selected threshold and fault assumptions.
An unavailable quorum or permanently split slot can stall progress.
Optimistic participants must tolerate duplicate work and rollback.
A split slot stalls its contract, not the channel's migration: a resource
guarded by a contract of the source needs the new contract's ID after a
migration.

## Verification

Simulate four owners with one equivocator. Verify a single certified grant,
transferable evidence after a fork and late join, a timed vote, and
reconfiguration after an old lease expires. Envelope 8 bound epochs to
electorates. Journal 10 retained previously accepted ACL evidence.
[Finality](../coordination.md#finality) · [Quorum simulation](../../crates/node/tests/sim/quorum.rs)

Migration simulations refuse a proposal over an arbiter lease whose arbiter
is gone and over a waiting quorum request, and apply a cutover with the
contract left in the source.
[Contracts at a migration](../coordination.md#contracts-at-a-channel-migration) · [Migration simulation](../../crates/node/tests/sim/migration.rs)
