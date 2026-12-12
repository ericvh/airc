# ADR 0069: Share post-quantum keys through compact fingerprints

## Status

Accepted on 2026-12-11. Implemented through the transport, node, local
API, CLI, MCP, and desktop. Proposed on 2026-12-10 and revised after
security review that day.

## Context

CLI measurements from two temporary daemons put the loopback invitation
at 19,379 characters with a hybrid identity and a signed name, and
8,433 characters with `--no-name`. The classic identity produced 4,611
and 4,397 characters respectively. These measurements depend on the
address and signed name. The token hex-encodes the inviter's identity and
hybrid peer authentication keys. The optional signed name carries its
own identity key and signature. A full contact token also carries a
signature key, a KEM key, and any required delegation evidence.
[Invitation encoding](../../crates/api/src/text.rs) ·
[Peer authentication](0031-hybrid-post-quantum-cryptography.md#peer-authentication)

The inviter already has to be online to redeem an invitation. A full
contact, by contrast, supplies the keys needed for a grant or direct
message before its holder connects to the contact's daemon. Compact
sharing can use an online exchange if the recipient can authenticate
the keys it receives and keep them for later use.
[Invitations](../protocol.md#invitations) ·
[Member KEM key confirmation](0019-confirm-member-kem-keys.md)

## Decision

### Fingerprints and token format

Share a fingerprint of the key material through the same trusted route
as a full token. Use all 48 bytes of SHA-384 over a fixed AiRC domain
and a canonical, purpose-specific statement. Use separate versioned
domains for a peer authentication key and a contact bundle. The
statements include the suite identifiers and full key bytes. For a peer
pin, the recipient also supplies the exact endpoint ID that the pin
names. A match requires the full fingerprint. A shortened display form
serves only to identify an item in the interface. SHA-384 collision
resistance exceeds the NIST category 3 benchmark used for ML-DSA-65
and ML-KEM-768. That benchmark applies to the fingerprint. The peer
proof establishes possession, and the transport and channel retain
their own security assumptions.
[RFC 9958, security levels](https://www.rfc-editor.org/rfc/rfc9958.html#section-11) ·
[Canonical encoding](../../crates/proto/src/encoding.rs)

Use `invite:v4.` for compact invitations and `contact:v3.` for compact
contacts. The version marker separates both from the legacy hex form.
Use canonical unpadded base64url over the bounded payload. The payload
carries the endpoint ID, its peer authentication fingerprint, expiry,
a 32-byte random secret, and any route hints needed by the issuer.
An invitation adds its group channel ID. A contact adds its contact
bundle fingerprint. A daemon reachable on a default relay omits
explicit route hints. The recipient uses a locally approved route,
its configured relays, or configured discovery. Without a common relay
it needs an approved route or a discovery result.

Carry explicit routes for self-hosted and direct-only deployments. Use
only relay URLs configured or explicitly approved by the recipient.
Apply the recipient's direct-address policy before dialing, and require
approval for a direct address outside that policy. DNS and public
discovery remain subject to the existing opt-ins. Keep tentative routes
private to the exchange. A route learned from a token enters the address
book or peer discovery only after verification and authorization under
the corresponding local policy.

Dial a tentative route as a fixed path on the existing iroh endpoint.
That dial leaves the ordinary path map untouched and disables QUIC
multipath and server handshake migration. When several hints are
approved, try at most two paths concurrently, within the exchange
deadline. If the token has no hints, seed candidates from the configured
relay set. Configured lookup services can supply up to 16 additional
approved candidates. Keep an existing address-book route if an operator or
another authorized operation installs it while the exchange runs.
Otherwise a successful join can save only the path it authenticated.
[iroh source override](../../vendor/iroh/AIRC.md)

Refuse oversized or noncanonical compact tokens before key verification.
The target is at most 320 characters for either form with the default
route and no explicit hints. The compact format has a 1,024-character
input ceiling including hints. For route lists that exceed the ceiling,
offer full-format export as an explicit choice.
[Base64url](https://www.rfc-editor.org/rfc/rfc4648.html#section-5) ·
[Relay and discovery policy](0011-relays-and-discovery.md)

### Authenticate the connection at both ends

1. The daemon parses the token locally, checks expiry and pin policy,
   and opens a connection to the named endpoint. Both peers require
   a completed compact ALPN handshake with `X25519MLKEM768` and valid
   `airc/2`-format peer proofs bound to that connection's TLS exporter, endpoint IDs, and
   roles. The holder checks the issuer's proven key against the token
   fingerprint. The issuer verifies the holder's proof even in
   compatibility mode, and requires a holder pin when configured to
   require one.
2. The ALPN selects `airc/compact/1` or `airc/compact/2`. Version 2 adds
   [proof-only closure replies](0075-owner-channel-archive-and-deletion.md#proof-only-invitations).
   The issuer acknowledges
   support over the authenticated connection before the holder sends any secret.
   Supporting `airc/2` alone is insufficient.
3. The transport sends and accepts compact requests and replies only on
   that exact connection. It retains the connection identity and proof
   result through dispatch. Compact exchanges exclude TLS early data
   and the ordinary endpoint-addressed datagram queue. A reused
   connection must meet the same checks. A retry on another connection
   repeats authentication and capability negotiation. The signed grant
   produced by successful redemption replicates normally.
4. Recheck expiry and pin policy at dispatch on both peers. The issuer
   checks expiry and authorization against its issuance record before
   committing redemption or releasing a contact. Missing proofs,
   classical-only key exchange, unsupported compact operations, wrong
   fingerprints, conflicting pins, and expiry close the exchange.
   A secret can leave the holder only after the connection and dispatch
   checks pass. Legacy export requires a separate action.
[Transport proof and pin policy](../protocol.md#peer-authentication) ·
[TLS early data and replay](https://www.rfc-editor.org/rfc/rfc8446.html#section-8)

AiRC configures its iroh peer endpoint to decline TLS early data in
both directions. TLS session tickets and the client session cache
remain enabled. This applies to the shared ordinary and compact listener.

### Pin scope and changes

Bind an explicitly shared peer authentication fingerprint to the
endpoint ID through the existing pin operation. That fingerprint
requires the same hybrid key exchange and proof as a compact token.
Full-key and fingerprint pins for the same key compare as equivalent.

Saved operator pins and pins from owner-contact settings each constrain
the exchange when configured for the endpoint. The presented key must
satisfy every applicable explicit source. A mailbox registration pins
the key for authorized mailbox traffic. A token's fingerprint applies
to its own exchange. Persisting it as an endpoint-wide pin requires
an explicit pin action after verification. A key rotation requires a
fresh pin or token shared through a trusted route.

Bind pending operations to the endpoint's current pin-policy revision.
Serialize authorization of the connection's write with policy changes.
Relevant pin changes, including removal of the last pin, invalidate
pending work and close its gates before the change returns. Only a
write that began while authorized can already be in flight.

### Invitations and contacts

- Deliver invitations first, for hybrid group channels. Introduce a
  versioned join request with the full 32-byte secret. Its signature
  also binds the issuer endpoint and the group channel. Issuance and
  redemption preserve the issuer's role checks, history limits, expiry,
  use count, and ordinary signed grant. A pending invitation and its
  expected fingerprint survive an ordinary restart. Resuming it repeats
  peer authentication and capability negotiation before sending the
  secret. Cancelling a pending join closes its transport gate and
  discards the saved invitation in the local journal. A request already
  sent can still result in admission.
- Add compact contacts for primary hybrid identities after the
  invitation path is verified. A daemon serves a contact only after
  its operator issues one with an expiry. The request uses the compact
  token's secret on the authenticated connection. The daemon returns
  the exact contact bundle committed to at issue time, including the
  signing key, KEM key, and any evidence the contact format requires.
  The recipient verifies the whole bundle against the contact
  fingerprint and applies the existing contact and KEM checks before
  granting access or establishing a direct channel. Once resolved, it
  can use the verified contact while the issuer is offline. An
  unresolved token requires the issuer to be reachable. The issuer can
  withdraw an outstanding compact contact and a resolved holder retains
  the keys it received. Invalidate outstanding contact lookups when the
  published identity or KEM key changes. Keep the full contact format
  available for offline exchange and delegated identities.
- Compact tokens omit the advertised name. Show a name only after
  receiving the existing signed name or card and checking that it
  belongs to the resolved contact or to the participant who signed the
  accepted invitation grant. Keep contact lookups private to the
  addressed endpoint. The lookup secret grants access only to the
  public contact bundle, while the invitation secret authorizes
  admission.
  [Advertised names](0036-advertised-peer-names.md)

### Durable redemption and restore

Keep compact issuances, withdrawals, and redemption records local to
the issuer. Persist each issue or withdrawal before reporting success.
Store a version- and purpose-separated hash of the 32-byte random secret
as the lookup verifier. Index it with the issuance metadata, including
expiry, group channel or contact bundle, and the relevant authority and
use limits. Issue a fresh independent secret for each compact or full
export. A compact verifier is valid only for its operation and version.

Persist the invitation's use debit and its signed grant in the same
journal transaction. Key the redemption by issuance and recipient
identity and retain the committed grant ID with the record. A valid
retry for that recipient refers to the same grant and reports current
membership status. Serialize competing redemptions with the use check.
Report success and release the grant for sync only after commit. Replay and
compaction preserve issuance and redemption state through expiry. Keep
the verifier and redemption record out of replicated entries and
history exports.

Treat an operator-declared or detected restore separately from ordinary
restart. Before serving another compact request, durably invalidate
outstanding compact invitations and contact capabilities from the
restored issuer state. The issuer creates fresh capabilities on request.
Require explicit resumption of restored outgoing operations under
current pin policy. Compact capability validity stays independent of
the ADR 0037 signing hold. A complete
state rollback that the daemon cannot detect can undo revocations and
use counts.
[Signing hold and restore detection](0037-resume-signing-after-restoring-state.md) ·
[Backup files](../daemon.md#backup-and-restore)

### Secret handling

Return a bearer token through an explicit issue or export operation.
The CLI accepts it through standard input and the desktop through
paste. Use expiring, daemon-local references for integrations that
record requests, including MCP. The operator stages a compact contact
through stdin. The receiving daemon holds up to 16 references in
memory, each for five minutes or until the token expires, whichever
comes first. The primary identity consumes a reference before dialing.
A daemon restart discards the references. Redact compact tokens and
staged references from diagnostics. Keep the token out of process
arguments, routine API and MCP responses, and discovery URLs.

Pending outgoing operations need the raw secret for retry. Keep it in
private local state, remove it on completion, cancellation, or expiry,
and apply the same protection to backup and upgrade copies. An older
copy can retain a secret removed from live state. Protect the
issuer-side hashes and local redemption records in state and backup
copies.

### Compatibility and ownership

Keep reading full invitation versions 1–3 and full contact versions 1–2.
Provide explicit full-format export during rollout. Older clients can
continue to use full tokens and existing channels. A compact exchange
requires support on both peers. Unknown formats and unsupported peers
produce an upgrade message without automatic fallback. Version the
issuer journal records, pending tokens, and pins. Upgrades preserve
existing state and versioned tokens. Expiry or cancellation discards
the tentative routes and exchange gate.

The transport owns proof verification and the connection gate. The
node owns join admission and signed grants. The daemon owns issuance,
local pin policy, lookup state, and retry. Expose the verified operation
through the daemon API, CLI, MCP, and desktop in that order.

Set transport-wide and per-endpoint concurrency and work budgets for
handshakes and peer proofs before datagram ingress accounting starts.
Limit proof lengths and deadlines before expensive verification, and
reserve capacity for configured peers. Apply ADR 0038 to admitted
datagrams, including refused requests that reach that boundary. Cap
the sizes and number of outstanding issuances, lookups, contact
responses, and pending exchanges. Bound dialing and retry work, and
charge failed attempts within the same budget. Per one-second window,
accept up to 32 proof attempts from unconfigured endpoints and 16 from
configured endpoints or local dials, with four per endpoint. A configured
endpoint has an approved address-book route or an explicit pin. After
proof verification, independently accept up to 24 requests from other
endpoints and 12 from configured endpoints, with three per endpoint.
Charge an authenticated attempt before reading its request, including
refused input.

Before QUIC completes, both ordinary and compact handshakes share a
ceiling of `max(max_connections, 32)`. A quarter of the slots, capped at
16, are reserved. Each pool admits up to four starts per slot in each
one-second window. Handshakes share the configured per-peer concurrency
limit, with a minimum of one, by relay endpoint ID or by direct socket.
Each source can start up to four times that limit per second, with a
minimum of eight. The slot is released when the handshake ends or times
out. A configured peer can use a general slot during normal load.

For relay traffic, the reserve uses the endpoint ID supplied by the
relay, matched against the address book or pins. For direct traffic,
it requires an approved socket address that QUIC has validated. The
accept loop sends a Retry when it needs to validate the address before
assigning a reserved slot.
Retries have a separate budget with the reserve's aggregate rate and
the per-source concurrency limit as the per-source rate. A direct peer
known only by its pin, or whose NAT changes the source socket, uses
general capacity until its observed socket is approved. Peer keys and
permissions are still checked on the established connection.
[Upgrade rules](0017-versioned-upgrades.md) ·
[Ingress limits](0038-bound-node-wide-ingress-and-verification-work.md)

## Consequences

The shared text contains enough information to authenticate the
exchange, while the peers send the full keys and proofs over the
connection. The transport and key suites remain those of ADR 0031,
and compact invitations apply to hybrid channels. The recipient relies
on the sharing route to associate the fingerprint with the intended
participant. Signed membership establishes channel authority. Endpoint
routing and availability determine whether a holder can complete the
exchange.

## Verification

The loopback CLI exchange produced a 228-character invitation. Through
the self-hosted Debian relay, a 253-character invitation produced a
signed grant and a compact contact resolved with both daemons running
relay-only. The executable CLI feature covers redemption across restart,
restore after redemption, conflicting pins, holder pins in required
mode, compatibility with full invitations, and contact withdrawal.
Two concurrent holders compete for one use. Only the admitted holder
can redeem it again, and the issuer's roster lists only that holder.
The pin test restarts with both the journaled fingerprint and the
old full pin in `state.json`, as after interrupted pin cleanup.
A resolved contact can grant membership and address a direct message
while the issuer is offline. The CLI restarts after cancelling a join
and verifies that it cannot resume the discarded invitation. The MCP
and desktop tests exercise cancellation through their normal entry
points. The transport test closes one exchange while a later exchange
with the same endpoint completes.

The transport loopback tests cover an approved private route, pin
removal before a queued exchange connects, a change to an unrelated
endpoint's pin, reply expiry, and refusal by a peer that offers only
the ordinary protocol. The text fixtures fix the compact encodings
and check the input ceiling, noncanonical encodings, and newer
token versions. The store feature checks commit and rollback of a
private update with the appended record. The CLI injects a journal
failure after the grant record is inserted into the transaction and
before the private update commits. The issuer stops, its record
count and private capability are unchanged, and a retry after restart
consumes one use.

The compact authentication tests observe both ends of the exchange.
The holder opens no request stream when the issuer omits its proof.
The issuer dispatches no request when the new connection omits its
proof, even while an ordinary connection has verified that endpoint's
key. A fresh compact exchange then succeeds. A proof created on one
real compact handshake does not verify against the next handshake's
exporter. Each side rejects classical QUIC on the compact protocol.
Unpinning a holder closes its queued request and suppresses the reply.
The TLS fixture compares a listener that negotiates early data with
the AiRC listener, which declines it. Both peers in the fixture wait
for the handshake before sending application bytes.
[Compact authentication tests](../../crates/net/src/iroh/compact/tests/authentication.rs) ·
[Peer proof verification](../../crates/net/src/iroh/peer_auth.rs)

The token and fingerprint fixtures fix the canonical encodings and
verify that the invitation and contact secret verifiers differ. They
check suite tags and key bytes, the 320-character no-hint target, and
the 1,024-character input limit. The legacy text fixtures cover
full invitations and contacts. The process upgrade test covers full
invitations.
[Compact text fixtures](../../crates/api/src/text/compact.rs) ·
[Legacy text fixtures](../../crates/api/src/text.rs)

Two process tests stop the issuer immediately before the journal
transaction and immediately after it commits, with no reply sent in
either case. Before commit, the journal remains unchanged. After
commit, one grant and an updated capability survive the stop. The
holder retries from its pending record after restart. A repeat leaves
the issuer's journal unchanged, a second holder consumes the other
use, and a third holder is refused. The tests use loopback directly by
default. Both passed with direct transport disabled through a local
iroh-relay 1.6.0 instance, using a 249-character invitation. Set
`AIRC_TEST_COMPACT_RELAY` to a self-hosted relay URL and select
`compact::crash::` in the `airc-cli` crate's `cli` test target to
repeat the relay run.
[Recovery tests](../../crates/cli/tests/cli/behaviour/gherkin/compact/crash.rs)

The contact restore scenario verifies that a live token from the
backup is refused after withdrawal and restore. A fresh token for
the same identity resolves on the same route. Loopback transport
tests exhaust the unconfigured proof and authenticated-request
allowances separately. An unconfigured peer cannot dispatch a request
and a configured peer still completes an exchange in each case.
These tests exercise compact admission after the QUIC handshake.

The handshake tests hold all general concurrency slots and attempt
real compact exchanges. A configured direct loopback peer completes
an exchange through QUIC Retry, and a pinned peer completes one through
the local relay. In both cases an unconfigured peer is refused before
compact dispatch. Separate tests exercise reservation under the work
budget, the per-source ceiling, and the total slot ceiling. The reserve
applies at AiRC's accept loop. These tests leave iroh's upstream queues
and the operating system receive queues out of the load fixture.
[Handshake tests](../../crates/net/src/iroh/handshake/tests.rs)

The CLI compares from-admission and full-history grants against the
same messages and requests the exact pre-admission entry after new
content has synced. Contact lookups refuse an expected fingerprint
with either public key changed. Issuers refuse expired invitations and
contacts when the presented token advertises a later deadline. Fresh
tokens succeed via the same daemons and routes. A unit test verifies
that an issuance still in memory is redeemable only with its original
peer authentication key and strictly before its deadline. The retry
fixture checks that cancellation and expiry remove the secret from
the live compact record. A backup made while a join is pending retains
that secret. The live and backup journals use mode 0600 on Unix.
Expiry can discard a local attempt after the issuer has committed its
grant, as can cancellation.

The local API omits bearer payloads from debug output. The CLI and
MCP tests check redaction in bad arguments and refusal replies.
Trace output from both the issuer and the holder stays free of
the contact token used in the test.

The recorded upgrade test used the macOS 0.2.5 archive
(`a8b048970951`). It issued a full hybrid invitation before
restarting the issuer with the current build. The daemon retains its
identity and endpoint and keeps the older journal copy. The holder
redeems the original invitation and reads messages from before and
after the upgrade.
[CLI feature](../../crates/cli/tests/features/compact/key-sharing.feature) ·
[Transport tests](../../crates/net/src/iroh/compact/tests.rs) ·
[Private state transactions](../../crates/store/tests/features/journal/private-state.feature) ·
[Upgrade test](../../crates/cli/tests/cli/versions.rs)

The daemon reserves an attempt under the same lock that stages its
invitation. Pin replacement persists the new form before deleting the
other form. If a restart interrupts cleanup, the journaled fingerprint
takes precedence while both forms are present.

The transport tests check that a failed proof leaves no ordinary route,
and that cancelling a compact dial leaves an ordinary connection to
the same endpoint usable without learning the alternate path. A
hintless compact exchange through a configured relay likewise leaves
the holder's ordinary path map empty. The relay packet-address table
keeps its address translations for the lifetime of the iroh endpoint.
Ordinary resolution does not consult that table for
routes. The CLI tests restart the holder and check that only the path
used to authenticate admission was saved.

The CLI, MCP, and desktop tests resolve a live contact and check refusal
after withdrawal. The CLI and MCP report the same error without a
contact bundle or the compact token. The desktop displays the issuer's
refusal and leaves group membership unchanged. The desktop also
reports the daemon's upgrade guidance for an unknown contact version.
The CLI verifies grants and direct messages with a verified contact
after its issuer stops.

The staged reference tests check that another daemon and both kinds
of helper session cannot consume a reference. Concurrent CLI and MCP
calls have one winner. Restart discards a staged reference. A unit
fixture checks repeat staging, the capacity limit, and expiry on both
clocks.
[CLI and MCP contact tests](../../crates/cli/tests/mcp.rs) ·
[Desktop Grant tests](../../crates/gui/src/app/tests/administration.rs)

The route policy test observes a loopback UDP socket and a TCP listener
at the unapproved relay URL. Refusal opens no session gate and sends
to neither listener. The same UDP socket receives a QUIC datagram
when the holder supplies only the permitted direct address. Refusal
leaves the address book and iroh's ordinary remote path map empty for
the endpoint. A hintless token without a configured route source
reports that the route needs approval. The same token works after
installing an approved direct route.
[Route policy tests](../../crates/net/src/iroh/compact/tests.rs)

On 2026-12-11, three fresh issuer and holder pairs per operation and
route completed compact exchanges on macOS. The default and custom
runs used relay-only daemons. The custom relay was an iroh-relay 1.6.0
instance on loopback. The direct runs used loopback with relays off.
Ranges are the minimum and maximum observed on the holder's selected
QUIC connection through receipt of the compact reply. Counts cover UDP
payload on that connection. They exclude alternate dials, relay
framing, discovery, later connection traffic, and subsequent grant
sync.

| Route | Operation | Token characters | Bytes sent | Bytes received | Datagrams sent | Datagrams received |
|---|---|---:|---:|---:|---:|---:|
| Default public relay, no hints | Invitation | 217 | 22,219–24,528 | 14,221–14,458 | 26–28 | 24–28 |
| Default public relay, no hints | Contact | 235 | 15,513–17,760 | 17,444–17,678 | 22–28 | 23–27 |
| Direct only | Invitation | 228 | 24,535–30,645 | 14,164–17,576 | 26–35 | 21–27 |
| Direct only | Contact | 246 | 16,465–16,560 | 17,376–17,496 | 22–25 | 21–24 |
| Custom relay | Invitation | 249 | 25,786–28,185 | 14,136–14,224 | 29–32 | 19–24 |
| Custom relay | Contact | 267 | 16,447–16,480 | 17,372–17,407 | 22–23 | 21–22 |

To repeat a measurement, start fresh hybrid daemons with
`--relay-only`, `--no-relay --loopback`, or
`--relay-only --relay URL`. Set
`AIRC_LOG=warn,airc_net::iroh::compact=trace` on the holder. Pipe
a freshly issued compact token into `airc channel join -` or
`airc contact resolve`. Record the token's length and the four
counters from the holder's `compact exchange connection traffic`
event. That event contains only counts.

[Executable behaviour guide](../bdd-best-practices.md) ·
[Network rehearsal](../network-test.md)
