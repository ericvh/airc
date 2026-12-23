# ADR 0086: Answer each summary once and queue sends per peer

## Status

Proposed on 2026-12-13, revised the same day after review. Steps 1 to 3
are implemented and measured in the node simulator, with release daemons
over loopback, and against an earlier build; the remaining checks are
listed under [Verification](#verification). Amends the sync schedule in [daemon.md](../daemon.md#running)
and the response rules in [protocol.md](../protocol.md#sync). Follows the
catch-up results of
[ADR 0084](0084-end-to-end-performance.md#catch-up-results). No step
changes the wire format.

An [amendment](#amendment-a-send-ends-when-the-receiver-acknowledges-it),
accepted on 2026-12-22 and implemented in
[#140](https://github.com/hugoferreira/airc/pull/140), ends a send when
the receiver acknowledges it, not when QUIC accepts it.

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
its own last round with that peer that carried a summary page started
more than 2 s ago. Its own rounds already request what it lacks from that
peer, over as many rounds as the page rotation needs. First contact is
unchanged: a round sent before the peer's identities are known carries no
page, so it does not count. Timer rounds keep their other effects: mailbox reports and
offers of unopened direct channels still follow from the first non-reply
page, which timer rounds still send.

**Send classes.** Each queued datagram carries a
[`SendClass`](../../crates/node/src/send_queues.rs):

- *Control*: summaries, fork evidence, lifecycle, owner, introduction and
  version frames, joins and history answers. Fork evidence includes the
  witnesses of a response: held entries at positions where the peer
  reports a different head.
- *Live*: envelopes pushed as they are stored.
- *Bulk*: the other envelopes answering a summary page.

The node sets the class where it queues the datagram. Responses keep the
order of [ADR 0084](0084-end-to-end-performance.md#catch-up-results)
within the bulk class.

**Per-peer queues.** The daemon and the mailbox send through a
[`PeerOutbox`](../../crates/runtime/src/driver.rs) built on
`SendQueues`. Peers take turns. Each has at most 64 KiB in flight, or one
larger datagram, so a new push waits for at most the bytes already on
their streams. A peer's control frames go first, then live pushes, then
bulk responses. At most 8 MiB waits per peer; over the bound the oldest
bulk datagrams are dropped first, then live and control datagrams. A
datagram that waits 30 s is dropped. A send reports its end to the queue
through a channel before it wakes the driver, so the bytes it held are
free when the driver next looks. The mailbox keeps its limit of 64 sends in flight in all, now
shared in turn between peers.

### Step 2: measure

The [catch-up benchmark](#verification) now follows the daemon's rules:
both timers, counter-summaries, classes and per-peer queues, with sends
ending as they leave the link. A writer at the source sends one message
5 s into the window. `AIRC_CATCH_UP_QUEUES=0` sends every datagram at
once, as before this decision. [Results](#results) lists each step.

Step 1 met its latency criterion but not its repeat criterion: every
round restarted the page's response from the same first entries, and the
node produced a 256-entry response every 2 s while the queue needed about
12 s to send one. The third step below follows.

### Step 3: pass over entries in transit, and answer no faster than responses leave

**Entries in transit.** A node remembers, per peer and channel, the
entries it sent in responses, and later responses to that peer pass over
them and fill with others
([`InTransit`](../../crates/node/src/node/sync.rs)). An entry is offered
again once the peer's summary reports holding it, or once two of the
peer's summaries ask for it without reporting it. A summary page asks for
an entry when its window covers the entry's position and it names the
entry's sub-channel, or the main stream; a mailbox's page asks for every
entry of its window. The pages of one round that split the subscriptions
of a window thus count once towards the loss of an entry. All of them
are offered again 30 s after the oldest was sent. Once 4,096 entries are
remembered for a peer and channel, responses to that peer in that
channel carry no further entries until some leave; one response can pass
the bound by at most 256. Entries the receiver refused or dropped are
therefore sent again after two of its summaries, as they were every
round before. Fork witnesses are never passed over or remembered.

Entries pushed to a peer that is catching up in the channel, one with
entries in transit or a kept page there, are remembered as well: a
summary does not report an entry the receiver holds back until its
references arrive, so a later response would send it again. None is
remembered past the bound of 4,096. Pushes to any other peer are not
remembered, so a lost one is sent again after the peer's next summary, not
its second. An entry pushed before the peer's first summary of a catch-up
can therefore still arrive twice.

**Waiting responses.** Before the node handles a datagram from a peer,
the driver reports whether earlier responses to that peer still wait in
its queue (`Node::set_bulk_waiting`). While they do, the node answers
that peer's summaries with fork witnesses only, and those summaries do
not count towards the loss of entries in transit. The node thus produces
responses no faster than the connection carries them.

**Continuation.** The node keeps, per peer, the latest summary page of
each channel whose response was full or held back, at most 16. A new
summary of a channel replaces the pages kept for it, since windows move
as entries arrive. When the driver's queue for a peer drains, it calls
`Node::responses_sent`, and the node answers the kept pages again,
passing over entries in transit. A connection with spare capacity thus
stays busy between rounds. A page is not continued once more than 30 s
have passed since its summary arrived: a connected peer summarizes more
often, so one that has not has stalled or left.

**Expiry.** The node is not told when a peer disconnects, leaves a
channel or is revoked, so it forgets a peer's pacing state when no rule
uses it any longer: a kept page more than 30 s after its summary arrived;
the entries in transit to a peer in a channel once its next summary would
offer them all again, because none remain or the oldest was sent more
than 30 s ago, and no page of that channel is kept; and the time of a
round once it no longer holds back a counter-summary. `Node::tick` and
each round started with any peer apply this. A peer that leaves thus
leaves no state 30 s after its last summary or the oldest entry sent to
it, whichever is later. A peer that returns sooner, on the same or a new
connection, is paced as if it had stayed: entries possibly in transit to
it are passed over until two of its summaries cover them or 30 s have
passed, as for a peer that never left, since a send waiting on the old
connection is retried on the new one.

### Diagnostics

With `$AIRC_LOG` set to `airc_node=debug`, the node logs each decision
of this schedule: rounds started and the pages they carry, each summary
answered (pacing mode, entries pruned from transit as held, lost or
expired, witnesses and entries sent, whether the page is kept),
counter-summaries sent or skipped with the age of the node's own round,
continued pages, changes of `set_bulk_waiting`, and for each received
batch what ingest did with each envelope: stored, already held, held
back, refused, over quota, and the other reasons it is passed over.
`airc_runtime=debug` adds datagrams dropped from the per-peer queues and
peers whose responses drained. The node simulator writes the same events
to stderr under the same variable, with simulated time as `now_ms`.

### Results

Node simulator, catch-up benchmark, 30 s connection, member source unless
stated:

| Build | Link | Delivered envelopes | Repeats | New entries | Pushed message readable | Lost at cutoff |
|---|---|---:|---:|---:|---:|---:|
| ADR 0084 order only | 128 KiB/s | 560 | 54% | 256 | not measured | about 500 |
| Counter-summary rule, unqueued | 128 KiB/s | 432 | 34% | 287 | not before cutoff | |
| Step 1 | 128 KiB/s | 377 | 34% | 250 | 203 ms | |
| Steps 1 and 3 | 128 KiB/s | 449 | 0 | 449 | 203 ms | 10 |
| Steps 1 and 3, mailbox source | 128 KiB/s | 456 | 0 | 456 | no writer online | 9 |
| Steps 1 and 3, 12,000 older messages | unlimited | 19,265 | 0 | 9,088 | | |

In the last row 10,177 of the delivered envelopes were refused by the
receiver's [quota](../protocol.md#quotas-node), and in the rounds after
the window a further 1,070 were stored and 3,976 refused, again with no
repeats. Entries in transit peaked at 2,097.

The delivery benchmark with 8,000 messages and unlimited bandwidth:
catch-up took 19 rounds and 51,913 datagrams before this decision, and 2
rounds and 50,307 datagrams after it. The second round follows from the
bound on entries in transit: continuation stops at 4,096 until the peer's
next summary. Before that bound applied to continuation, alternating runs
measured 1 round and about 17.0 against 17.3 billion instructions.

Release daemons over loopback, one member returning to a backlog written
by one owner: 3,000 messages took about 3.2 s with both builds. 15,000
messages took 343.77 s before this decision and 347.70 s after it, one
run each. The default quota of the receiving node explains both figures:
4,096 entries of one owner in one channel at once, then 32 per second.
(15,000 − 4,096) / 32 is 341 s. Beyond the burst, catch-up of one owner's
history is bound by the receiver's quota, whatever the sync schedule
does, and the source spends bandwidth on entries the receiver then
refuses.

### Invariants

- Read access remains key possession. Classes, queues and entries in
  transit change when an allowed datagram is sent, never what is
  allowed.
- A journal write still precedes the sends it enables.
- Fork evidence and live pushes never wait behind queued bulk datagrams,
  only behind the bytes already in flight. Fork witnesses in a response
  are not passed over and are sent while other responses wait.
- An entry lost in transit is sent again after two summaries of the peer
  that ask for it, and at most 30 s after the oldest entry in transit was
  sent.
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

## Amendment: a send ends when the receiver acknowledges it

Proposed on 2026-12-22 for [#134](https://github.com/hugoferreira/airc/issues/134).
Accepted on 2026-12-22. Implemented in
[#140](https://github.com/hugoferreira/airc/pull/140).

### Finding

Step 1 bounds each peer to 64 KiB in flight, or one larger datagram,
and counts a datagram in flight until its send ends. In 0.5.1 a send
ended when QUIC accepted the bytes
([`send_frame`](../../crates/net/src/iroh.rs)). QUIC accepts up to its
send window, 10 MB by default, so the bound did not limit bytes on the
link. Step 3's rule for waiting responses failed for the same reason:
the queue emptied at once, so the receiver's summaries counted towards
loss while the whole backlog was still in QUIC's buffers.

Release daemons with stream tracing, the workload of
[ADR 0084](0084-end-to-end-performance.md#catch-up-results) at 131,072
bytes per second from Alice, one run:

- Within 0.09 s of the first response, 47 bulk datagrams of 5.96 MB were
  handed to QUIC, each send ending in under 1 ms. After the resend, up to
  11.2 MB were unacknowledged on up to 84 streams. The limit of 16 streams,
  set after the handshake, did not lower the 100 the transport parameters
  had already granted.
- QUIC shares the link between those streams in turn, and the receiver
  reads streams in the order they were opened. Bob read the first bulk
  datagram, 24 KB, at 7.9 s. A datagram of 11 KB was acknowledged at
  4.5 s and still waited behind one of 54 KB that did not complete in the
  window.
- At 3.4 s Bob's second summary covering them made Alice mark all 1,453
  entries in transit lost, before any of them arrived. Datagrams of the same sizes, in the
  same order, followed 0.02 s later on 36 further streams and shared the
  link with the first copies.

The restarted mailbox gave the same pattern: loss declared at 3.9 s, the
first bulk datagram read at 10.7 s.

### Amended rule

A send ends when the receiver has acknowledged every byte of the
datagram's stream, or when the stream or its connection fails. The 64
KiB bound and the exception for one larger datagram are unchanged; they
now count bytes the receiver has not acknowledged. The simulator already
ended sends when the bytes left the link.

A peer that returns on a new connection does not acknowledge on the old
one, which stays open until its idle timeout. A send that waits on a
connection for which a newer one is now held therefore fails, and the
transport's retry sends the datagram on the newer connection. Without
this, one datagram in flight when Bob's link was cut held Alice's queue
for Bob until the 30 s send timeout, and Bob's unlimited reconnection
took 21.3 s from Alice and 19.3 s from the mailbox, one run each.

### Results

The workload, fixture, link and harness of the 0.5.1 runs in
[ADR 0084](0084-end-to-end-performance.md#catch-up-results), with this
rule built on 0.5.1. Medians of three alternating runs per source, range
in brackets, 1-minute load 0.69–1.30:

| Build | Source | First recent message readable | Recent messages readable at 30 s | Entries held at 30 s | Bytes to Bob in the window | Unlimited reconnect to all entries |
|---|---|---:|---:|---:|---:|---:|
| 0.5.1 | Alice, a member | 10.92 s (10.61–11.14) | 7 of 120 | 21 | 3.09 MB (3.07–3.20) | 8.1 s (8.0–10.0) |
| Amended | Alice, a member | 1.27 s (1.08–1.33) | 120 of 120 | 794 (781–794) | 3.43 MB (3.43–3.44) | 6.1 s (6.0–8.0) |
| 0.5.1 | Restarted mailbox | 11.65 s (11.14–12.18) | 7 of 120 | 21 | 3.51 MB (3.08–3.81) | 8.3 s (7.9–10.1) |
| Amended | Restarted mailbox | 0.55 s (0.55–0.55) | 120 of 120 | 795 | 3.51 MB (3.50–3.51) | 8.0 s (5.8–8.0) |

Bob verified all four attachments after every reconnect. In one run from
Alice at 524,288 bytes per second, Bob received 1,453 envelopes and
stored all 1,453, with no loss declared; 0.5.1 received 3,154 for the
same 1,453. The last arrived 17.2 s after the first, about 0.35 MB/s on
a link of 0.52 MB/s.

The net scenario
[`sends.feature`](../../crates/net/tests/features/transport/sends.feature)
sends 262,144 bytes over a paced link of 131,072 bytes per second to the
relay. Its send ended after 50 µs when sends ended at acceptance, and
after the link's 1.99 s with this rule. The case of a peer that returns
on a new connection is covered by the field runs only.

With tracing, every bulk datagram was on the link alone, in the order the
node queued it, and Bob read it about 40 ms before its acknowledgement
arrived. No summary in the window marked an entry lost.

### Link with latency

The bound caps catch-up throughput on a link with latency. Nearly every
bulk datagram exceeds 64 KiB, so the bound sends one datagram per round
trip and the link idles while its acknowledgement returns.

Release daemons at `dbf2482b`, the field topology and the workload of
[ADR 0084](0084-end-to-end-performance.md#catch-up-results), freshly
seeded with that build, source Alice. Bob's router adds the one-way delay
in each direction, so the round trip is twice the delay plus the
unshaped hops on one host. The netem queue is 64 packets plus the
packets in the delay line. Catch-up time runs from the first to the last
stored envelope at Bob, from its `airc_node::node::sync` debug log.
Throughput is Bob's received bytes over that time. Medians of three
alternating runs at 1,048,576 bytes per second and two at 524,288, range
in brackets, 45 s window, 1-minute load 0.47–1.47:

| One-way delay | 64 KiB per round trip | 1,048,576 B/s: catch-up | Throughput | 524,288 B/s: catch-up | Throughput |
|---:|---:|---:|---:|---:|---:|
| 0 | | 6.53 s (6.46–6.72) | 956 KB/s, 91% | 12.83 s (12.82–12.84) | 488 KB/s, 93% |
| 20 ms | 1.64 MB/s | 8.42 s (8.39–8.45) | 758 KB/s, 72% | 14.79 s (14.77–14.81) | 432 KB/s, 82% |
| 50 ms | 655 KB/s | 11.90 s (11.85–11.97) | 538 KB/s, 51% | 18.19 s (18.18–18.20) | 353 KB/s, 67% |
| 100 ms | 328 KB/s | 16.96 s (16.75–17.01) | 380 KB/s, 36% | 24.71 s (24.63–24.80) | 261 KB/s, 50% |
| 200 ms | 164 KB/s | 30.47 s (30.46–30.57) | 213 KB/s, 20% | 35.45 s (35.36–35.54) | 185 KB/s, 35% |

Every run stored all 1,453 envelopes, held all 1,338 entries and all 120
recent messages before the cutoff, and verified the four attachments
after the reconnect. One run at 524,288 bytes per second and 200 ms
received 4 repeated envelopes; the others none. The first recent message
was readable at 1.03–1.36 s up to 100 ms and at 2.39–2.62 s at 200 ms.

Catch-up time grows linearly with the round trip at both rates: it
exceeds the time at zero delay by 47 to 60 round trips, against 45 to 47
datagrams that carry envelopes. Each datagram therefore costs its transmission time plus
one round trip, whatever the link's bandwidth-delay product. At 20 ms the
product is 42 KB at 1,048,576 bytes per second, below 64 KiB, and the
link still carried 72% of its rate. Throughput exceeds 64 KiB per round
trip at 200 ms, and at 100 ms at the higher rate, because a datagram
larger than 64 KiB is sent whole.

QUIC congestion control does not explain the cap. The 0.5.1 build, whose sends end when QUIC accepts
them, put 0.93–0.96 MB/s on the same link between 5 s and 10 s at 200 ms,
two runs, and stored all 1,453 envelopes in 21.2 s and 27.6 s, against
30.5 s with this rule. 0.5.1 received 3,154 envelopes for them (54%
repeats), this rule 1,453.

A bound that does not cap a single peer's throughput keeps sending while
the bytes not yet acknowledged are under the link's bandwidth-delay
product plus one datagram: at 1,048,576 bytes per second and a 400 ms
round trip, about 420 KB plus the largest datagram, up to 300 KB here.

Raw results, logs and the fixture are on the test host under
`~/airc-catchup/latency/`.

### Consequences of the amendment

- A peer's throughput is at most its bytes in flight per round trip:
  64 KiB, or one larger datagram, per round trip and acknowledgement
  delay. Most bulk datagrams here are 45 to 300 KB, so one is on the
  link at a time. At 131,072 bytes per second the window carried at least
  as many bytes as in the 0.5.1 runs. At 524,288 bytes per second the backlog arrived at about
  two thirds of the link rate. On a link with latency the bound caps
  throughput: each datagram adds a round trip, so at 1,048,576 bytes per
  second a 100 ms round trip leaves 51% of the rate and 400 ms 20%, as
  measured under [Link with latency](#link-with-latency).
- A push or control frame waits for at most the datagram on the link.
- Each send lasts one round trip longer, and a send to a peer that
  stopped answering lasts until the connection's idle timeout or the
  30 s send timeout, holding that peer's bound.
- A datagram whose acknowledgement is lost with its connection may be
  sent twice. The receiver drops entries it holds.

## Consequences

- In the simulator at 128 KiB/s, a returning member stores 1.75 times as
  many entries in the same 30 s, with no repeated envelope, and a pushed
  message overtakes the backlog.
- With unlimited bandwidth, catch-up of 8,000 messages takes two rounds
  instead of 19.
- A per-peer queue delays a push by at most the bytes in flight to that
  peer. Bulk transfer to one peer cannot delay another peer's sends.
- A node keeps, per peer and channel, up to 4,096 entry IDs in transit,
  plus one response, each with its author key and position; per peer up
  to 16 summary pages, the time of its last round, and whether responses
  wait. All but the last expire within 30 s of the peer's last summary or
  the oldest entry sent to it, so a peer that leaves leaves none behind;
  whether responses wait is the driver's to clear. A stalled peer that
  still summarizes is sent one further response each time its queue
  drains, which the send timeout bounds to one per 30 s, until 4,096
  entries are in transit.
- Entries a receiver refuses are sent again after two of its summaries
  instead of every round.
- The receiver's quota, not the schedule, bounds catch-up of more than
  4,096 entries of one owner in one channel. That limit, and the
  bandwidth spent on refused entries, is outside this decision:
  [ADR 0088](0088-owner-quotas-from-measured-capacity.md) proposes one.
- Review this decision if the per-peer limit raises idle wakeups or delays
  live delivery, or if entries in transit delay recovery after loss.

## Verification

Recorded:

- Node scenarios in
  [`pacing.feature`](../../crates/node/tests/features/sim/sync/pacing.feature):
  a lost answer, responses that wait, a recent own round, first contact
  after the peer's identities expired, and a fork witness while responses
  wait. Each fails with its rule removed.
- Further node scenarios, some over a connection driven as the daemon
  drives one, with per-peer queues, in the same feature and in
  [`pacing-large-entries.feature`](../../crates/node/tests/features/sim/sync/pacing-large-entries.feature).
  Each but the first fails under a patch of its own in
  [`tests/mutations`](../../crates/node/tests/mutations) (`pacing-*`,
  `summary-pages-drop-later-subscriptions`):
  - Windows that move during catch-up, over more than four pages: a
    reader holding every other one of 1,026 messages catches up at
    64 KiB/s with no envelope delivered twice, while the windows of its
    summaries move as gaps fill. It fails when summaries count while
    responses wait, or when expiry forgets entries in transit.
  - Summaries of other windows: a reader whose summary takes two windows
    loses an answer. The next round, which asks for each entry once,
    brings none of them again, and the round after it brings them all.
  - A newer summary of a channel replaces the page kept for it, so a
    continued page does not resend what the newer summary reports.
  - More than 128 subscriptions: a reader subscribed to 129 sub-channels
    summarizes one window on two pages and receives every sub-channel's
    message once. The two pages of a round count once towards the loss of
    an entry.
  - A mailbox, which names no sub-channel, is sent a lost sub-channel entry
    again after two more of its summaries.
  - Entries of more than 100 KiB in a response, key operations of a hybrid
    channel of 70 readers, at 512 KiB/s: no datagram of envelopes starts
    while a message pushed during the catch-up waits, and no envelope is
    delivered twice, although the reader holds the pushed message back
    until its references arrive.
  - An entry pushed during catch-up and lost is passed over until two
    summaries ask for it.
  - Revocation during catch-up: a page kept from before the revocation,
    continued after it, sends the revoked reader nothing written after.
  - A stalled peer, which summarizes but reads nothing for 60 s, is
    queued at most three responses: the first, and one each time the
    send timeout drains its queue.
  - The bound: continuation stops once 4,096 entries are in transit.
  - Expiry: a departed peer's state is kept 30 s and forgotten after; its
    kept page is not continued after 30 s. A peer that returns within
    30 s is not sent entries in transit until two of its summaries cover
    them.
  - Entries first sent by a continued page, for a summary that arrived
    while responses waited, are passed over like others. Before this
    change their time in transit started at zero, so the peer's next
    summary offered them all again.
- The catch-up benchmark at 128 KiB/s and unlimited bandwidth, and the
  8,000-message delivery benchmark, as listed under [Results](#results).
- Mixed-version sync in both directions with the build before this
  decision (`scripts/release-upgrade.py --mixed compatible`): passed at
  low load. Under a load average above 15 both builds failed some runs at
  the script's fixed 30 s wait.
- Release daemons over loopback, as listed under [Results](#results).
- `benchmark_idle`, three alternating 24 s windows per build against
  `64e37341`, sampled with the `pmu` reader between the markers. Medians
  (ranges): interrupt wakeups 4.71 (4.71–5.08) and 5.00 (4.71–5.00) per
  second; CPU 2.19 (2.03–2.31) and 1.98 (1.96–2.14) ms/s; 1.01
  (0.93–1.02) and 0.95 (0.88–0.97) million instructions per second;
  footprint 7.9 MB in both. The hub sent 8 sync frames in 24 s before and
  4 after, since counter-summaries to a peer it had just summarized are
  no longer sent.
- A link with latency, with sends that end on acknowledgement: the bound
  caps throughput, to 51% of 1,048,576 bytes per second at a 100 ms round
  trip and 20% at 400 ms, as listed under
  [Link with latency](#link-with-latency).

Required before acceptance:

- A decision on the cap measured on a link with latency: a bound that
  follows the bandwidth-delay product, or the cap accepted.
- Daemon and mailbox checks: push and fork latency during a bulk
  response, queue memory with a stalled peer, mailbox fairness between two
  members, and catch-up while ADR 0038 holds the sender's endpoint.
- Release daemons over a controlled link, an iroh relay and a restarted
  mailbox, as [ADR 0084](0084-end-to-end-performance.md#verification)
  requires.
