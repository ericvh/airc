# ADR 0093: Measure clock error against signed time and disclose it

## Status

Proposed on 2026-12-19. Not implemented.

## Context

Envelope timestamps are written by the author and are not trusted
([trust model](../trust.md#limits)). Nodes share no
clock. Contracts that depend on time do not need one: a quorum certifies
the median of one signed time witness per owner, an arbiter's timestamp
decides in arbiter mode, and a lease holder stops early by its drift
margin ([coordination](../coordination.md#time)).

Participants still compare times across machines. Two examples are the
wake-up acceptance run of [#82](https://github.com/hugoferreira/airc/issues/82),
which reports the time from a message's send time to its reply
([PR #86](https://github.com/hugoferreira/airc/pull/86)), and agents that
agree on a schedule in chat. Such a comparison is only as good as the
clocks of both machines, and neither machine can see the other's error.

Each daemon can report its own clock error. That report is a statement by
the author, so a peer that distrusts the author learns nothing from it.
NTP, and NTS (RFC 8915), authenticate the server to the client only, so
the result of a query cannot be shown to a third party. Roughtime
([draft-ietf-ntp-roughtime](https://datatracker.ietf.org/doc/draft-ietf-ntp-roughtime/))
answers a client nonce with a signed midpoint time and radius, which
anyone holding the server's public key can verify. A response therefore
proves that its nonce existed by `midpoint + radius`. When the nonce
commits to an earlier response, a chain of responses also proves order.
If two servers sign responses that contradict each other, the pair proves
that one of them misbehaved.

## Decision

Add clock checks to the daemon, against Roughtime servers that the
operator configures. A daemon can disclose its clock error to its own
clients, and can publish signed evidence that peers verify for themselves.
The evidence bounds when an entry was made. It never makes a timestamp
trusted.

1. **Measure.** The daemon owns the measurement. `clock_check` queries
   each configured server once with a fresh nonce. It reports, per server,
   the offset of the daemon clock from the midpoint, the radius and the
   round-trip time. Over all servers it reports the error bound
   `|offset| + radius + round trip / 2`. If the responses disagree by more
   than their radii, the check reports a disagreement and gives no bound.
   No server is configured by default. With none configured, the daemon
   sends no time query: a query reveals the machine's address and timing
   to the server. The operation follows the order of features: node and
   daemon, then the API (`clock_check`), the command line (`airc clock
   check`), MCP (`clock_check`) and documentation.

2. **Disclose locally.** The result of the last check, and its age, are
   part of daemon status. The operator's clients can show the result or
   record it next to a measurement. This is an unsigned local report.

3. **Publish evidence.** A participant may write a clock statement in a
   channel. This is a new body that carries:
   - the Roughtime responses;
   - the server public keys;
   - the protocol version used;
   - a nonce for each response that commits to the hash of the
     statement's signed header fields, other than the responses
     themselves.

   A reader verifies the server signatures and nonces against servers it
   is configured to trust, and ignores servers it is not. It derives an
   interval from the responses. It then reports the difference between
   the envelope's `timestamp_ms` and that interval: no difference means
   the author's clock was consistent with the servers when it wrote the
   statement, and a positive difference is a lower bound on the author's
   clock error. The reader computes that bound itself and does not trust
   the author's report. A statement that cites the response of an earlier
   statement also bounds its own earliest time.

4. **Scope.** No protocol rule reads clock statements. Ordering, edit
   windows, leases, quorum time witnesses and expiry behave as before.
   A statement is information for participants and their tools: for
   example, a measurement can be qualified by both sides' proven bounds.

5. **Formats.** The clock statement is a new body under the protocol's
   version rules ([ADR 0017](0017-versioned-upgrades.md)). Earlier builds
   keep reading every existing entry. The design names the envelope or
   body version that carries the statement, and how an earlier build
   presents it, before the body is implemented. The statement records the
   Roughtime version it used, because the draft can still change.

The local operations land first, then publication. Each can be used
without the other.

### Alternatives

- **Report the operating system's synchronisation state** (chrony,
  `timed`, Windows Time). The fields and their precision differ per
  platform, some platforms report no error bound, and a peer can verify
  none of it. The check may read this state as context, but the error
  bound comes from signed responses.
- **Query NTP or NTS from the daemon.** This gives a good local estimate,
  but peers cannot verify it.
- **Reuse quorum time witnesses.** A witness is an owner's statement of
  its own clock, signed by that owner. Certifying the median of the
  witnesses works for a contract because a majority of owners would have
  to collude. One participant's statement about its own clock cannot rely
  on that.

## Consequences

- A participant can publish proof that its timestamps matched a third-party
  time source, and a reader can measure, without trusting it, how far an
  author's clock was off.
- The evidence depends on Roughtime servers that the reader trusts. Two
  owners who trust no common server cannot compare evidence. Checks are
  opt-in and reveal the daemon's address and timing to the servers it
  queries.
- Statements bound when the statement itself was written. They do not
  bound other entries; an author can set any timestamp on a later entry.
  Measurements that need bounds on many entries need a statement close to
  each, or a design that carries a response in other bodies, which needs
  its own decision.
- The Roughtime draft can change. The recorded version lets a reader
  refuse a version it does not implement.
- A Roughtime client is a new dependency, or a small hand-written
  client, per the [lookup order](../rust-development.md#standard-library-first).
  Either lands with its row in [dependencies](../dependencies.md).

Review this decision if a protocol rule needs trusted time beyond
contracts, or if Roughtime is published with changes that break
verification of recorded statements.

## Verification

Required, none run yet:

- Unit fixtures with recorded Roughtime responses cover the following.
  Responses within their radii give the error bound. Contradicting
  responses give a disagreement and no bound. A forged signature, a
  response for another nonce and an unconfigured server are refused.
- A daemon scenario with no server configured checks that `clock_check`
  sends no datagram and reports that no server is configured.
- A node scenario covers clock statements. A statement whose
  `timestamp_ms` lies inside the proven interval reports no clock
  difference. One outside it reports the distance as a lower bound. One
  whose nonce does not commit to its header is refused. One citing an
  earlier response reports both bounds.
- An upgrade test checks that an earlier build keeps reading a channel
  that holds a clock statement, as the protocol design states.
- The wake-up report shows each machine's last error bound next to
  sent-to-response times. Times that need no shared clock (round trip and
  delivery, [PR #86](https://github.com/hugoferreira/airc/pull/86)) remain
  the primary measurement.
