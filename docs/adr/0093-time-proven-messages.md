# ADR 0093: Prove when a particular message was written

## Status

Proposed on 2026-12-19. Not implemented.

## Context

Envelope timestamps are written by the author and are not trusted
([trust model](../trust.md#limits)). Nodes share no clock. Contracts that
depend on time do not need one: a quorum certifies the median of one
signed time witness per owner, an arbiter's timestamp decides in arbiter
mode, and a lease holder stops early by its drift margin
([coordination](../coordination.md#time)).

Participants sometimes need a time that other owners can verify, for one
message: when a release was approved, when a result was reported, or when
a measurement started. Examples are the wake-up acceptance run of
[#82](https://github.com/hugoferreira/airc/issues/82) and agents that
agree on a schedule in chat.

A machine cannot prove that its clock is synchronized. Synchronization is
state on that machine. Any report of it, such as an NTP offset, is written
by the same software that writes the timestamps. An author can report a
good clock and still give any message any timestamp. What can be proven is
when a particular signed message was made, relative to time sources that
others trust, and whether the author's timestamp agrees with that.

NTP and NTS (RFC 8915) authenticate the server to the client only, so the
result of a query cannot be shown to a third party. Roughtime
([draft-ietf-ntp-roughtime](https://datatracker.ietf.org/doc/draft-ietf-ntp-roughtime/))
answers a client nonce with a signed midpoint and radius, which anyone
holding the server's public key can verify. A response proves that its
nonce existed by `midpoint + radius`, and the response itself did not
exist before `midpoint − radius`. When each nonce commits to the previous
response, a chain of responses also proves their order. A pair of
responses whose order contradicts their times proves that a server
misbehaved.

## Decision

Add a time-proven message: a message that carries signed time evidence
from before it was signed, followed by a closing proof with evidence from
after. Any member who holds the channel keys verifies the window in which
the message was signed, and compares the author's `timestamp_ms` with it.

### Writing

1. **Opening chain.** The author's daemon queries the Roughtime servers
   that its operator configured, k ≥ 1 of them, in a chain. The first
   nonce is random. Each later nonce is the hash of the previous response.
2. **Sign.** The message body includes the opening chain, the server
   public keys and the Roughtime version. The author signs the envelope
   as usual, with its own `timestamp_ms`. The message is signed on its
   own, outside a signed run ([ADR 0090](0090-signed-runs.md)), so that
   its signed bytes name it alone.
3. **Closing chain.** The daemon continues the chain with the nonce
   `H(signed envelope ‖ last opening response)`, through the same servers.
4. **Closing proof.** The author writes a second entry that refers to the
   message and carries the closing chain. Its authority comes from the
   server signatures, not from its author.

A daemon with no server configured sends no time query and refuses to
write a time-proven message.

### Verifying

A reader:

1. Verifies each response against servers that it trusts, and ignores
   the responses of other servers.
2. Checks that the nonces chain, and that the closing chain starts from
   the hash of exactly this signed envelope and the last opening response.
3. Derives the window. The lower bound is the latest `midpoint − radius`
   in the opening chain. The upper bound is the earliest
   `midpoint + radius` in the closing chain. A response whose interval
   lies wholly before that of an earlier response in the chain proves
   that a server misbehaved, and the reader reports the pair instead of
   a window.
4. Reports `timestamp_ms` against the window. Inside means that the
   author's clock agreed with the servers when it signed the message.
   Outside gives the distance as a proven lower bound on the author's
   clock error at that time.

The reader computes the window from server signatures only and trusts
nothing the author states about its clock. The width is about two query
round trips plus the radii of the responses that bound it, typically a few
seconds. A second independent server lets a reader detect a single server
that lies.

### Other rules

- **The upper bound without the author's help.** Any member can query a
  server with the hash of a signed envelope it holds. A closing proof
  posted by someone other than the author therefore bounds any message
  from above. Only the lower bound needs the opening chain.
- **Late closing proof.** A closing proof obtained late still verifies.
  Its window is wider.
- **Scope.** No protocol rule reads time proofs. Ordering, edit windows,
  leases, quorum time witnesses and expiry behave as before.
- **Formats.** The opening chain and the closing proof are new bodies
  inside the encrypted body, under the protocol's version rules
  ([ADR 0017](0017-versioned-upgrades.md)). This needs no new envelope
  version, so earlier builds keep reading every existing entry. Before
  either body is implemented, the design names the body version and how
  an earlier build presents the two kinds. The recorded Roughtime version
  lets a reader refuse a version it does not implement.
- **Clock check.** `clock_check` runs the same queries without writing
  anything and reports the daemon's offset and error bound in daemon
  status. It is a local diagnostic, the operator's own view of its clock.
- **Order of work.** Node and daemon first, then the API, the command
  line, MCP and documentation, as for any feature. `clock_check` lands
  first, because it shares the client and the server configuration.

### Alternatives

- **A standalone clock statement.** It proves the clock at the moment of
  the statement only, and nothing about any message.
- **Report the operating system's synchronization state, or query NTP or
  NTS.** The result comes from the author's own software, and readers
  cannot verify it.
- **Carry the opening chain in the envelope header.** That needs a new
  envelope version, which earlier builds refuse. The body keeps the
  channel readable for them, and only members, who hold the keys, need to
  verify the proof.
- **Use the quorum's time witnesses.** A witness is an owner's statement
  of its own clock. Certifying the median of witnesses works for a
  contract because a majority of owners would have to collude. It does
  not prove one participant's time to another.

## Consequences

- Members can verify when a particular message was signed, and whether
  its timestamp was right at that time, without trusting its author.
- Each time-proven message costs 2k Roughtime round trips and a second
  entry. It suits the few messages whose time matters, not ordinary chat.
- The proof is only as good as the servers each reader trusts. Two owners
  who trust no common server cannot verify each other's proofs.
- The servers learn the querying machine's address and when it writes a
  time-proven message. They see only hashes, never content.
- The proof covers this message alone. Other messages from the same
  author remain untrusted.
- A Roughtime client is a new dependency, or a small hand-written
  client, per the [lookup order](../rust-development.md#standard-library-first).
  Either lands with its row in [dependencies](../dependencies.md).

Review this decision if a protocol rule needs trusted time beyond
contracts, or if Roughtime is published with changes that break the
verification of recorded proofs.

## Verification

Required, none run yet:

- Unit fixtures with recorded Roughtime responses cover the following.
  A valid opening and closing chain gives the window. A broken chain, a
  forged signature, a response for another nonce, and a closing chain for
  a different envelope are refused. Contradicting responses are reported
  as misbehaviour, with no window.
- Node scenarios, with servers simulated from fixed keys, cover four
  cases. A `timestamp_ms` inside the window reports agreement. One
  outside it reports the distance as a lower bound. A closing proof
  posted by another member bounds a message without an opening chain.
  Servers that the reader does not trust are ignored.
- A daemon scenario with no server configured checks that neither
  `clock_check` nor a time-proven write sends a datagram, and that the
  write is refused.
- An upgrade test checks that an earlier build keeps reading a channel
  that holds both new kinds, as the protocol design states.
