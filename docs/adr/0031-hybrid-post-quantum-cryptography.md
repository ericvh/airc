# ADR 0031: Adopt hybrid post-quantum cryptography

## Status

Accepted on 2026-12-09. Hybrid peer QUIC, suite `0x0003` (composite
ML-DSA-65 and ECDSA P-384 with X-Wing), and peer authentication on `airc/2`
are implemented. Migration of existing group and direct channels to `0x0003`
is implemented, including suite notices from peers whose build lacks the
successor suite. The mailbox's persistent peer authentication key is
implemented (amended 2026-12-09, [ADR 0007](0007-keyless-mailbox.md#amendments)).
Self-hosted relay, legacy peer, authenticated offline delivery, and
constrained-path results are recorded under Verification.
[Roadmap](../roadmap.md#hybrid-post-quantum-cryptography)

## Context

AiRC defaults to the Ed25519/X25519 suite `0x0001`. The opt-in `0x0002`
suite signs with ML-DSA-65 and wraps channel epoch keys with ML-KEM-768.
Iroh previously used the Rustls ring provider and classical QUIC key
exchange groups. Changing a channel's suite and changing the peer
handshake protect different data and have different compatibility
requirements. [Shipped suites](../crypto.md#suites) · [iroh endpoint setup](../../crates/net/src/iroh.rs) · [Rustls ring key exchange groups](https://github.com/rustls/rustls/blob/v/0.23.48/rustls/src/crypto/ring/mod.rs#L178-L182)

The December 2026 NSA advisory urges National Security Systems to
accelerate post-quantum deployment. Valsorda's discussion motivates
prioritizing recorded traffic and treating authentication as a separate
upgrade. AiRC's choices here address its peer transport and signed author
logs. CNSA 2.0 compliance is outside the scope of this decision. [NSA advisory](https://media.defense.gov/2026/Dec/01/2004039413/-1/-1/0/CSA_Immediate_Actions_Push_Toward_PQC.PDF) · [Valsorda's analysis](https://words.filippo.io/nsa-advisory/) · [NIST ML-KEM](https://csrc.nist.gov/pubs/fips/203/final) · [NIST ML-DSA](https://csrc.nist.gov/pubs/fips/204/final)

## Decision

### Peer key exchange

Prefer the TLS 1.3 key exchange group `X25519MLKEM768` in end-to-end iroh
peer QUIC. Configure a provider that implements RFC 10024 for every
endpoint, including mailboxes. Report the key exchange group actually
negotiated. During rollout, permit
classical negotiation in compatibility mode and label those connections
accordingly. `--require-hybrid` admits a peer after its QUIC handshake only if the
negotiated key exchange group is `X25519MLKEM768`. The check covers both dialing and
accepting endpoints before AiRC opens or reads protocol streams, including
mailbox connections. The provider retains classical key exchange groups for iroh's relay
HTTPS and DNS clients. This phase can ship independently of channel
migration. Iroh continues to authenticate endpoint keys with Ed25519. [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html#section-4) · [AiRC transport](../architecture.md#iroh-transport)

### Peer authentication

A separate, mutual AiRC protocol step runs inside each peer QUIC connection
while iroh endpoint keys remain Ed25519. Each node signs, with its peer
authentication key, the TLS 1.3 exporter of that connection, both endpoint
keys, and its role. A peer authentication key is a dedicated key of the
hybrid suite with its own signing domain. An endpoint key and a replayable
`TransportBinding` alone do not prove current possession of a key.

| Element | Rule |
|---|---|
| Negotiation | A dialer offers the ALPNs `airc/2` and `airc/1`; an acceptor selects `airc/2` when offered. `airc/2` is `airc/1` with peer authentication first. An earlier build selects or offers only `airc/1`, which tells a newer build that the peer has no proof to give, without a timeout |
| Proof | On `airc/2` the dialer opens one bidirectional stream. Each side writes one `PeerAuthProof`, version 1, postcard: the signer's peer authentication key and a signature under the signing domain `airc/peer-auth/v1` over the statement (version, 64 exporter bytes, dialer endpoint key, acceptor endpoint key, signer role). The exporter label is `EXPORTER-airc-peer-auth-v1` with an empty context. A proof is at most 8 KiB and must arrive within 10 seconds. With `--require-peer-auth` the acceptor writes its proof only after the dialer's verified and a pin names it, so an unpinned dialer does not learn the acceptor's key |
| Checks | The key is of the hybrid suite, the role is the sender's role, the endpoint keys are those of this connection, and the signature verifies. A proof from another session, a reflected proof, and a proof for other endpoint keys fail |
| Trust | A key is trusted for an endpoint when a pin names it: from a pairing in `owner-contacts.yaml`, from an invitation that carries the inviter's key, or from `airc peer pin`. A verified proof with a key that no pin names is reported as unpinned |
| Admission order | Without `--require-peer-auth`, datagrams pass while the proofs are exchanged and the result is reported. With it, a connection on `airc/1`, a failed proof, and an unpinned key close the connection before any datagram reaches the node, so no sync message, invitation secret, or mailbox content is exchanged first. An invitation's holder is admitted only after its inviter's key verified |
| Diagnostics | `peer list` reports the negotiated key exchange group and the peer authentication result separately: `authenticated`, `unpinned`, `absent` for `airc/1`, or `failed` |
| Rotation | `airc peer auth rotate` replaces the key in the key file. Pins of the former key then fail, and each peer replaces its pin out of band. A node never accepts a new key on the strength of the former one |

Trust anchored in an owner key history is not implemented: owner key
histories carry no peer authentication key. `--require-peer-auth` implies `--require-hybrid`.
Invitation tokens of versions 2 and 3 carry the inviter's key; earlier
builds refuse them. An inviter in required mode admits an invitee only if it pinned
the invitee's key itself. A mailbox keeps its peer authentication key in
`peer-auth.key` in its state directory and prints it with
`airc mailbox status`, so a node in required mode pins it as it pins a
daemon's; the mailbox itself runs in compatibility mode (amended
2026-12-09, [ADR 0007](0007-keyless-mailbox.md#amendments)).
[TLS 1.3 channel binding](https://www.rfc-editor.org/rfc/rfc9266.html#section-2) · [Exporters](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.5) · [Current identity binding](../../crates/proto/src/binding.rs)

ADR 0069 applies this proof to compact invitations and contact
lookups. It requires the authenticated hybrid connection at both ends
of each compact exchange. [ADR 0069](0069-compact-post-quantum-key-sharing.md#authenticate-the-connection-at-both-ends)

### Channel encryption

Use X-Wing (`MLKEM768-X25519` in the CFRG draft) as the KEM of the hybrid
suite. Each recipient gets an encapsulation in its wrap. Keep the wrap bound
to the channel, author, log position and recipient, and use the resulting
secret to protect the existing control and content epoch-key bundle. Use
X-Wing's specified combiner and encodings, as in CFRG revision `-04`,
implemented by RustCrypto X-Wing 0.1.1. A later revision that changes the
combiner or the encodings is a different KEM and gets a new suite ID.
Decapsulation refuses a non-contributory X25519 result, so all
implementations agree on which wraps open; an honest sender never produces
one. Parsing an encapsulation key applies the FIPS 203 modulus check to its
ML-KEM part. ChaCha20-Poly1305 continues to seal channel
bodies with symmetric epoch keys. A recipient's long-lived decapsulation key
can still open recorded wraps addressed to that key. [CFRG draft and vectors](https://datatracker.ietf.org/doc/html/draft-irtf-cfrg-concrete-hybrid-kems-04#section-4.2) · [Epoch keys](../crypto.md#keys)

### Entry and ACL operation signatures

Use the RFC 10073 `id-MLDSA65-ECDSA-P384-SHA512` composite construction for
identity signatures in the new suite. ML-DSA-65 retains the existing
parameter set and keeps entries smaller than the RFC's ML-DSA-87 profile
with P-384. P-384 gives a larger classical security margin than the
standardized Ed25519 pairing with ML-DSA-65.
Generate fresh component keys for the composite. Apply the RFC construction
and component encodings to AiRC's existing domain-framed canonical signing
input with an empty RFC application context. Pure ML-DSA takes the RFC
algorithm label as its context. The suite stores a 32-byte ML-DSA seed
and a 48-byte P-384 scalar internally. The RFC's external format encodes the
P-384 private key in DER. Verification requires both component signatures.
The signer emits low-S ECDSA signatures. Verification accepts either `s` or
`n − s`, as RFC 10073 does, so other implementations' signatures verify. A
second encoding of a signature changes no ID, because envelope, owner record,
and migration IDs hash the signing input, and a fork proof needs two
different IDs; stored bytes of one envelope can still differ between
replicas. Both components sign deterministically (RFC 6979 for ECDSA).
FIPS 204 recommends hedged ML-DSA against fault and side-channel attacks; a
hedged signer needs entropy in the suite interface and no new suite ID,
since verification is the same. Use the composite for envelopes and ACL
operations, including the genesis, admissions, removals, and seat rotation.
Require it on the delegations and rotation consents that authorize those
writes. The successor's roster and admissions bind members and
delegates to fresh keys for the new suite.
[RFC 10073 construction](https://www.rfc-editor.org/rfc/rfc10073.html#section-3) · [RFC 10073 parameters](https://www.rfc-editor.org/rfc/rfc10073.html#section-6) · [AiRC signing](../crypto.md#signing)

### Suite and channel migration

Register the KEM and the composite signature together as suite `0x0003`,
`hybrid`. Use ChaCha20-Poly1305 for sealing and BLAKE3 for AiRC's suite hash
and KDF. New channels may select it with `--suite hybrid`.
Existing group and direct channels move to it by migration. The migration
certificate pins the successor's suite, roster, and boundary. Create
fresh signing and KEM keys and wrap the first successor epoch only to approved
active recipients. Keep readers of the original suite for source history and apply the source
channel's history access when delivering its epoch keys.
Each entry keeps its original bytes, ID, and cryptographic verification
rules. Accept a migration certificate only under a migration policy authenticated
independently of the source.
Extend [version notices](../protocol.md#version-notices) to report an
unsupported successor suite over a working peer connection. A peer that cannot
complete the required QUIC handshake gets a transport diagnostic instead.
[Pinned suites](0012-pinned-suites-and-seat-rotation.md) · [Certified cutover](../identity-recovery.md#certified-channel-cutover) · [Upgrade policy](0017-versioned-upgrades.md)

## Consequences

Hybrid QUIC protects newly negotiated sessions against passive collection
followed by a break of X25519. Peer authentication addresses active impersonation
separately. Archived envelopes and key wraps retain the
protection of their original suite, including copies held by mailboxes
and copies already collected by another party.
The new suite protects the epochs of the successor channel. It retains AiRC's
epoch-based key access and forward-secrecy limits. Hybrid key shares, wraps,
and signatures increase handshake, replication, and storage costs.
No external cryptographic review of the suite or of peer authentication has
taken place; one is advisable before the suite is relied on.
[Cryptographic limits](../crypto.md#limits)

## Verification

A daemon of a build from before peer authentication (`bf40301`, ALPN `airc/1` only) is reported `absent` by a daemon in compatibility mode and refused by one in required mode (`a_build_without_peer_authentication_is_absent_or_refused`). Run on 2026-12-09 on macOS arm64 against `ac7627c` (sync 10), with earlier builds of this repository as the peer, loopback, no relay. Tests in `crates/cli/tests/cli/versions.rs`, ignored by default and driven by environment variables naming the earlier binary.

| Area | Required before rollout |
|---|---|
| Peer key exchange | Inspect the negotiated key exchange group at both ends of direct and relayed peer QUIC sessions. Run with public and self-hosted relays, exercise reconnection and an older peer, and verify that required mode rejects a classical connection in both directions. Measure handshake latency and bytes on constrained paths. |
| Peer authentication | Require both signatures and a trusted peer key on each side. Reject proofs from another session, reflected proofs, unknown and retired keys, and attempts to fall back before sync or mailbox traffic. Verify pairing and authenticated rotation on both direct and relayed paths. |
| Channel encryption | Verify published KEM vectors and cross-implementation interoperability. Exercise altered encapsulations and cross-channel, epoch and recipient substitution. Run group and direct epoch-key delivery through an upgraded mailbox. Check envelope size and wrap batch limits at the supported recipient count. |
| Entry and ACL operation signatures | Verify RFC vectors and independent interoperability. Reject a proof with either signature missing, invalid or bound to another domain or suite. Exercise envelopes, grants, rotation consents and delegation verification. Measure signature verification, sync and journal replay costs. |
| Migration | Migrate group and direct channels across restarts with a peer that upgrades late. Verify that the retired recipient cannot open the successor's first epoch and that entitled readers can still open unchanged predecessor envelopes and attachments. Check that stale peers receive an upgrade notice and that authenticated cutover refuses a substitute suite. |

Loopback transport tests inspect the key exchange group at both ends of direct and
relay-only sessions and after reconnecting. They also exercise compatibility
with a ring-based endpoint and rejection in both directions in required mode.
Two daemons running on the same host completed the signed receipt chain
through the public iroh relay with required mode enabled. Both reported
`X25519MLKEM768`. A pre-hybrid binary connected in compatibility mode using
`secp384r1`. Required mode refused it with `peer_hybrid_required`.
[Transport tests](../../crates/net/tests/iroh.rs)

Suite `0x0003` matches all ten CFRG -04 Appendix B.2 vectors in both Rust
and CIRCL 1.6.3. A CIRCL fixture with distinct randomness for the two
KEM components checks encapsulation order. Rust verifies the RFC 10073
Appendix E signature. CIRCL and Go verified a signature of the earlier
private suite with the published key, before low-S signing. Low-S
signatures of suite `0x0003` were verified again with CIRCL (below).
Protocol tests reject altered wraps and
changes to their channel, author, log position or recipient. One signed
256-recipient fresh epoch update fits the envelope limit. Simulated direct
peers exchange messages, and offline group members recover messages and
epochs through a keyless mailbox.
[Interoperability fixtures](../../crates/crypto/tests/fixtures/hybrid/README.md) · [Protocol tests](../../crates/proto/tests/features/keys/sealing.feature) · [Replica tests](../../crates/node/tests/sim.rs) · [Mailbox tests](../../crates/node/tests/sim/mailbox.rs)

The signer emits only low-S ECDSA, and a high-S re-encoding of each of 32
signatures verifies. Decapsulation refuses a low-order X25519 share. A signed
256-recipient fresh epoch update is 840,373 bytes as a sync datagram, within
the 960 KiB limit. Loopback transport tests authenticate pinned keys at both
ends and close the connection when a pin is removed; report `unpinned` keys;
report `absent` for an `airc/1`-only endpoint in compatibility mode and
refuse it in required mode in both directions; refuse a wrong pin, a proof
from another session, a reflected proof, and a malformed proof; and deliver
no datagram before authentication in required mode. Process tests cover
`peer pin`, `unpin`, `auth show`, and `auth rotate`, invitation pins,
required mode, and the `keys.json` 2→3, `state.json` 4→5, and
`owner-contacts.yaml` 1→2 upgrades. A mailbox process test delivers
between two members in required mode that pinned the mailbox's key and are
never online together, across a mailbox restart
([mailbox scenario](../../crates/cli/tests/features/mailbox/offline-delivery.feature)). Relayed paths
were rehearsed on 2026-12-10 through Debian-hosted iroh-relay 1.6.0.
Mac and Linux peers and peers on separate Docker bridge networks completed
the signed receipt chain with `--relay-only --require-hybrid`. Both endpoints
reported `X25519MLKEM768`. A Linux mailbox restarted between authenticated
deliveries in a hybrid-suite group. The two members were never online
together and each recovered the other's message. Both pinned the mailbox
key and reported `authenticated` and `X25519MLKEM768`.
[Network results](../network-test.md#results)

Through the same relay, `bf40301` negotiated `X25519MLKEM768` and was
reported `absent` in compatibility mode. Required authentication refused
it. A Linux AiRC 0.1.0 client negotiated `secp384r1` in compatibility
mode. Both `--require-hybrid` and `--require-peer-auth` refused it. A fresh
connection after key rotation refused the old pin and authenticated after
the replacement pin was installed.

The instrumented trial on Debian x86-64 measured three connections per
condition, from `peer add` until both daemons reported authentication. A
TCP proxy to the LAN relay added 60 ms per read of up to 4 KiB and paced
each direction at 64 KiB/s. Both endpoints reported `X25519MLKEM768` in
every trial.

| Proxy | Median setup | TCP bytes toward relay, median | TCP bytes from relay, median |
|---|---:|---:|---:|
| Unshaped | 624 ms | 33,733 | 33,488 |
| Delayed and paced | 2,123 ms | 30,298 | 30,138 |

The byte counts include relayed TCP payload during the measurement window,
including peer authentication and any initial sync traffic.

On 2026-12-10, 256 low-S composite signatures from four keys, with payloads
of 0 to 441 bytes, were verified outside AiRC
([`scripts/composite-interop.py`](../../scripts/composite-interop.py)). The
script builds the RFC 10073 message representative itself. pyca/cryptography
51 and the OpenSSL 4.1.1 command line accepted both components; CIRCL
v1.6.5 accepted every ML-DSA-65 component and Go 1.27.4's `crypto/ecdsa`
every ECDSA component, neither using OpenSSL. Every `s` was at most n/2.
All verifiers refused a changed message; pyca also refused a wrong ML-DSA
context and a changed ML-DSA byte. A corrupted ML-DSA byte and a corrupted
ECDSA byte each failed in every verifier of that component. CIRCL has no
composite scheme, so the composite construction is checked against RFC 10073
as read here, not against a second implementation.

Suite migration tests move groups from `0x0001` and `0x0002` to `0x0003`
with a peer that upgrades late, and a direct channel across a restart.
Retired keys do not open the successor's first epoch, and predecessor
envelopes and attachments keep their IDs and bytes. A node whose registry
lacks `0x0003` reports a [suite notice](../protocol.md#unsupported-successor-suites)
and joins after an update. A cutover refuses a substitute suite. A process
test migrates a classic channel with `--suite hybrid`.
[Suite migration tests](../../crates/node/tests/sim/suite_migration.rs)

Signature, sync, and replay costs were measured on an Apple M1 Pro (macOS
27, rustc 1.100.1, release profile), master `b4dbe4c` before and this
change after, three interleaved runs each. A hybrid signature costs 938 µs
and a verification 814 µs, against 14 µs and 38 µs for the classic suite;
P-384 verification is about 80% of the hybrid verification
([costs](../crypto.md#hybrid-suite)). In `benchmark_retractions`, one
writer sends 2,000 messages, retracting 500 and editing 250, and a member
admitted afterwards catches up and replays its 2,753 journal records:

| Per entry, µs | Classic before / after | Hybrid before / after |
|---|---|---|
| Write a message (sign, seal, store) | 29–65 / 29–31 | 3,076–3,261 / 1,438–1,460 |
| Write a retraction | 427–1,243 / 34–36 | 3,600–4,062 / 1,453–1,467 |
| Catch-up sync | 136–370 / 63–64 | 1,006–1,296 / 916–935 |
| Journal replay | 124–160 / 50–51 | 945–1,452 / 854–1,073 |

Signature verification is most of a hybrid catch-up and replay: journal
replay verifies each record again. A hybrid checkpoint of that replica
holds 11.9 MB of state against 0.72 MB for classic: the state keys two
indexes by author key and log position or retry key, and a hybrid key is
2,049 bytes. The store compresses the state. Changing that layout changes
the checkpoint format.

Sync 10 (summaries with bare positions, and the walk in two passes) came
after those measurements, and the benchmark turns the joiner's quota off
and adds a pattern that retracts one block of 400 messages. Measured at
`03a098f` and after the later read and recheck changes, three interleaved
runs each, catch-up per entry (`benchmark_delivery_and_catch_up` for the
case without retractions, 2,000 messages):

| Catch-up per entry, µs | `03a098f` | After |
|---|---|---|
| Classic, spread retractions | 66–68 | 60–61 |
| Classic, one block | 62–65 | 57–59 |
| Hybrid, spread retractions | 938–946 | 893–924 |
| Hybrid, one block | 904–913 | 882–906 |
| Classic, no retractions | 73–76 | 67–71 |

Envelope signature verification is 57–65% of a classic catch-up.
Comparing summaries with the log and building them, which sync 10 extends
with bare positions, is 4–6% in all, and was left as it is. Verifying the transport bindings that every `Sync`
frame repeats was 6% of the catch-up without retractions; a node now
verifies the same binding once.

Re-measured at `97f6688`, after sync 10's bare ranges gained the ID of
their last header, and after the change that shares envelopes with read
items. Instructions retired by a whole benchmark run (`/usr/bin/time -l`;
classic suite, two runs each, within 0.3% of each other), at `c4cf21c`
(the measurements above), at `97f6688`, and after:

| Instructions, millions | `c4cf21c` | `97f6688` | After |
|---|---|---|---|
| `benchmark_retractions`, spread | 5,541 | 5,637 | 5,577 |
| `benchmark_retractions`, block | 4,772 | 4,849 | 4,822 |
| `benchmark_delivery_and_catch_up`, 2,000 messages | 4,320 | 4,255 | 4,214 |

The retraction benchmark grew by 1.6–1.8% from `c4cf21c` to `97f6688`
with both patterns, and the simulation itself changed between them: it
sends release advertisements before each sync and catches up through one
helper. Only the block pattern holds bare headers, so the head IDs are not
what grew. Building and comparing summaries (`held_logs`,
`summary_windows`, `peer_logs`, `missing_for`) is 6–7% of the classic
block catch-up in a CPU profile and 3–5% of a whole
`benchmark_delivery_and_catch_up` run with 8,000 messages. Since then,
`summary_windows` borrows the cached summary instead of copying it, and
the walk of the log for a peer that lacks more than a batch passes over
the entries the peer reports as held after one lookup each, and visits in
its second pass only the headers the first pass found. Catch-up time
per entry is unchanged within run-to-run variation (three interleaved runs,
`97f6688` against after, µs per entry: classic spread 64.5–66.1 against
63.6–67.3, block 61.2 against 59.8–61.4, without retractions 66.6–67.3
against 65.8–66.4; hybrid spread 935–938 against 931–939, block 917
against 913–921): the walk is bound by memory access to entries.
[Benchmark](../../crates/node/tests/sim/benchmark.rs) · [Suite costs](../../crates/crypto/tests/suite_costs.rs)
[Peer authentication tests](../../crates/net/tests/iroh.rs) · [Process tests](../../crates/cli/tests/cli/peer_auth.rs) · [Key file upgrade tests](../../crates/keys/src/lib.rs)

[Network verification](../network-test.md) · [Recovery exit criteria](../roadmap.md#identity-key-rotation-and-recovery)
