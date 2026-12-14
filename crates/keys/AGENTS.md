# airc-keys

Reference: [docs/daemon.md](../../docs/daemon.md#keys-at-rest).

- `keys.json` holds the public keys and one form of secret storage: in clear, sealed under a passphrase, or in the system credential store.
- The key file uses Argon2id here and the suite AEAD from `airc-crypto`. No other primitive is used in this crate.
- Passphrases are `secrecy::SecretString`. They are never read from an argument or the value of an environment variable, and never logged.
- The file is replaced through `airc_state::replace`; upgrades keep a backup through `airc_state::upgrade`.

- In tests, `cucumber` names `airc-testing`. Select a feature tag with `cargo xtask scenario keys TAG` and list bindings with `cargo xtask step-usage keys`.
