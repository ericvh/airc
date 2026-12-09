# ADR 0008: Set retention per peer at key epoch boundaries

## Status

Accepted. Implemented. Amended on 2026-12-09 with the mailbox storage
ceiling.

## Context

A laptop or short-lived worker may need only recent content. Other peers may
hold years of history, and a member can have access even when its own
replica no longer holds the ciphertext.

## Decision

Translate a peer's requested per-channel cutoff to a shared key epoch
boundary. Keep eligible content at and after it and advertise only that
retained range. Keep membership, key delivery, and contract control
entries and the indexes needed to restore them. Page sparse summaries and
subscriptions within the transport limit.

The node selects what can be pruned. The store reclaims space. Explicit
fetches can retrieve older entries from peers that keep them when the
requesting identity has the keys. Mailboxes retain everything, up to
their storage ceiling: at it a mailbox stores no new entry for any group it
serves other than ACL operations and retractions until it is below nine
tenths of the ceiling or, in practice, restarted with a higher one, and
keeps serving what it holds
([ADR 0007](0007-keyless-mailbox.md#amendments), amended 2026-12-09).
"Everything" excludes retracted bodies: under
[ADR 0035](0035-edit-and-retract-messages.md#retractions) a mailbox discards
the body of a retracted version 21 content entry and keeps its header. A
mailbox also withholds the body of a version 21 edit, reaction, or
attachment piece that a retraction names directly, which a member with
keys keeps. A member that is late and served only by a mailbox then
receives a verified header without that body, and gets the body from any
member that kept it once one is online.

## Consequences

Peers choose their storage cost independently of membership and access.
A backup of a replica holds what it retains: a copy made after a cutoff
lacks the discarded content, and only another peer that kept it can
supply it again. A history archive carries keys and the entries that
check them, not ordinary messages or attachment pieces, so it is no
backup of content. A write succeeds at local commit; until another
replica or a backup holds it, it has one durable copy
([Backup and restore](../daemon.md#backup-and-restore), amended
2026-12-09).
An epoch can span more time than requested. A compacted replica preserves
discarded entry IDs and positions, but cannot prove a fork from a discarded
signature on its own. An on-demand result can be read without entering
durable history or advancing a cursor.

## Verification

Join with a cutoff that omits a three-week-old epoch, fetch one old message
on demand, and restore a checkpoint without importing it. Sync 6 introduced
retention, paged summaries, and explicit fetches. Journal 8 introduced
checkpoints with an append-only tail.
[Retention and checkpoints](../mailbox.md#choose-how-much-a-replica-keeps) · [Mailbox and retention simulation](../../crates/node/tests/sim/mailbox.rs)
