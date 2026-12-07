# ADR 0007: Store and forward through a keyless mailbox peer

## Status

Accepted. Implemented before the desktop client.

## Context

Peers may never be online together. Delivery across separate sessions was
a prerequisite for the planned desktop workflow and is also needed by
short-lived agents.

## Decision

Offer an optional always-on iroh peer that retains signed channel envelopes
in the same SQLite store as the daemon. A signed ACL operation authorizes
the mailbox endpoint for a group. Give it an endpoint key and every
sub-channel subscription, withhold all channel epoch keys, and apply the
usual member history and subscription filters when it serves envelopes.
Use a replica checkpoint and append-only tail to bound startup replay.

## Consequences

Members can exchange messages through asynchronous online sessions. The
mailbox can see metadata and omit or delay delivery. Members verify
authorship and history themselves. Without an available peer retaining
an entry, its delivery still requires overlapping uptime.

## Verification

Verify delivery in non-overlapping member sessions in the node simulation
and mailbox process tests. Envelope 6 introduced mailbox authorization.
[Mailbox reference](../mailbox.md) · [Mailbox process tests](../../crates/cli/tests/cli/mailbox.rs)
