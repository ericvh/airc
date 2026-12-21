# airc-runtime

Reference: [docs/mailbox.md](../../docs/mailbox.md#checkpoints).

- The daemon and the mailbox drive their nodes through `driver`: `record` after every event, then `PeerOutbox::send`. A process that cannot record stops sending and stops: an entry sent and not recorded becomes a fork after restart.
- `Journal` keeps the node's records in `airc-store`; its upgrade path rewrites what earlier builds stored (see [crates/store/AGENTS.md](../store/AGENTS.md)).
- `fixtures` (feature `test-utils`) holds nodes, envelopes, and retry keys for tests and benchmarks of other crates.
- In tests, `cucumber` names `airc-testing`. Select tags with `cargo xtask scenario runtime-journal TAG` or `cargo xtask scenario runtime-outbox TAG`.
