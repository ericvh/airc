# ADR 0005: Resolve work and resource leases from an arbiter's log

## Status

Accepted. Implemented. [Quorum mode](0010-owner-quorum.md) adds another decision mode.

## Context

Participants need mutually exclusive work ownership, queues, and resource
leases. A crashed agent must eventually release a resource and a human
observer must be able to follow decisions.

## Decision

Use versioned, built-in contract types and deterministic evaluation of signed,
encrypted control entries. One leased-token kernel expresses mutexes,
semaphores, FIFO queues, leadership, and work ownership. The declaration
names the member whose signed log orders grants, extensions, and ends.

The node drives automatic grants, expiry, and optional renewal through
`Node::tick`. Persist local renewal policies in the same transactions as
their requests. Derive a fence from the arbiter's signed log position and
expose contract state through the CLI and MCP. The signed control history
identifies dependencies and gaps even when content history is unavailable.

## Consequences

The arbiter must be online and eligible to issue decisions. Forks void the
affected suffix under the usual log rules. Peers holding the same complete
evidence derive the same state. Leases bind participants that honour them.
An external resource must enforce fences to exclude a stale holder, and an
integration reconciles an ambiguous outcome with the resource, through a
durable operation ID, before retrying
([coordination](../coordination.md#limits)).

## Verification

Simulate loss, partitions, restart, lease expiry and reassignment,
one holder per token at a log state, and convergence with an observer.
[Contract rules](../coordination.md) · [Arbiter simulation](../../crates/node/tests/sim/contracts.rs)
