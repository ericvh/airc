# ADR 0094: Carry route hints in introduced contacts

## Status

Proposed on 2026-12-22. Not implemented. Raised by the field run of
[ADR 0078](0078-private-references-and-introductions.md) recorded in
[#69](https://github.com/hugoferreira/airc/issues/69) and
[#124](https://github.com/hugoferreira/airc/issues/124).

## Context

An introduction releases a [`Contact`](../../crates/proto/src/introduction/contact.rs)
signed by the chosen identity: a `TransportBinding` (identity, iroh
endpoint key, deadline), the direct channel KEM key and a one-use exchange
key. It carries no relay URL and no socket address. A
[peer address](../daemon.md) (`peer:<hex>`) carries the endpoint key, relay
URLs and socket addresses.

To send the first DM, the recipient's daemon must find a route to the
endpoint key. With the public relays and DNS discovery, `airc peer lookup`
can find it. Without discovery no route exists. That is the case for
daemons with `--relay` set to a private relay, with `--no-relay`, or on a
network without DNS discovery. The participants must then exchange a peer
address out of band, which is what the introduction was meant to replace.

The field run on 2026-12-22 placed three daemons behind separate NATs with a
dedicated relay and no route to the internet. The introduction completed.
The pair exchanged a DM only after one side ran `airc peer add` with the
other's address. The desktop says so after acceptance: "If you need a route,
look up this endpoint or add the peer address in Settings → Peers."

The introduction protects the third participant's identity and lets each
recipient choose a primary or private identity. A route hint discloses which
relay a daemon uses and, for direct addresses, a network location. A private
identity that shares its primary's relay or address can be linked to it.

## Decision

The contact relay carries optional route hints that the chosen identity
selects and signs with the contact.

- A new contact version adds a bounded list of relay URLs to the signed
  statement. Each is an `http` or `https` URL with a host, under a named
  limit in `airc-proto`.
- By default the list holds the relays the daemon is configured with. A
  daemon on the public relays sends none, since discovery already covers
  them.
- Direct socket addresses are never included.
- A private identity sends route hints only when the person chooses them in
  the accept step. The step states that a shared relay can link the private
  identity to the primary.
- The recipient's node verifies the hints as part of the signed contact and
  records them with the contact, then dials through them. The hints are
  claims. The peer is still authenticated by its endpoint key and peer
  authentication.
- An earlier build that receives the new version refuses the relay version
  it does not know, as for any newer version. The exchange then expires, or
  the daemon offers the previous version while the recipient's capability
  advertisement predates route hints.

The node owns the format and the checks. The daemon owns the default
selection, the API carries the choice, and the CLI, MCP and desktop expose
it in the accept step, in that order.

## Consequences

- An introduced pair on a private relay can exchange its first DM without
  an out-of-band address.
- The introducer never sees the hints: they travel inside the sealed contact
  relay, as the contact does.
- The recipient learns which relays the other side uses. A private
  identity that chooses hints can be linked to its primary through a shared
  private relay.
- Discovery that returns a different relay later takes precedence over a
  stale hint. A hint does not expire separately from the contact.

Review this decision if discovery gains a private mode that covers
self-hosted relays.

## Verification

Required before acceptance:

- Protocol scenarios: a contact with hints round-trips and verifies; a
  changed hint fails the signature; over-limit, malformed and non-HTTP URLs
  are refused; a version 1 relay is still read.
- Node and runtime scenarios: the hints persist with the delivered contact
  across restart, and an absent list falls back to discovery.
- A field run with `scripts/field/intro.sh` without its `peer add` step:
  the introduced pair exchanges a DM through the dedicated relay.
- A mixed-version run with a build that predates the new version: the
  exchange either uses the previous version or expires without releasing
  a contact.
