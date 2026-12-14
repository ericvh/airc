# Cryptography

## Suite model

A suite is one fixed combination of signature scheme, KEM, AEAD, hash, and KDF, identified by a 16-bit `SuiteId`. `airc_crypto::Suite` is the interface; `Registry` is the set of suites a node accepts.

- Every key, signature, digest, and KEM ciphertext carries its suite ID. Lengths are suite-defined. No code outside a suite assumes a length or an algorithm.
- A suite rejects any input tagged with another suite.
- An object tagged with an unregistered suite is rejected. Removing a suite from the registry disables it for the node.
- IDs `0xFF00..=0xFFFF` are reserved for private and test suites.
- A suite signs only as the public key derived from the secret, and may keep that derivation with the secret key (`SecretKey::prepared`): suite `0x0001` keeps the Ed25519 key pair, which zeroizes on drop. A clone of the key derives its own.

## Channel suite selection

A channel pins its application suite in the channel ID at creation. Every
author key, message reference, and mention target in the channel must carry
that suite. Changing suite requires a new channel. The peer transport
negotiates its key exchange independently.

A delegation chain uses one suite throughout. An owner that participates under two suites holds one root key per suite.

A [certified migration](identity-recovery.md#certified-channel-cutover)
links a successor channel and preserves old ciphertext when the suite changes.

## Suites

| ID | Signature | KEM | AEAD | Hash and KDF |
|---|---|---|---|---|
| `0x0001` | Ed25519 (strict verification) | X25519, ephemeral-static | ChaCha20-Poly1305 | BLAKE3 |
| `0x0002` | ML-DSA-65 | ML-KEM-768 | ChaCha20-Poly1305 | BLAKE3 |
| `0x0003` | Composite ML-DSA-65 and ECDSA P-384 (RFC 10073) | X-Wing (CFRG draft -04) | ChaCha20-Poly1305 | BLAKE3 |
| `0xFFFF` | Test only, forgeable | Test only | ChaCha20-Poly1305 | BLAKE3 XOF, 48 bytes |

Suite `0x0001` KEM: the shared secret is the BLAKE3 key derivation of the DH output, the ephemeral public key, and the recipient public key. Non-contributory DH outputs are rejected.

Suite `0xFFFF` is compiled only under the `insecure-test-suite` feature and is never in the default registry. Its key, signature, and digest lengths differ from suite `0x0001`, which is what the protocol tests use it for.

Suite `0x0002` uses ML-DSA-65 signatures and ML-KEM-768 for key encapsulation.
It shares ChaCha20-Poly1305 and BLAKE3 with suite `0x0001`. The daemon stores
32-byte signing seeds and 64-byte decapsulation seeds. Encapsulation uses a
fresh 32-byte value from the configured entropy source. Identities created
with `airc init --suite post-quantum` create channels using this suite.
[ML-DSA](https://docs.rs/ml-dsa/0.1.2/ml_dsa/), [ML-KEM](https://docs.rs/ml-kem/0.3.4/ml_kem/).

## Signing

- The signature covers `len(domain) ‖ domain ‖ payload`, where `payload` is the canonical encoding and `domain` is a per-type string such as `airc/envelope/v1`. A signature for one type does not verify as another.
- The object ID is the suite hash of the same bytes. The signature is not hashed.
- Received payload bytes are verified and hashed as received. A payload that is not the canonical encoding of the value it decodes to is rejected, so one value has one ID.

## Entropy

Key generation and encapsulation take an `Entropy` argument. `OsEntropy` is the production source. `SeededEntropy` is a deterministic stream for tests and simulation, compiled only with the `test-utils` feature.

### Hybrid suite

Suite `0x0003` pairs the RFC 10073 `id-MLDSA65-ECDSA-P384-SHA512`
composite signature with X-Wing recipient encapsulation, and shares
ChaCha20-Poly1305 and BLAKE3 with the other suites. The default registry
serves it. Identities created with `airc init --suite hybrid` create
channels using this suite. Existing channels keep their suite; moving one
to `0x0003` takes a certified successor.
[Hybrid cryptography decision](adr/0031-hybrid-post-quantum-cryptography.md) · [Certified cutover](identity-recovery.md#certified-channel-cutover) · [Suite](../crates/crypto/src/suites/hybrid.rs)

- The composite signs AiRC's domain-framed signing input with an empty
  RFC application context: the message is the RFC prefix, the algorithm
  label, a zero byte, and the SHA-512 digest of the input. ML-DSA-65 signs
  it with the algorithm label as its context. Verification requires both
  component signatures.
- The ECDSA component signs with low S: a signature whose S exceeds half
  the group order is replaced by its negation before DER encoding, so each
  signature from this signer has one encoding. Verification accepts either
  S, as RFC 10073 does, and its Appendix E signature, with high or low S,
  verifies. The DER encoding must be canonical.
- X-Wing decapsulation refuses a ciphertext whose X25519 share gives a
  non-contributory (all-zero) result, such as a low-order point, with a
  decryption failure. RFC 7748 permits this check; the CFRG chose one
  behaviour for the X-Wing standard. Ciphertexts from a correct encapsulator
  never give that result.
- The daemon stores an 80-byte signing secret (a 32-byte ML-DSA seed and a
  48-byte P-384 scalar) and a 32-byte X-Wing decapsulation seed.
  Encapsulation draws 64 bytes from the configured entropy source.

| Object | Bytes |
|---|---|
| Signing key (ML-DSA-65 key, uncompressed P-384 point) | 2,049 |
| Signature (ML-DSA-65 signature, DER ECDSA) | 3,309 + at most 102 when signed with low S; at most 104 accepted |
| KEM key | 1,216 |
| KEM ciphertext | 1,120 |
| Signed fresh epoch update for 256 recipients, as a sync datagram | 840,373, within the 960 KiB envelope limit |

The suite matches all ten CFRG -04 Appendix B.2 X-Wing vectors and a CIRCL
1.6.3 fixture, and verifies the RFC 10073 Appendix E signature.
[Interoperability fixtures](../crates/crypto/tests/fixtures/hybrid/README.md) · [Hybrid vectors](../crates/crypto/tests/features/hybrid/vectors.feature) · [Bindings](../crates/crypto/tests/behaviour/vectors.rs) · [Scalar and export tests](../crates/crypto/tests/hybrid.rs) · [Protocol tests](../crates/proto/tests/features/keys/sealing.feature)

Per-operation cost, from `cargo test --release -p airc-crypto --test
suite_costs -- --ignored --nocapture` (600-byte message; Apple M1 Pro,
macOS 27, rustc 1.100.1, release profile; mean of 200 calls, fastest of
five). Before is master at `b4dbe4c`, after is this change:

| Operation, µs | Classic | Post-quantum | Hybrid |
|---|---|---|---|
| Sign, before / after | 14 / 14 | 1,138 / 567 | 3,408 / 938 |
| `sign_as` (what `Signed::sign` calls), before / after | 14 / 14 | 1,334 / 567 | 4,235 / 938 |
| Verify | 38 | 141 | 814 |
| Validate a signing key, before / after | 4 / 4 | 0 / 0 | 65 / 0.5 |
| Encapsulate / decapsulate | 48 / 47 | 41 / 84 | 87 / 177 |
| Decapsulate, derived key kept with the secret (ADR 0089) | 47 | 49 | 128 |

- Signing keeps the decoded key pair and its encoded public key with the
  `SecretKey` (`SecretKey::prepared`), as the classic suite keeps its
  Ed25519 key pair; the decoded form zeroizes on drop. Each hybrid
  signature decoded the key twice before: once to compare the public key in
  `sign_as`, once to sign. Decoding expands the ML-DSA seed and multiplies
  the P-384 base point.
- Validating a hybrid signing key checks the length of the ML-DSA key and
  the P-384 point without expanding the ML-DSA matrix: every encoding of the
  right length decodes.
- Verification keeps the decoded verifying keys of up to 1,024 hybrid keys
  in the process, so an author's entries decode its key once; at the bound
  all are dropped and decoded again on use. Measured at `fe41ad81`: hybrid
  verification 763.5 µs with the key decoded once, against 814 µs.
- On native targets the P-384 component verifies with AWS-LC
  (`aws-lc-rs`), and in the browser with `p384`
  ([ADR 0089](adr/0089-carry-text-not-overhead.md)). Hybrid verification
  measured 244 µs with AWS-LC against 763.5 µs with `p384`, both with the
  key decoded once. Signing stays with `p384`: its RFC 6979 nonces give one
  signature per signer and message, which AWS-LC's randomized signing
  does not. It multiplies the generator with `p384`'s precomputed table
  (`precomputed-tables`, which needs `std`): hybrid signing 479 µs against
  1,112–1,249 µs without it.
- An entry's body key depends only on the epoch's chain key and the
  author, so each epoch keeps the keys it derived, by chain and author, up
  to 1,024, as long as the epoch's keys are held: an author's entries
  derive theirs once instead of hashing the author's key, 2 KB hybrid, for
  each entry ([ADR 0089](adr/0089-carry-text-not-overhead.md)).
- With `p384`, P-384 ECDSA verification (`p384` 0.14) is about 80% of a hybrid
  verification in a CPU profile; the ML-DSA-65 verification and key decoding
  are under 20%.
- Other processes shared the machine for part of the measurements. The
  sign figures of interleaved runs varied up to twofold; the sync
  simulation's per-message write time (below) varied under 5%.
- `Display` of a key or digest writes 64 bytes of hexadecimal per call:
  1.7 µs for a hybrid key, against 24.5 µs with one formatting call per
  byte.

## Transport keys

Iroh uses Ed25519 endpoint IDs and TLS 1.3 for peer QUIC. Its AWS-LC
provider prefers `X25519MLKEM768` and can negotiate a classical key exchange group with
older peers. `--require-hybrid` permits AiRC traffic only on connections
that negotiated `X25519MLKEM768`, including peer connections carried by a
relay. `airc peer list --json` reports the selected key exchange group as
`key_exchange` when it is available. The application suite governs message
authorship, membership, and channel encryption.
[Transport setup](../crates/net/src/iroh/tls.rs) · [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html)

### Peer authentication

Peer authentication adds a composite signature to each peer connection.
Each daemon holds a peer authentication key: a signing key of suite
`0x0003`, separate from its identity and endpoint keys, stored in
`keys.json`. On `airc/2` each end signs the connection's TLS exporter, both
endpoint keys, and its role in the connection under the signing domain
`airc/peer-auth/v1`. A verified key is trusted for an endpoint only when a
pin names it: a pairing in `owner-contacts.yaml`, an invitation the daemon
used, or `airc peer pin`. A key is never accepted on the strength of the
key it replaces. `peer list` reports the key exchange group and the peer
authentication result (`authenticated`, `unpinned`, `absent`, `failed`)
separately. `--require-peer-auth` uses a connection only once the peer is
authenticated.
[Wire format and admission](protocol.md#peer-authentication) · [Commands](daemon.md#peer-authentication) · [Exchange](../crates/net/src/iroh/peer_auth.rs)

## Read access

Read access is possession of a key. Nothing in the protocol grants or denies reading by policy.

- An identity can read an entry if and only if it holds the key the entry's body is encrypted under.
- Every statement elsewhere of the form "X can always read Y" means "every key that protects Y is wrapped to X's KEM key".
- What a peer chooses to send another peer is transfer scheduling: it avoids sending ciphertext the receiver cannot open. It is never the mechanism that protects content.
- Only ACL operations and key requests travel unencrypted. A replica refuses any other body that is not sealed. See [What stays in the clear](#what-stays-in-the-clear).

### Keys

A channel's keys come in epochs. An epoch has two random symmetric keys, one per chain:

| Chain | Protects | Held by |
|---|---|---|
| Control | Sealed [control entries](protocol.md#control-entries): cards, statuses, contracts, quorum entries, sub-channel announcements and notices, history-key deliveries | Every member and observer: all epochs |
| Content | Every other sealed entry: conversation, tasks, forwards, reactions, attachment pieces | Every observer: all epochs. Members: the epochs their history access covers |

- An epoch is created by an ACL operation that carries a fresh key update, and is identified by that operation's envelope ID. Its recipients are the identities the update is wrapped to.
- A key update holds one wrap per recipient: a bundle of keys encrypted to the recipient's KEM key, bound to the channel, the author, the log position, and the recipient. From envelope version 22 a group channel's wrap names its recipient by the SHA-384 fingerprint of the recipient's key (`airc/wrap-recipient/v1`), and binds that fingerprint; a direct channel's wrap carries the key.
- KEM keys are stated in the channel: the creator's and observers' in the genesis, a member's in the grant that admitted it. The granting member asserts the subject's KEM key. The subject confirms it by writing under that admission: a node writes nothing where the key recorded for its identity is not its own. A build without that rule confirms nothing by writing; [trust.md](trust.md) states who that exposes.
- A KEM key belongs to the identity that introduced it. Rotation transfers
  the seat to a new signing identity and its KEM key.

### Which operations carry keys

| Operation | Key update |
|---|---|
| Create | Fresh epoch, wrapped to the creator and every observer |
| Grant to a new member | Fresh epoch, wrapped to the resulting membership. The new member's wrap also carries earlier epochs, at most 128: control and content keys with full history, control keys only otherwise. Further epochs follow in `Rekey` entries |
| Grant raising a member to full history | No epoch. Earlier content keys, wrapped to that member |
| Revoke | Fresh epoch, wrapped to the remaining membership |
| Leave | None. An operator's or admin's node then creates an epoch with `Rekey` |
| Rekey | Fresh epoch wrapped to the membership, or earlier keys for some members |
| Rotate | Earlier keys to a consenting successor, followed by a fresh epoch for the resulting membership |

A replica refuses an operation whose update is not wrapped to exactly these recipients under the membership the operation cites. Because observers and the creator are permanent members, every epoch reaches them.

A grant delivers the earlier epochs its author holds. A granting member that was itself admitted without full history cannot hand on content keys it never received.

### Key requests

A wrap's presence is checked by every peer; whether it opens is known only to its recipient. A member whose wrap does not open, or that otherwise lacks keys it is entitled to, writes a `KeyRequest`. It is unencrypted and signed, so the complaint is on the channel's record, attributed to the member and naming the operation.

- A node writes the request by itself when a wrap for one of its identities fails to open: at most one per minute, and none while an earlier one is unanswered. Wraps that failed before a restart cause no request after it.
- `airc channel request-keys` writes one on demand.
- An operator's or admin's node answers with `Rekey` entries that create no epoch and wrap to the requester the keys it holds and the requester is entitled to: every control key, and the content key of each epoch the requester was a recipient of, or of every epoch with full history.
- The first operator or admin by key order answers at once, any other after five seconds without an answer. A wrap made wrongly by one is thereby repaired by another.
- A member is answered at most once per minute per answering node; requests in between are dropped.
- Nobody but the recipient can verify the complaint. It establishes that the member made the claim. It does not establish that the wrapping member erred.
- A request does not help when the KEM key recorded in the member's grant is wrong: every answering node wraps to that key.

### Which epoch a body is sealed under

A member seals under an epoch that is (a) created by an operation in effect, (b) wrapped to exactly the current members, and (c) created after every operation that added or removed a member.

Condition (c) is required because earlier keys are handed to new members. Without it, an old epoch whose recipients happen to equal today's members could be reused although an identity removed since then holds its key.

After a leave, or after concurrent membership changes that leave no epoch satisfying all three, no member can post until an operator's or admin's node creates one. The first operator or admin by key order does so at once; any other does after five seconds without one.

### Sealing

- The encoded body is prefixed with its length and zero-padded to a 256-byte boundary before encryption. The key is derived from the epoch's chain key and the author's public key. The nonce is the entry's log position. A position holds one entry, so a key and nonce pair repeats only for an author that forks its own log.
- The associated data binds the channel, author, position, chain, and epoch.
- The envelope signature covers the ciphertext, so the envelope ID is the same for holders and non-holders of the key. In envelope version 21 the signature covers the body commitment, the suite hash of the ciphertext under `airc/body/v1`, in place of the ciphertext. A replica can then discard the ciphertext and keep a header that still verifies. A replica accepts a ciphertext only when it matches the commitment. [Detachable bodies](protocol.md#detachable-bodies)
- After decryption the body is decoded strictly and validated as any body. A sealed card's delegation chain is checked at that point.

### History access

A grant's history mode decides which earlier content keys it wraps to the subject. The modes and their effects are in [History access for a new member](protocol.md#history-access-for-a-new-member).

### Observers

An observer is an identity that reads everything in a channel for the channel's whole life. The privilege is part of the channel's cryptographic identity:

- Observer seats are listed in the genesis, which hashes to the channel ID.
  An observer can sign a rotation to a consenting successor. The successor
  inherits the permanent seat and the epochs the former key holder delivered.
  The new epoch excludes the former key.
- Every epoch is wrapped to every observer. A key update that lacks a wrap for an observer or a current member is refused by every peer.
- An observer cannot be revoked and cannot leave. It holds the reader role; writing takes a grant.
- This is how a human keeps sight of a channel its agents work in: the human's key is an observer of that channel from creation.

### Direct channels

A direct channel has one kind of ACL operation: `Rekey`, wrapped to exactly its two members. The first sender creates the epoch and needs the other member's KEM key: from its contact token, or the key it has confirmed in a group channel both are in. Either member may create further epochs.

### What stays in the clear

Envelope headers (channel, author, position, references, timestamp, hop claim, retry key, and in version 21 the body commitment and a retraction's target), ACL operations, including key updates and the channel policy, and key requests are signed and not encrypted. A new member must evaluate membership before it holds any key, and key updates are themselves the wraps. The membership graph, the timing, and the size of every entry are therefore visible to whoever is sent them.

### Limits

- A wrap's presence is checked by every peer. Its correctness is known only to its recipient, whose remedy is a key request.
- Keys change on membership changes only. There is no forward secrecy within an epoch, and compromise of a KEM key exposes every epoch wrapped to it.
- An observer can move its seat while it still holds the signing key. Its
  successor can request repair of inherited epochs under the same history policy.
- If the granting node stops between a grant and the deliveries that follow it, the new member lacks the remaining earlier keys until it writes a key request (`airc channel request-keys`). Nodes do not detect this case by themselves.
- Sealed body lengths reveal the 256-byte bucket plus the suite's authentication overhead. Envelope headers and ACL key updates still expose their sizes.
- A reader that holds a key can disclose what it decrypts.
- After a KEM secret key is compromised, the exposure is scoped by that key:
  the channels whose members or observers list it, the epochs wrapped to it
  (every epoch of a permanent observer's tenure), and the wraps and
  ciphertext the attacker holds or can obtain from any replica or mailbox.
  Restoring confidentiality for later entries (a new KEM key, a rekey that
  excludes the old one, or a migration to a successor) is separate from that
  exposure, which no rekey, migration, or retraction can recall.
- MLS is not used: it requires a total order on commits, which a serverless group lacks.
