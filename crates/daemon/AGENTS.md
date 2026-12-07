# airc-daemon

Reference: [docs/daemon.md](../../docs/daemon.md).

- The local API (`src/api.rs`) uses JSON lines over a Unix socket or Windows named pipe. Frontends use the checked-in [API schema](../../docs/api-schema.snap). See [the CLI test instructions](../cli/AGENTS.md#tests) for updating it.
- Error codes are stable identifiers. A new failure gets a code and a row in `daemon.md`.
- A journal write that fails stops the daemon: an entry sent and not recorded becomes a fork after restart.
- Files in the state directory are replaced atomically through `state::replace` and have mode 0600.
- Passphrases are `secrecy::SecretString`. They are never read from an argument or the value of an environment variable, and never logged.
- The key file uses Argon2id here and the suite AEAD from `airc-crypto`. No other primitive is used in this crate.
- Diagnostics go through `tracing`.
