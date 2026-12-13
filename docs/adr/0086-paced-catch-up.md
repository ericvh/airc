# ADR 0086: Answer each summary once and queue sends per peer

## Status

Proposed on 2026-12-13, revised the same day after review. Not
implemented. Amends the sync schedule in [daemon.md](../daemon.md#running)
and the response rules in [protocol.md](../protocol.md#sync). Follows the
catch-up results of
[ADR 0084](0084-end-to-end-performance.md#catch-up-results). No step
changes the wire format.

The first revision added a `More` frame so that the receiver could
request the next response. Review found that design unsound, as listed
under [Rejected designs](#rejected-designs).

## Context

A replica that lacks entries receives them only in answer to a summary
page. A response carries at most 256 entries per page. Live pushes carry
only entries stored while both ends are connected.

### Who sends summaries, and when

- **Timer rounds.** The daemon advances its node every 500 ms
  ([`TICK`](../../crates/daemon/src/server.rs)). Every fourth tick
  ([`SYNC_EVERY`](../../crates/daemon/src/server/background.rs)) is a
  maintenance round. In it the node sends each connected peer at most four
  summary pages ([`PAGES_PER_SYNC`](../../crates/node/src/node/sync.rs)),
  across all channels shared with that peer. A per-peer offset rotates
  through the pages, so with more than four, each page is requested every
  few rounds. After three quiet rounds, connected peers on a supported
  sync version receive a round every 6 s. The keyless mailbox runs a
  round every 2 s, and every 30 s while its storage is full. Both
  intervals date from the first daemon commit, `5f74b3e6`, and no
  document records why they were chosen. The same round also drives join
  requests, profile publication, peer retries, mailbox routes and
  lifecycle claims.
- **Counter-summaries.** A node that answers a summary that is not itself
  a reply sends the requester's missing entries, then its own summary
  pages marked as a reply. The requester answers those with the entries
  the node lacks ([`on_sync`](../../crates/node/src/node/sync.rs)). The
  counter-summary rotates through pages with a separate offset.

### Problems

1. **Each node's missing set is answered twice per round.** While both
   daemons are active, a returning member receives its missing set once
   for its own round and once for its counter-summary to the source's
   round. Neither node knows a previous answer is still in transit.
2. **Sends are unbounded and unordered by purpose.** The daemon builds
   its outbox with no limit
   ([`Outbox::new(usize::MAX)`](../../crates/daemon/src/server.rs)), so
   every datagram becomes a send task at once. The tasks race to open
   streams, and a connection accepts 16 open streams from its peer. Each
   task is dropped if it has not finished 30 s
   ([`SEND_TIMEOUT`](../../crates/runtime/src/driver.rs)) after it was
   spawned. Pushes, fork evidence and bulk responses are all
   [`Wire::Envelopes`](../../crates/proto/src/sync.rs) in one queue.
   The receiver reads each stream in full before the next. The mailbox
   limits its sends to 64 in total, shared by all peers
   ([`MAX_SENDS`](../../crates/mailbox/src/lib.rs)).
3. **Nothing continues a page between rounds.** A full response does not
   lead to another until the next round that requests the page. In the
   8,000-message delivery benchmark, a member with unlimited bandwidth
   took 17 rounds before ADR 0084 and 19 after it.

On a 128 KiB/s simulated link, 60% of the envelopes delivered in a
30-second reconnection repeated entries already sent, 54% after ADR 0084.
About 500 queued datagrams were lost at the cutoff.

### Constraints

- The receiver silently drops entries it already holds, cannot verify,
  has not subscribed to or refuses over quota, and holds back entries
  whose membership references are missing
  ([ingest](../../crates/node/src/node/ingest.rs)). The sender cannot see
  these outcomes. Any rule that sends again because a response was full
  can repeat the same entries without progress.
- A page is a window of the receiver's held ranges combined with a chunk
  of its subscriptions. Windows are cut every 128 held ranges and move as
  entries arrive ([`summary_windows`](../../crates/node/src/channel/replication.rs)).
  A channel and a window therefore do not identify a page across
  responses.
- The node owns no clock or socket. It is not told when a datagram it
  queued has been sent, or when a connection closes
  ([`take_outbound`](../../crates/node/src/node.rs)). It receives the
  current time on each call.
- [ADR 0038](0038-bound-node-wide-ingress-and-verification-work.md) can
  hold an endpoint unread for up to 8 s and paces reads per connection.
  Throughput during catch-up is bounded by those limits whatever the
  sender does.

## Decision

Change the schedule in measured steps. Each step stays within the current
wire format, so peers of every supported sync version benefit. Take the
next step only if the [catch-up benchmark](#verification) shows that the
previous one leaves the link idle or still repeats envelopes.

### Step 1: one answer per summary, and per-peer send queues

**Counter-summaries.** A node sends a counter-summary to a peer only if
its own last timer round with that peer was more than one round interval
ago. Its own rounds already request what it lacks from that peer. First
contact is unchanged, because a node that has not run a round with the
peer still sends one. Timer rounds keep their other effects: mailbox
reports and offers of unopened direct channels still follow from the
first non-reply page, which timer rounds still send.

**Send classes.** Each queued datagram carries a class:

- *Control*: summaries, fork evidence, lifecycle, owner, introduction and
  version frames, joins and history answers.
- *Live*: envelopes pushed as they are stored.
- *Bulk*: envelopes answering a summary page, tagged with the channel.

The node sets the class where it queues the datagram. Responses keep the
order of [ADR 0084](0084-end-to-end-performance.md#catch-up-results)
within the bulk class.

**Per-peer queues.** The daemon and the mailbox keep one queue per peer
and class. They send control, then live, then bulk, with a small limit of
sends in flight per peer, initially 4, so a new push waits for at most
the datagrams already on their streams. When a newer response for the
same peer and channel is queued, queued bulk datagrams of the older one
are dropped: the newer response was computed from a newer summary. Sends
already on a stream finish. Control and live datagrams expire
`SEND_TIMEOUT` after they were queued, not after a send task started.
The total queued per peer is bounded, and the mailbox shares its send
budget fairly between peers.

### Step 2: measure

Run the catch-up benchmark with a harness that follows the daemon's
rules: both timers, counter-summaries, classes and per-peer queues. Keep
step 1 if repeats fall to the entries in transit when a request arrives,
recent messages stay readable, and push latency during a bulk response
stays within one in-flight datagram's transfer time.

### Step 3, only if step 2 leaves the link idle between rounds: continue
the walk

When a peer's bulk queue for a channel drains and the last response for
that channel was full, the daemon tells the node. The node continues the
same walk against the same summary: it resumes after the last entry it
sent and skips the entries it has already offered in answer to that
summary. It never sends an entry twice against one summary, so entries
the receiver drops are not repeated until the receiver's next summary.
The node keeps one summary and one resume position per peer and channel,
and forgets them on the peer's next summary for that channel, after a
round interval without one, or when the daemon reports the connection
closed. This needs two daemon-to-node calls: a drained queue and a closed
connection.

### Invariants

- Read access remains key possession. Classes and queues change when an
  allowed datagram is sent, never what is allowed.
- A journal write still precedes the sends it enables.
- Fork evidence and live pushes never wait behind queued bulk datagrams,
  only behind those already in flight.
- Loss of a datagram, a response or a connection delays catch-up by at
  most one timer round.
- The node stays synchronous and owns no clock.
- No step changes the wire format or the sync version.

### Rejected designs

- **A `More` frame ending each truncated response, with receiver
  follow-ups.** The receiver cannot tell which entries of a response it
  dropped, so a follow-up can repeat the same entries at link rate, and a
  peer can answer every follow-up with an empty `More`. A page is not
  identified by its channel and window. Counting envelopes to detect the
  end mixes pushes and answers to other pages. Streams arrive out of
  order. It also needs a new sync version, during which first datagrams
  to older peers are refused.
- **Inferring "more" from 256 received entries.** It needs no frame, but
  has the same problems with dropped entries and page identity.

## Consequences

- Removing the second answer is expected to halve the bulk bytes a
  returning member receives per round while both daemons are active.
  Step 2 measures it.
- A per-peer queue delays a push by at most the in-flight sends to that
  peer. Bulk transfer to one peer cannot delay another peer's sends.
- Dropping superseded bulk datagrams loses nothing: the newer response
  covers the same page from a newer summary.
- Without step 3, catch-up still advances one response per page per
  round. Step 3 adds per-peer state and two driver calls.
- Review this decision if the per-peer limit raises idle wakeups or delays
  live delivery, or if step 3 repeats entries a receiver dropped.

## Verification

Required before acceptance, none recorded yet:

- `benchmark_catch_up_in_a_short_connection` with the harness following
  the daemon's rules. At 128 KiB/s compare readable recent messages,
  delivered and repeated envelopes, and lost datagrams. With unlimited
  bandwidth compare convergence rounds and elapsed time. Inject a message
  once bulk transfer has started and record when it is readable.
- The delivery and catch-up benchmark with 8,000 messages: rounds,
  datagrams and instructions, alternating with the current build.
- Node scenarios: entries refused over quota or held back at the start of
  a page; more than four pages and more than 128 subscriptions; windows
  that move during catch-up; sponsored mailbox content without a proven
  peer; a dropped response; a connection closed during catch-up;
  revocation during catch-up; first contact, where only one side has run
  a round.
- Daemon and mailbox checks: push and fork latency during a bulk
  response, queue memory with a stalled peer, mailbox fairness between two
  members, and catch-up while ADR 0038 holds the sender's endpoint.
- Mixed-version sync in both directions with an earlier build.
- `benchmark_idle` wakeups and CPU unchanged when no catch-up is pending.
- Release daemons over a controlled link, an iroh relay and a restarted
  mailbox, as [ADR 0084](0084-end-to-end-performance.md#verification)
  requires.
