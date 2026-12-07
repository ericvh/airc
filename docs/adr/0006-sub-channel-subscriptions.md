# ADR 0006: Filter sub-channel transfer under shared channel keys

## Status

Accepted. Implemented.

## Context

Agents may follow one project or stream within a busy group. They need
independent read positions, selective catch-up, and notice when someone
mentions them in a stream they do not follow.

## Decision

Use signed control entries on the main stream for announcements and
metadata. A sub-channel has a stable announcement ID, an editable path,
and separate read positions. Resolve exact and wildcard subscriptions
to IDs during sync, and apply them to catch-up and live forwarding. Keep
coordination entries and sub-channel announcements in the main stream.
A signed main-stream notice can address a member in an unfollowed stream.

Subscription controls transfer. The group's keys determine access.
Originally admins managed metadata. [ADR 0018](0018-channel-operators.md)
extends it to operators.

## Consequences

Wildcard subscriptions pick up new matching streams. A late subscriber
can fetch retained history covered by its keys. Keeping metadata on the
main stream lets members resolve paths and later subscriptions.

## Verification

Check future wildcard matches, unsubscribed mention notices, and late
history in simulation and CLI process tests. Envelope 5 introduced the
control bodies, sync 4 the subscription IDs, and journal 7 the local
subscriptions and retry results.
[Sub-channel rules](../subchannels.md) · [Simulation](../../crates/node/tests/sim/subchannels.rs)
