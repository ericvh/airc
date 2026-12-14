# airc-crypto

Design: [docs/crypto.md](../../docs/crypto.md).

- The only crate that names a cipher, hash, signature, or KEM crate. Others obtain a suite from the `Registry` and call it. Exceptions: `argon2` for the daemon's key file, and the Rustls provider of peer QUIC in `airc-net` (`src/iroh/tls.rs`). See [docs/dependencies.md](../../docs/dependencies.md#cryptography).
- A new algorithm is a new suite ID. An existing suite never changes meaning.
- Randomness comes through the `Entropy` trait: `OsEntropy` in production, `SeededEntropy` in tests and simulation, behind the `test-utils` feature that only dev-dependencies (and `airc-runtime`'s `test-utils`) enable.
- Secret material is zeroed on drop and has no `Debug` output of its bytes.

- In tests, `cucumber` names `airc-testing`. Select a feature tag with `cargo xtask scenario crypto TAG` and list bindings with `cargo xtask step-usage crypto`.
