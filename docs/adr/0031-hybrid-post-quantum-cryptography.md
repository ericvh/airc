# ADR 0031: Adopt hybrid post-quantum cryptography

## Status

Accepted on 2026-12-09. Hybrid peer QUIC, suite `0x0003` (composite
ML-DSA-65 and ECDSA P-384 with X-Wing), and peer authentication on `airc/2`
are implemented. Migration of existing group and direct channels to `0x0003`
is implemented, including suite notices from peers whose build lacks the
successor suite. A peer authentication key for the mailbox and network tests
of peer authentication over relays and against older builds remain open.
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
mailbox connections. The provider retains classical groups for iroh's relay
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
| Proof | On `airc/2` the dialer opens one bidirectional stream. Each side writes one `PeerAuthProof`, version 1, postcard: the signer's peer authentication key and a signature under the signing domain `airc/peer-auth/v1` over the statement (version, 64 exporter bytes, dialer endpoint key, acceptor endpoint key, signer role). The exporter label is `EXPORTER-airc-peer-auth-v1` with an empty context. A proof is at most 8 KiB and must arrive within 10 seconds |
| Checks | The key is of the hybrid suite, the role is the sender's role, the endpoint keys are those of this connection, and the signature verifies. A proof from another session, a reflected proof, and a proof for other endpoint keys fail |
| Trust | A key is trusted for an endpoint when a pin names it: from a pairing in `owner-contacts.yaml`, from an invitation that carries the inviter's key, or from `airc peer pin`. A verified proof with a key that no pin names is reported as unpinned |
| Admission order | Without `--require-peer-auth`, datagrams pass while the proofs are exchanged and the result is reported. With it, a connection on `airc/1`, a failed proof, and an unpinned key close the connection before any datagram reaches the node, so no sync message, invitation secret, or mailbox content is exchanged first. An invitation's holder is admitted only after its inviter's key verified |
| Diagnostics | `peer list` reports the negotiated key exchange group and the peer authentication result separately: `authenticated`, `unpinned`, `absent` for `airc/1`, or `failed` |
| Rotation | `airc peer auth rotate` replaces the key in the key file. Pins of the former key then fail, and each peer replaces its pin out of band. A node never accepts a new key on the strength of the former one |

