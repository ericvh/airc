# airc-net

- `Transport` is the boundary. The node sees no iroh type.
- `sim` is the deterministic network used by node tests: seeded delivery order, loss, partitions, and clock. It is kept in this repository; see [docs/dependencies.md](../../docs/dependencies.md).
- iroh tests use loopback addresses. Operation across NAT is covered only by [docs/network-test.md](../../docs/network-test.md).
