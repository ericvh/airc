# ADR 0086: Pace catch-up by the receiver's requests

## Status

Proposed on 2026-12-13. Not implemented. Amends the sync schedule in
[daemon.md](../daemon.md#running) and the response rules in
[protocol.md](../protocol.md#sync). Follows the catch-up results of
[ADR 0084](0084-end-to-end-performance.md#catch-up-results).

## Context

A replica that lacks entries receives them only in answer to a summary.
A response carries at most 256 entries per summary page. Live pushes
carry only entries stored while both ends are connected.

Summaries are sent on two occasions:

- **Timer rounds.** The daemon advances its node every 500 ms
  ([`TICK`](../../crates/daemon/src/server.rs)). Every fourth tick
  ([`SYNC_EVERY`](../../crates/daemon/src/server/background.rs)) is a
  maintenance round that sends up to four summary pages per channel to
  each connected peer. After three quiet rounds, connected peers on a
  supported sync version receive a round every 6 s instead. The keyless
  mailbox uses the same 2 s round, and 30 s while its storage is full.
  Both intervals date from the first daemon commit, `5f74b3e6`. No
  document records why they were chosen. The same round also drives join
  requests, profile publication, peer retries, mailbox routes and
  lifecycle claims.
- **Counter-summaries.** A node answering a summary that is not itself a
  reply sends the requester's missing entries and then its own summary,
  marked as a reply. The requester answers that with the entries the
  node lacks ([`on_sync`](../../crates/node/src/node/sync.rs)).

When more than one response is missing, three problems follow.

1. **Nothing asks for the next response.** A response does not say that
   the page had more entries, and the receiver issues no request when one
   arrives. Catch-up advances one response per page per timer round. In
   the 8,000-message delivery benchmark, a member with unlimited
   bandwidth took 17 rounds before ADR 0084 and 19 after it.
2. **Each exchange answers the same summary twice.** While both
   daemons are active, a returning member receives its missing set once
   for its own round and once for its counter-summary to the source's
   round. Neither node knows a previous answer is still in transit.
3. **Sends are unbounded.** The daemon builds its outbox with no limit
   ([`Outbox::new(usize::MAX)`](../../crates/daemon/src/server.rs)), so
   every datagram becomes a send task at once. A connection accepts 16
   open streams from its peer. A send that does not finish within
   [`SEND_TIMEOUT`](../../crates/runtime/src/driver.rs), 30 s, is
   dropped.

On a 128 KiB/s simulated link, 60% of the envelopes delivered in a
30-second reconnection repeated entries already sent, 54% after ADR 0084.
About 500 queued datagrams were lost at the cutoff. On a fast link the
same schedule leaves the link idle between rounds.

## Decision

Catch-up is paced by the receiver. A replica requests the next response
for a page when the previous one has arrived. The timer starts exchanges
and recovers from loss. It does not pace transfer.

### Response end

A response to a summary page ends with a `More` frame when the page held
more eligible entries than the response carried. `More` names the channel
and the page's window and counts the entries the response sent. A
response that empties the page sends no `More`.

`More` is a new [sync message](../vocabulary.md) under a new sync
version. A node sends it only to a peer whose advertised sync version
supports it. Peers on earlier versions keep the current behaviour in both
directions, and existing channels and entries are unchanged.

### Follow-up requests

- On `More`, the receiver sends a summary of that page as a reply, once
  it has received the counted entries from that peer since its request,
  or once a follow-up deadline passes. Any entry from that peer for the
  channel counts, so a live push can trigger the request early. The
  receiver then repeats an entry that is still in transit at most once.
- The deadline is the time the counted entries took to arrive at the rate
  observed on that connection, with a floor of 2 s and a ceiling of
  `SEND_TIMEOUT`. With no rate observed yet, it is the floor.
- A replica keeps at most one follow-up request per peer and page. A
  follow-up stops when the page is empty, the connection closes, or the
  peer revokes access.

### Timer rounds

- A timer round skips a page with a follow-up request outstanding to
  that peer and not yet past its deadline.
- A node does not add a counter-summary for a page it requested from the
  same peer within the round interval. The peer's answer to that request
  already covers the page.
- The 2 s and 6 s intervals and the 30 s stalled-mailbox interval stay
  for discovery, loss recovery and the other maintenance work.

### Send queue

The daemon bounds sends per peer, as the mailbox already bounds its sends
in total (`MAX_SENDS`, 64). Sync responses to a peer whose queue is full
wait in order. A summary from that peer does not queue a second response
for a page whose previous response has not been sent. Live pushes, fork
evidence and lifecycle frames keep their current priority.

### Invariants

- Read access remains key possession. `More` reveals no more than the
  response it ends: the channel, the window and a count.
- Responses keep the order of [ADR 0084](0084-end-to-end-performance.md#catch-up-results):
  fork evidence, then membership and key operations, then the newest
  entries, then the oldest.
- A lost `More`, lost entries or a closed connection delay catch-up by at
  most one timer round. They never stop it.
- The node stays synchronous and owns no clock. The daemon and mailbox
  supply deadlines and connection rates through existing calls or new
  node methods.

## Consequences

- Catch-up runs at the link's rate and no longer at one response per
  round. A large backlog sends more bytes per second than before. Ingress
  pacing ([ADR 0038](0038-bound-node-wide-ingress-and-verification-work.md))
  still bounds what a receiver reads from one endpoint.
- Each node keeps follow-up state per peer and page, and a per-peer send
  queue. Both are bounded by the connected peers and their channels' pages.
- Mixed-version pairs keep the timer pace and its repeats until both
  ends support `More`.
- Review this decision if follow-up requests raise idle wakeups, if a
  peer can use `More` to make another node send repeatedly, or if the
  per-peer queue delays live delivery.

## Verification

Required before acceptance, none recorded yet:

- `benchmark_catch_up_in_a_short_connection` with the harness driven by
  the daemon's rules: timer rounds, counter-summaries and follow-up
  requests. Compare readable recent messages, delivered envelopes,
  repeated envelopes and lost datagrams at 128 KiB/s, and convergence
  rounds and elapsed time with unlimited bandwidth. The target is no
  repeated envelope while a response is in transit, and full use of the
  link.
- The delivery and catch-up benchmark with 8,000 messages: rounds,
  datagrams and instructions per run, alternating with the current build.
- Node scenarios with a dropped `More`, dropped entries, a connection
  closed mid-catch-up, a revocation during follow-up and a peer that sends
  unsolicited `More` frames. Catch-up must still converge, and an
  unsolicited `More` must cause no response.
- Mixed-version sync in both directions with an earlier build.
- `benchmark_idle` wakeups and CPU unchanged when no catch-up is pending.
- Release daemons over a controlled link, an iroh relay and a restarted
  mailbox, as [ADR 0084](0084-end-to-end-performance.md#verification)
  requires.