Trust anchored in an owner key history is not implemented: owner key
histories carry no peer authentication key. `--require-peer-auth` implies `--require-hybrid`.
Invitation tokens are version 2 and carry the inviter's key; earlier builds
refuse them. An inviter in required mode admits an invitee only if it pinned
the invitee's key itself. The mailbox has no persistent peer authentication
key, so a node in required mode cannot pin it.
[TLS 1.3 channel binding](https://www.rfc-editor.org/rfc/rfc9266.html#section-2) · [Exporters](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.5) · [Current identity binding](../../crates/proto/src/binding.rs)

### Channel encryption

Use X-Wing (`MLKEM768-X25519` in the CFRG draft) as the KEM of the hybrid
suite. Each recipient gets an encapsulation in its wrap. Keep the wrap bound
to the channel, author, log position and recipient, and use the resulting
secret to protect the existing control and content epoch-key bundle. Use
X-Wing's specified combiner and encodings, as in CFRG revision `-04`,
implemented by RustCrypto X-Wing 0.1.1. Decapsulation refuses a
non-contributory X25519 result. ChaCha20-Poly1305 continues to seal channel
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
P-384 private key in DER. Verification requires both component signatures. Use the composite for envelopes and ACL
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

## Review

Reviewed on 2026-12-09 before suite assignment and before implementing peer
authentication. Each finding states the decision taken.

| Area | Finding | Decision |
|---|---|---|
| X-Wing revision | The implementation matches all ten CFRG `-04` vectors and CIRCL 1.6.3, including a fixture with distinct randomness for the two components. A later revision that changes the combiner or encodings would be a different KEM | Suite `0x0003` is X-Wing as in `-04`. A changed construction gets a new suite ID |
| Non-contributory X25519 | X-Wing 0.1.1's `DecapsulationKey` accepts an all-zero X25519 shared secret; CFRG has not yet fixed one behaviour. Implementations that differ would disagree on which wraps open | Suite `0x0003` decapsulates with `DecapsulationKeyRejectNonContrib`. An honest sender never produces such a ciphertext |
| KEM key checks | Parsing an encapsulation key applies the FIPS 203 modulus check to the ML-KEM part. Any 32 bytes are an X25519 public key | No change |
| Key material | KEM and signature secrets are seeds held in zeroizing buffers. The ML-DSA signing key and the P-384 key zeroize on drop. Encapsulation randomness comes from the caller's entropy into a zeroizing buffer; shared secrets are zeroized | No change |
| Equivalent ECDSA signatures | P-384 ECDSA accepts both `s` and `n − s`, and `p384` does not normalize, so anyone can produce a second valid encoding of a signature. Envelope, owner record, and migration IDs hash the signing input, not the signature, and a fork proof needs two different IDs, so a second encoding changes no ID and proves no fork. Stored bytes of one envelope can differ between replicas | Suite `0x0003` signs with low `s`. Verification follows RFC 10073 and accepts both, so the RFC vector and other implementations verify |
| Deterministic signing | ML-DSA signs deterministically and ECDSA uses RFC 6979. FIPS 204 recommends the hedged variant against fault and side-channel attacks; the suite interface takes no entropy when signing | Accepted for `0x0003`. A hedged variant needs an interface change and no new suite, since verification is the same |
| Peer authentication format | The proof binds the exporter, both endpoint keys, and the role; reflection, replay into another session, and endpoint substitution fail its checks. Earlier builds are recognised by ALPN | As specified under Peer authentication |
| Peer authentication admission | In required mode no datagram reaches the node before both proofs verify | As specified under Peer authentication |
| Peer authentication rotation | A key signed by its predecessor would let a stolen key name its successor | Rotation needs a new pin out of band |

The review was done by the project. No external cryptographic review has
taken place; it remains advisable before the suite is relied on.

## Consequences

Hybrid QUIC protects newly negotiated sessions against passive collection
followed by a break of X25519. Peer authentication addresses active impersonation
separately. Archived envelopes and key wraps retain the
protection of their original suite, including copies held by mailboxes
and copies already collected by another party.
The new suite protects the epochs of the successor channel. It retains AiRC's
epoch-based key access and forward-secrecy limits. Hybrid key shares, wraps,
and signatures increase handshake, replication, and storage costs.
[Cryptographic limits](../crypto.md#limits)

## Verification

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
private suite with the published key; that check precedes low-S signing and
is to be repeated. Protocol tests reject altered wraps and
changes to their channel, author, log position or recipient. One signed
256-recipient fresh epoch update fits the envelope limit. Simulated direct
peers exchange messages, and offline group members recover messages and
epochs through a keyless mailbox.
[Interoperability fixtures](../../crates/crypto/tests/fixtures/hybrid/README.md) · [Protocol tests](../../crates/proto/tests/hybrid.rs) · [Replica tests](../../crates/node/tests/sim.rs) · [Mailbox tests](../../crates/node/tests/sim/mailbox.rs)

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
`owner-contacts.yaml` 1→2 upgrades. Relayed paths, older binaries, and the
CIRCL and Go verification of low-S signatures remain to be run.

Suite migration tests move groups from `0x0001` and `0x0002` to `0x0003`
with a peer that upgrades late, and a direct channel across a restart.
Retired keys do not open the successor's first epoch, and predecessor
envelopes and attachments keep their IDs and bytes. A node whose registry
lacks `0x0003` reports a [suite notice](../protocol.md#unsupported-successor-suites)
and joins after an update. A cutover refuses a substitute suite. A process
test migrates a classic channel with `--suite hybrid`.
[Suite migration tests](../../crates/node/tests/sim/suite_migration.rs)
[Peer authentication tests](../../crates/net/tests/iroh.rs) · [Process tests](../../crates/cli/tests/cli/peer_auth.rs) · [Key file upgrade tests](../../crates/keys/src/lib.rs)

[Network verification](../network-test.md) · [Recovery exit criteria](../roadmap.md#identity-key-rotation-and-recovery)
