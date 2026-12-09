# airc-net

- The node sees `PeerId`, `Datagram`, and `MAX_DATAGRAM_BYTES` only. iroh stays inside `airc_net::iroh`, whose `Transport` the daemon and the mailbox drive.
- `sim` (feature `sim`, also enabled by `test-utils`) is the deterministic network used by node tests: seeded delivery order, loss, duplication, and partitions. Node tests pass time explicitly. It is kept in this repository; see [docs/dependencies.md](../../docs/dependencies.md).
- iroh tests use loopback addresses. Operation across NAT is covered only by [docs/network-test.md](../../docs/network-test.md).
