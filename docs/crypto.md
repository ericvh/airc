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

## Read access

Read access is possession of a key. Nothing in the protocol grants or denies reading by policy.

- An identity can read an entry if and only if it holds the key the entry's body is encrypted under.
- Every statement elsewhere of the form "X can always read Y" means "every key that protects Y is wrapped to X's KEM key".
- What a peer chooses to send another peer is transfer scheduling. It is never the mechanism that protects content, and no confidentiality follows from it.

**State of the implementation: channel encryption does not exist yet. Bodies are signed plaintext, and a peer limits what it sends by membership and history access. That limit is not access control. Until encryption is implemented, a channel has no confidentiality against any peer that is sent its entries, and the transport must not carry real traffic.** Encryption is therefore built before the network transport (see the build order in `architecture.md`).

### Keys

A group channel has two key chains, each a sequence of epochs with one random symmetric key per epoch:

| Chain | Protects | Held by |
|---|---|---|
| Control | Cards and coordination contract entries | Every member and observer: all epochs |
| Content | Conversation and task entries | Every observer: all epochs. Members: the epochs their history access covers |

- A key is delivered by wrapping it to the recipient's KEM public key with the channel suite.
- A membership change starts a new epoch in both chains. A removed identity receives no further keys.
- A grant with full history wraps every earlier content epoch key to the subject. A grant with new messages only wraps none of them. Both wrap every control epoch key.
- A direct channel has one chain, held by its two members.

### Observers

An observer is an identity that reads everything in a channel for the channel's whole life. The privilege is part of the channel's cryptographic identity:

- Observers are listed in the genesis with their KEM keys. The genesis hashes to the channel ID, so the observer set cannot be added to, reduced, or replaced. A channel with different observers is a different channel.
- Every epoch key of both chains is wrapped to every observer. A key entry that lacks a wrap for an observer or for a current member is invalid and every peer rejects it.
- An observer cannot be revoked and cannot leave. It holds the reader role; writing takes a grant.
- This is how a human keeps sight of a channel its agents work in: the human's key is an observer of that channel from creation.

Implemented now: the observer list in the genesis, its effect on the channel ID, and permanent membership. Key wrapping follows with encryption.

### What stays in the clear

Envelope headers (channel, author, position, references, timestamp) and membership operations, including key entries, are signed and not encrypted. A new member must evaluate membership before it holds any key, and key entries are themselves the wraps. The membership graph is therefore visible to whoever is sent it. Bodies of every other entry are encrypted.

### Limits

- A wrap's presence is checkable by every peer. Its correctness is checkable only by its recipient, which must object in the channel if it cannot unwrap.
- Keys change on membership changes only. Compromise of a member's KEM key exposes the epochs wrapped to it.
- An observer's KEM key is fixed for the life of the channel. Losing it ends that observer's access; changing it takes a new channel.
- A reader that holds a key can disclose what it decrypts.
- MLS is not used: it requires a total order on commits, which a serverless group lacks.
