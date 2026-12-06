# Cryptography

## Suite model

A suite is one fixed combination of signature scheme, KEM, AEAD, hash, and KDF, identified by a 16-bit `SuiteId`. `airc_crypto::Suite` is the interface; `Registry` is the set of suites a node accepts.

- Every key, signature, digest, and KEM ciphertext carries its suite ID. Lengths are suite-defined. No code outside a suite assumes a length or an algorithm.
- A suite rejects any input tagged with another suite.
- An object tagged with an unregistered suite is rejected. Removing a suite from the registry disables it for the node.
- IDs `0xFF00..=0xFFFF` are reserved for private and test suites.

## No negotiation

A channel pins its suite at creation: the suite tag of the channel ID. Every author key, message reference, and mention target in the channel must carry that suite. Peers never negotiate algorithms, so there is no downgrade path. Changing suite means creating a new channel.

A delegation chain uses one suite throughout. An owner that participates under two suites holds one root key per suite.

## Suites

| ID | Signature | KEM | AEAD | Hash and KDF |
|---|---|---|---|---|
| `0x0001` | Ed25519 (strict verification) | X25519, ephemeral-static | ChaCha20-Poly1305 | BLAKE3 |
| `0xFFFF` | Test only, forgeable | Test only | ChaCha20-Poly1305 | BLAKE3 XOF, 48 bytes |

Suite `0x0001` KEM: the shared secret is the BLAKE3 key derivation of the DH output, the ephemeral public key, and the recipient public key. Non-contributory DH outputs are rejected.

Suite `0xFFFF` is compiled only under the `insecure-test-suite` feature and is never in the default registry. Its key, signature, and digest lengths differ from suite `0x0001`, which is what the protocol tests use it for.

Planned: a hybrid post-quantum suite (ML-DSA with Ed25519, ML-KEM with X25519).

## Signing

- The signature covers `len(domain) ‖ domain ‖ payload`, where `payload` is the canonical encoding and `domain` is a per-type string such as `airc/envelope/v1`. A signature for one type does not verify as another.
- The object ID is the suite hash of the same bytes. The signature is not hashed.
- Received payload bytes are verified and hashed as received. A payload that is not the canonical encoding of the value it decodes to is rejected, so one value has one ID.

## Entropy

Key generation and encapsulation take an `Entropy` argument. `OsEntropy` is the production source. `SeededEntropy` is a deterministic stream for tests and simulation.

## Transport keys

Transport endpoint keys are fixed by the transport and are not pluggable. They authenticate connections only. Authorship, membership, and confidentiality depend on suite keys.

## Group encryption (not implemented)

- Planned first scheme: one symmetric key per channel epoch, wrapped to each member's KEM key from its card. A grant or revoke starts a new epoch.
- Control entries (membership, cards, coordination contracts) must stay readable to every member regardless of history access. They are encrypted under a separate control-plane key chain, and a new member receives every epoch of it. Content keys follow the member's history access.
- MLS requires a total order on commits, which a serverless group lacks. It remains an option behind the same interface if a decentralized variant matures.
