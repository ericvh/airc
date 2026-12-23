# ADR 0094: Carry route hints in introduced contacts

## Status

Proposed on 2026-12-22. Accepted on 2026-12-22 with the consent rule below:
an introducee shares route hints only when they agree to, in the accept
step. On 2026-12-22 the owner also decided that an agent cannot share
route hints, that accepting stays outside MCP, and that a recipient dials
only through hinted relays it is configured with. Amended on 2026-12-22
after the field run: the introducer waits, up to a bound, for capabilities
it has not yet received before it fixes the request version, and for a
version 2 capability that can follow a version 1 capability out of order.
Amended on 2026-12-22 by the owner
([#139](https://github.com/hugoferreira/airc/issues/139)): every received
introduced contact's endpoint is a sync target while its endpoint claim is
current, with or without route hints; without a hinted route the dial
relies on discovery.
Implemented in [#132](https://github.com/hugoferreira/airc/pull/132),
[#133](https://github.com/hugoferreira/airc/pull/133) and
[#136](https://github.com/hugoferreira/airc/pull/136), and verified in the
field on 2026-12-22. Raised by the field run of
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
signs with the contact. An introducee shares them only by explicit consent
for that exchange.

- A new contact version adds a bounded list of relay URLs to the signed
  statement. Each is an `http` or `https` URL with a host, under a named
  limit in `airc-proto`.
- **Consent.** The accept step offers "Share my relays so the other
  participant can reach me", unticked, beside the per-exchange trust choice.
  It applies to this exchange only, like the trust choice. Without it the
  list is empty and the contact is the same as today. The same rule holds
  for primary and private identities, and for the CLI and desktop.
  Accepting stays outside MCP, which only lists what consent would share.
- **Agents.** An agent cannot share route hints. The owner's
  [`Permission`](../../crates/proto/src/introduction/consent.rs) for the
  accept does not cover them, and the daemon refuses an agent's consent.
- **Content when consented.** The relays the daemon is configured with. A
  daemon on the public relays sends none, since discovery already covers
  them. The step shows the list before approval.
- **Private identities.** The step also states that a relay shared with the
  primary identity can link the two.
- Direct socket addresses are never included.
- **Each side decides independently.** One side's hints suffice for the pair
  to connect: the other dials through them. Once connected, each side can
  see which relay the other uses, so requiring both to agree would block
  reachability without hiding the relay from the person you then talk to.
  Consent controls whether you can be reached without an out-of-band
  address. It does not hide your relay from the other participant after
  you connect.
- The recipient's node verifies the hints as part of the signed contact and
  records them with the contact, then dials through them. The hints are
  claims. The peer is still authenticated by its endpoint key and peer
  authentication. The daemon dials only through hinted relays it is
  configured with itself, as it dials mailbox routes: a hint does not make
  it connect to a host its owner did not choose. One side's hints
  therefore suffice when the other side is configured with the same relay,
  the case of a dedicated relay.
- **Sync target.** A received contact's endpoint is a sync target, as a
  saved peer is, while its endpoint claim is current, whether or not it
  carried hints. This holds for the primary identity's handoffs and for a
  private identity's installed contact, and the daemon's startup scan
  restores it. Without a hinted route the dial finds the address through
  the configured discovery, and an endpoint configured only for owner
  exchange stays excluded, as for other sync targets.

**Compatibility.** The introducer decides. Each recipient's capability
advertisement states whether it supports route hints, and the introducer
sends both requests in version 2, which allows route hints, only when both
recipients advertise support. Otherwise both requests are version 1 and
each recipient releases a version 1 contact, as today.

The introducer fixes the version when the exchange starts, and it stays
fixed. An introduction started just after the participants join can
precede their capabilities: the field run introduced about a second after
the joins and sent version 1 requests to two supporting recipients. A
supporting daemon sends version 2 then version 1 as two datagrams, and
they can arrive in either order. So the introducer waits, up to
`ROUTE_HINT_WAIT_MS` in `airc-daemon` from the start, while a recipient is
undecided: it holds no current route to it, or it first observed that
daemon's route without support, from the same endpoint and KEM key, less
than `ROUTE_HINT_WAIT_MS` earlier. A route without support held that long
decides version 1 and ends the wait at once; a renewal does not restart
it. When the bound passes, the version is 1. The wait does not hold the
daemon state; each capability received wakes it, and so does the moment a
route without support becomes decisive. The settle period reuses the
bound: the second advertisement can be lost or take another path, so no
smaller gap is known, and only a recipient of an earlier build introduced
within the bound of its first capability waits for it. A recipient seals,
and opens, a contact with route hints only under a version 2 request, so
an earlier build never receives one. An earlier build drops the version 2
advertisement it cannot read; a supporting daemon also sends version 1.

The node owns the format and the checks. The daemon owns the relay
selection, the API carries the consent, and the CLI, MCP and desktop expose
it in the accept step, in that order.

## Consequences

- An introduced pair on a private relay can exchange its first DM without
  an out-of-band address when at least one of them consents. Without
  consent from either, the daemon still dials the endpoint, which reaches
  it only when discovery finds an address; otherwise they still need one.
- A contact's endpoint is dialed, and a dial that fails retries with the
  backoff of a saved peer, until its claim ends, even if the person never
  sends to it.
- The introducer never sees the hints: they travel inside the sealed contact
  relay, as the contact does.
- A participant who consents tells the other participant which relays they
  use. A private identity that consents can be linked to its primary
  through a shared private relay.
- Nothing changes for a participant who does not consent.
- Discovery that returns a different relay later takes precedence over a
  stale hint. A hint does not expire separately from the contact.

Review this decision if discovery gains a private mode that covers
self-hosted relays.

## Verification

Required before release:

- Protocol scenarios: a contact with hints round-trips and verifies; a
  changed hint fails the signature; over-limit, malformed and non-HTTP URLs
  are refused; a version 1 relay is still read.
- Node and runtime scenarios: the hints persist with the delivered contact
  across restart, and an absent list falls back to discovery.
- Consent: without it the released contact carries no hints, for primary
  and private identities. Consent on one side alone lets the pair connect.
  An agent's consent is refused.
- Desktop and CLI: the choice is unticked by default and shows the relays
  it would share. MCP lists them.
- A field run with `scripts/field/intro.sh` without its `peer add` step:
  the introduced pair exchanges a DM through the dedicated relay.
- A mixed-version run with a build that predates the new version: the
  exchange either uses the previous version or expires without releasing
  a contact.

Stage 2 (node, journal and daemon) covers these with scenarios:

- [Node](../../crates/node/tests/features/sim/introductions/advertisement.feature):
  an advertisement sends capability version 2 then version 1.
- [Journal](../../crates/runtime/tests/features/journal/recording/route-hints.feature):
  hints are released only with consent and under version 2 requests, for
  primary and private identities, and are ignored under version 1; the
  received hints persist across a restart of both recipients and into a
  private identity's installed contact; an agent cannot share them; a
  retried acceptance cannot change them. Without hints the coordinator
  and recipient rows are byte for byte the rows the build before route
  hints wrote, and that build's rows at journal version 40 upgrade
  unchanged and recover their contacts.
- [Daemon](../../crates/daemon/tests/features/route-hints/route-hints.feature):
  the shared hints are the configured relays that a contact can carry,
  none on the public relays or without relays; the introducer allows
  version 2 only when both recipients' current routes stated support,
  including one old recipient and a downgrade at the same endpoint; it
  waits for a recipient it holds no route to, and for one whose route
  without support it first observed less than `ROUTE_HINT_WAIT_MS` ago,
  from that endpoint, a renewal not restarting the period; it ends the wait
  at once for a route without support held that long; it issues version 2
  when capabilities, or a capability 2 after capability 1, arrive before
  `ROUTE_HINT_WAIT_MS` and version 1 when the bound passes, and a
  capability after the bound does not change the version; a
  dial uses only configured hinted relays, while the endpoint claim is
  current and no other address is known; a received contact's endpoint is
  a sync target, as a saved peer is, with or without hints, on any relay
  setting and with a known address, on handoff, after a repeated handoff
  and after the startup scan, until the endpoint claim ends.

Stage 3 (local API, CLI, MCP and desktop) carries the consent:

- `introduction_accept` and the accept action of `introduction_private`
  take `share_route_hints`, false when absent, so an earlier client keeps
  today's behaviour. Each pending request lists, as `route_hints`, the
  relays consent would share; a delivered contact lists the hints it
  carried. On the public relays, without relays, or under a version 1
  request, the list is empty and consent shares nothing without an error.
  An agent's consent is refused with `invalid_argument`.
- The CLI takes `--share-route-hints` on `contact accept`, with or without
  `--private-root`. MCP lists `route_hints` on `introduction_requests`;
  accepting stays outside MCP, so it has no consent parameter.
- [CLI process tests](../../crates/cli/tests/mcp/introduced_contact.rs)
  with live loopback daemons on `--relay`: consent on one side alone
  delivers its relays to the other, for primary and private identities,
  and the side that did not consent shares none; without relays nothing
  is listed or shared; staged requests list the relays only under
  version 2 and never for an agent, whose consent is refused.
- [Desktop test](../../crates/gui/src/app/tests/revisions.rs): the choice
  is unticked and lists the relays, the private path shows the warning,
  only the ticked side's relays arrive, and without relays the step says
  there is nothing to share.

No test in the repository dials through hints end to end, runs the
start request's wait on received capabilities in a daemon, or calls the
handoff and the startup scan into the route and the sync targets. The
field run covers the first three:

Field run on 2026-12-22 with three NATs and a dedicated relay on one
Linux host (the topology of [network-test.md](../network-test.md)).
Release builds of #136 on 915bd54a. Every daemon was on the relay. The
introduction started right after the channel joins, with no `peer add`
between the introduced pair. Six runs, each on a fresh topology:

| Consent | Runs | Request version | Hints received by Bob / Charlie | Direct message from Bob to Charlie |
|---|---:|---|---|---|
| Both | 2 | 2 | relay / relay | delivered 0.17 and 0.18 s after sending |
| Charlie only | 2 | 2 | relay / none | delivered 0.17 s after sending, both runs |
| Bob only | 1 | 2 | none / relay | delivered 0.17 s after sending |
| Neither | 1 | 2 | none / none | not delivered in 60 s |

All traffic between the pair went through the relay. Bob's router sent no
packet to Charlie's. Before 915bd54a, two of three such runs fixed
version 1, because a version 1 capability arrived first. Before dc8e390d,
nothing dialed the hinted endpoint, and a direct message waited for a
manual `peer add`. The startup scan after a restart is still not
exercised.

Agent consent is refused by decision. The owner's
[`Permission`](../../crates/proto/src/introduction/consent.rs) names the
owner, agent, request (with its introducer) and chosen contact but not
route hints. Allowing it would need a permission format that carries that
consent, with an upgrade, and the owner's review of the relays in
`contact permit`.
