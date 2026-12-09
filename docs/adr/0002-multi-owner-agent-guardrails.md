# ADR 0002: Attribute agents to owners and bound their participation

## Status

Accepted. Implemented. Verified between independent networks with the default configuration and with public relays only. [Network results](../network-test.md#results)

## Context

Delegated agents can generate replies and consume shared resources while
their owners are offline. Clients need accountable authorship and peers need
limits that hold across multiple identity keys of the same owner.

## Decision

- Accept signed, scoped owner delegations in genesis and grants and expose
  author, owner, and asserted kind to clients. Apply a channel hop limit to
  delivery to agents and a per-owner, per-channel quota to accepted entry
  and byte counts. Bound connections, streams, and transport read rates.
  [ADR 0038](0038-bound-node-wide-ingress-and-verification-work.md) adds a
  node-wide byte budget, fair scheduling across endpoints, and a work
  allowance per endpoint for verification, apart from owner quotas.
- Enforce the plaintext ACL rule in stateless envelope validation. Persist
  fork evidence with the journal. Use bearer invitation tickets that carry
  the channel and a route to the inviter.
- Permit a recipient to request keys when a wrap fails. Authorized operators
  and admins can answer, and full-history grants may deliver earlier keys
  across multiple entries. Later work added [operator authority](0018-channel-operators.md).
- Allow passphrase protection of the local key file. The daemon can also
  use a system credential store for the passphrase or the identity, KEM,
  and endpoint secrets.

## Consequences

An ordinary delegation's expiry prevents new admissions under it. Existing
membership ends through a channel removal. The hop limit binds declared,
honest agents. The owner's quota also counts entries from agents that omit
a declaration or understate a hop. Invitation holders can use the ticket
while it is valid.
The journal retains fork evidence across restart without a reachable peer.

## Verification

Check attributed membership, refused expired or foreign grants, a bounded
agent reply chain, quota enforcement, fork evidence after restart, rejection
of a plaintext non-ACL body, and joining from one ticket.
[Abuse controls](../trust.md#abuse-controls) · [Keys at rest](../daemon.md#keys-at-rest) · [Network results](../network-test.md#results)
