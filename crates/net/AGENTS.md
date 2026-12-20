# airc-net

- The node sees `PeerId`, `Datagram`, and `MAX_DATAGRAM_BYTES` only. iroh stays inside `airc_net::iroh`, whose `Transport` the daemon and the mailbox drive.
- `sim` (feature `sim`, also enabled by `test-utils`) is the deterministic network used by node tests: seeded delivery order, loss, duplication, and partitions. Node tests pass time explicitly. It is kept in this repository; see [docs/dependencies.md](../../docs/dependencies.md).
- iroh tests use loopback addresses. Operation across NAT is covered only by [docs/network-test.md](../../docs/network-test.md).
- Write transport behaviour scenarios in executable Gherkin under `tests/features/`. The `behaviour` target reads that directory and uses the public `Transport` API, a loopback relay, and `test-utils`. `cucumber` names `airc-testing`, a renamed development dependency ([crate rules](../testing/AGENTS.md)). Run `cargo xtask scenario net`, optionally with a tag. Native tests in `tests/iroh.rs` stay until every assertion of a migrated family is mapped. See [ADR 0052](../../docs/adr/0052-net-behaviour-tests.md) and the [BDD guide](../../docs/bdd-best-practices.md).
