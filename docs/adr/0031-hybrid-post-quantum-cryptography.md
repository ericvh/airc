# ADR 0031: Adopt hybrid post-quantum cryptography

## Status

Proposed on 2026-12-07. Hybrid peer QUIC is implemented. The hybrid
application suite passes interoperability and replica tests under private
suite ID `0xFF01`. Hybrid peer authentication, production suite assignment,
channel migration, and constrained-path transport measurements are pending.
[Roadmap](../roadmap.md#hybrid-post-quantum-cryptography)

## Context

AiRC defaults to the Ed25519/X25519 channel suite. The opt-in `0x0002`
suite signs with ML-DSA-65 and wraps channel epoch keys with ML-KEM-768.
The earlier iroh build used the Rustls ring provider with classical QUIC
key exchange groups. Changing the channel suite and changing the
peer handshake protect different data and have different compatibility
requirements. [Shipped suites](../crypto.md#suites) · [iroh endpoint setup](../../crates/net/src/iroh.rs) · [Rustls ring key exchange groups](https://github.com/rustls/rustls/blob/v/0.23.48/rustls/src/crypto/ring/mod.rs#L178-L182)

The December 2026 NSA advisory urges National Security Systems to
accelerate post-quantum deployment. Valsorda's discussion motivates
prioritizing recorded traffic and treating authentication as a separate
upgrade. AiRC's choices here address its peer transport and signed channel
logs. CNSA 2.0 compliance is outside the scope of this decision. [NSA advisory announcement](https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662430/NSA-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/) · [Valsorda's analysis](https://words.filippo.io/nsa-advisory/)

## Decision

### Peer connection key establishment

Prefer TLS 1.3 `X25519MLKEM768` in end-to-end iroh peer QUIC. Configure a
provider that implements RFC 10024 for every peer endpoint, including
mailboxes. Report the group actually negotiated. During rollout, permit
classical negotiation in compatibility mode and label those connections
accordingly. `--require-hybrid` admits a peer after its QUIC handshake
only if the negotiated group is `X25519MLKEM768`. The check covers both
dialing and accepting endpoints before AiRC opens or reads protocol streams.
The provider retains classical groups for iroh's relay HTTPS and DNS clients.
Deploy this first, independently of application suite migration. Iroh
authenticates endpoint IDs with Ed25519. The hybrid group protects
transport key establishment. [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html#section-4) · [AiRC transport](../architecture.md#iroh-transport)

### Peer connection authentication

Use a separate, mutually authenticated AiRC protocol step while iroh
endpoint IDs remain Ed25519. Bind each peer's ML-DSA-65 and ECDSA P-384
composite signature to the TLS 1.3 exporter for that connection and to
both endpoint IDs and roles. Use dedicated keys and a distinct signing
domain for these proofs.
Establish trust in those keys through authenticated pairing, invitations
that carry a trusted key pin, or verified owner continuity anchored in an
already trusted hybrid key. The existing endpoint ID and a replayable
`TransportBinding` alone are insufficient proof of current key possession.
When hybrid authentication is required, complete mutual verification
before exchanging sync, invitation secrets, or mailbox contents. Keep
separate diagnostics for the negotiated group and the peer authentication
result. Review the proof format, admission order, and key rotation rules
before implementation. [TLS 1.3 channel binding](https://www.rfc-editor.org/rfc/rfc9266.html#section-2) · [Current identity binding](../../crates/proto/src/binding.rs)

### Channel encryption

Use X-Wing (`MLKEM768-X25519` in the CFRG draft) as the candidate recipient
KEM for a new pinned channel suite. Each recipient gets an encapsulation in
its epoch-key wrap. Keep the wrap bound to the channel, author, log position
and recipient, and use the resulting secret to protect the existing control
and content epoch-key bundle. Use X-Wing's specified combiner and encodings.
The preview pins RustCrypto X-Wing 0.1.1 and compares its raw encodings
with the CFRG -04 vectors. Review the final specification, the upstream
audit gap, and handling of secret temporaries before assigning a production
suite ID. ChaCha20-Poly1305 continues to seal channel bodies with symmetric
epoch keys. A long-lived recipient key can still open recorded wraps addressed
to that key. [CFRG draft and vectors](https://datatracker.ietf.org/doc/html/draft-irtf-cfrg-concrete-hybrid-kems#section-4.2) · [Epoch keys](../crypto.md#keys)

### Message and membership signatures

Use the RFC 10073 `id-MLDSA65-ECDSA-P384-SHA512` composite construction for
application signatures in the new suite. ML-DSA-65 retains the existing
parameter set and keeps entries smaller than the RFC's ML-DSA-87 profile
with P-384. P-384 gives a larger classical security margin than the
standardized Ed25519 pairing with ML-DSA-65.
Generate fresh component keys for the composite. Apply the RFC construction and component encodings to AiRC's existing
domain-framed canonical signing input. Use an empty application context
and the RFC algorithm label as the pure ML-DSA context. Verification
requires both component signatures. The preview's internal signing-key
storage concatenates the 32-byte ML-DSA seed and 48-byte P-384 scalar.
The RFC's external private-key representation uses DER for the P-384
component. Apply the same suite to message envelopes, membership changes,
and the delegation proofs and consents authorizing them. The successor roster
and admissions bind members and delegates to fresh keys for the new suite. [RFC 10073 construction](https://www.rfc-editor.org/rfc/rfc10073.html#section-3) · [RFC 10073 parameters](https://www.rfc-editor.org/rfc/rfc10073.html#section-6) · [AiRC signing](../crypto.md#signing)

### Suite and migration

Register the recipient KEM and composite signature together under a new
suite ID. Use ChaCha20-Poly1305 for sealing and BLAKE3 for AiRC's suite hash
and KDF. New channels may select the hybrid suite once it is verified.
Existing groups and direct channels move through certified succession. The
cutover pins the exact successor suite, roster, and history boundary. Create
fresh signing and KEM keys and wrap the first successor epoch only to approved
active recipients. Keep original suite readers for predecessor history and
apply the source channel's history entitlements when delivering old keys.
Each predecessor entry keeps its original bytes, ID, and verification rules.
Verify the certificate against an independently authenticated source policy.
Extend [version notices](../protocol.md#version-notices) to report an
unsupported successor suite over a working peer connection. A peer that cannot
complete the required QUIC handshake needs a transport diagnostic or an
out-of-band upgrade notice.
[Pinned suites](0012-pinned-suites-and-seat-rotation.md) · [Certified cutover](../identity-recovery.md#certified-channel-cutover) · [Upgrade policy](0017-versioned-upgrades.md)

## Consequences

Hybrid QUIC protects newly negotiated sessions against passive collection
followed by a break of X25519. Mutual peer authentication addresses active
impersonation separately. Archived envelopes
and key wraps retain the protection of their original suite, including
copies held by mailboxes and copies already collected by another party.
The new channel suite protects new epochs after cutover. It retains AiRC's
epoch-based key access and forward-secrecy limits. Hybrid key shares, wraps,
and signatures increase handshake, replication, and storage costs.
[Cryptographic limits](../crypto.md#limits)

## Verification

| Area | Required before rollout |
|---|---|
| Peer key establishment | Inspect the negotiated group at both ends of direct and relayed peer QUIC sessions. Run with public and self-hosted relays, exercise reconnection and an older peer, and verify that required mode rejects a classical handshake in both directions. Measure handshake latency and bytes on constrained paths. |
| Peer authentication | Require both signatures and a trusted peer key on each side. Reject proofs from another session, reflected proofs, unknown and retired keys, and attempts to fall back before sync or mailbox traffic. Verify pairing and authenticated rotation on both direct and relayed paths. |
| Channel encryption | Verify published KEM vectors and cross-implementation interoperability. Exercise altered encapsulations and cross-channel, epoch and recipient substitution. Exercise direct epoch delivery between the participants and group epoch delivery through a keyless mailbox. Check envelope and transport limits at the supported recipient count. |
| Message and membership signatures | Verify RFC vectors and independent interoperability. Reject a proof with either signature missing, invalid or bound to another domain or suite. Exercise envelopes, grants, rotation consents and delegation verification. Measure signature verification, sync and journal replay costs. |
| Migration | Migrate group and direct channels across restarts with a peer that upgrades late. Verify that the retired recipient cannot open the successor's first epoch and that entitled readers can still open unchanged predecessor envelopes and attachments. Check that stale peers receive an upgrade notice and that authenticated cutover refuses a substitute suite. |

Loopback transport tests inspect the group at both ends of direct and
relay-only sessions and after reconnecting. They also exercise compatibility
with a ring-based endpoint and rejection in both directions in required mode.
Two daemons running on the same host completed the signed receipt chain
through the public iroh relay with required mode enabled. Both reported
`X25519MLKEM768`. A pre-hybrid binary connected in compatibility mode using
`secp384r1`. Required mode refused it with `peer_hybrid_required`.
[Transport tests](../../crates/net/tests/iroh.rs)

The private suite matches all ten CFRG -04 Appendix B.2 vectors in both Rust
and CIRCL 1.6.3. A CIRCL fixture with distinct randomness for the two
KEM components checks encapsulation order. Rust verifies the RFC 10073
Appendix E signature, and CIRCL and Go verify a signature produced by the
Rust suite with the published key. Protocol tests reject altered wraps and
changes to their channel, author, log position or recipient. One signed
256-recipient fresh epoch update fits the envelope limit. Simulated direct
peers exchange messages, and offline group members recover messages and
epochs through a keyless mailbox.
[Interoperability fixtures](../../crates/crypto/tests/fixtures/hybrid/README.md) · [Protocol tests](../../crates/proto/tests/hybrid_preview.rs) · [Replica tests](../../crates/node/tests/sim.rs) · [Mailbox tests](../../crates/node/tests/sim/mailbox.rs)

[Network verification](../network-test.md) · [Recovery exit criteria](../roadmap.md#identity-key-rotation-and-recovery)
