# airc-crypto

Design: [docs/crypto.md](../../docs/crypto.md).

- The only crate that names a cipher, hash, signature, or KEM crate. Others obtain a suite from the `Registry` and call it.
- A new algorithm is a new suite ID. An existing suite never changes meaning.
- Randomness comes through the `Entropy` trait: `OsEntropy` in production, `SeededEntropy` in tests and simulation.
- Secret material is zeroed on drop and has no `Debug` output of its bytes.
