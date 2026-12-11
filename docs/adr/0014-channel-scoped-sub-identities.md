# ADR 0014: Delegate one group to short-lived sub-identities

## Status

Accepted. Implemented. [Process isolation](0029-helper-process-isolation.md)
is implemented and verified in three helper sandboxes; restricted OS accounts
and Windows remain unverified.

## Context

A member needs to admit helpers without elevated roles. Other participants
need one way to revoke the member and its helpers together.

## Decision

- A current member can issue one level of sub-delegation. Each helper
  belongs to one group, holds at most the issuer's role and at most
  `Writer`, and receives history from admission. A helper cannot delegate.
  The issuer can set initial sub-channel subscriptions.
- Admission has a mandatory end time. Genesis caps the lifetime and the
  active count per issuer, defaulting to one hour and eight helpers.
  The issuer can renew with a later sub-delegation without a new epoch.
  Expiry is enacted by a signed removal from a node with removal authority.
- Removing or rotating an issuer removes its helpers in the same step and
  epoch. Explicit dependent cutoffs preserve accepted entries. For a helper
  omitted from the cutoff list, entries that fail to acknowledge the removal
  become void.
- [An in-place demotion](0030-in-place-role-demotion.md) keeps helpers admitted
  and lowers any helper role above the issuer's new role.
- Keep helper keys and read positions in the generating daemon across
  restart. Enforce the acting helper's group and reserve shared controls
  for the primary identity.

## Consequences

Subscriptions affect transfer. The helper holds the channel keys wrapped
to it. A rate limit based on author-supplied times would be nondeterministic,
so the owner quota and active count bound usage. Expiry takes effect when a
node writes the removal. The desktop lists helpers as members and offers
creation, renewal, and removal through **Channel actions → Helpers…**.

## Verification

The process test gives a helper a ten-second lifetime. A second daemon
observes admission, checks that the issuer signed the removal at or after
expiry, and fetches the helper's earlier message. The issuer refuses further
writes in the expired identity and refuses to select it after restart. The
node simulation covers expiry and renewal with a controlled clock.
[Process test](../../crates/cli/tests/cli/identities.rs) · [Simulation](../../crates/node/tests/sim/subs.rs)

[Protocol](../protocol.md#sub-identities) · [Shared-daemon MCP setup](../mcp.md#helpers-on-a-shared-daemon)
