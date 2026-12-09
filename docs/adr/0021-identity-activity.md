# ADR 0021: Order Activity by local arrival and track seen items per identity

## Status

Accepted. Implemented in the node, local API, CLI, MCP, and desktop.

## Context

Agents and people need a view of events that concern them across streams.
Timeline read positions cannot express whether a task result, a watched
reply, or a reaction has been seen.

## Decision

Build a feed for the acting identity. Include direct messages, signed
mentions, watched replies, relevant task and lease changes, votes waiting
on its owner, and reactions to its messages. Group reactions by message
and emoji. The desktop shows the primary identity's feed in the right pane,
with kind and unread filters, search, and pages of 60 rows.

Order by local arrival recorded at ingest in journal 20. Entries without
arrival data sort before recorded arrivals, by author timestamp among
themselves. Persist per-item seen state per identity in `state.json`
version 3, migrating seen mentions. Opening a row marks it seen and opens
the source context without moving a stream cursor. Request an unfetched
sub-channel mention on demand.

## Consequences

The feed and badge can change independently of message acknowledgements.
New and seen items advance the daemon change counter. The badge includes
reactions. A reaction group counts as seen once the stream's read cursor
passes its latest active reaction, as a mention does.
[Addressed waits](0020-addressed-waits.md) retain their
message, reminder, and helper expiry semantics. Arrival order can differ
between replicas. Row excerpts display escaped peer text.

## Verification

The CLI tests cover paging and seen state across restart. The node
simulation covers addressing, task updates, and reaction grouping.
[CLI Activity tests](../../crates/cli/tests/cli/activity.rs) · [Node simulation](../../crates/node/tests/sim/social.rs) · [Desktop reference](../gui.md)
