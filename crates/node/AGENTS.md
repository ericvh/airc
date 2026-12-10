# airc-node

Design: [docs/architecture.md](../../docs/architecture.md#node-and-replica) (module responsibilities), [docs/trust.md](../../docs/trust.md), [docs/coordination.md](../../docs/coordination.md), [docs/identity-recovery.md](../../docs/identity-recovery.md), [docs/succession.md](../../docs/succession.md).

- The node is synchronous and owns no clock, socket, or thread. Time and messages enter through its methods and `tick`.
- Derived state (membership, contracts) is a function of the set of entries, independent of arrival order. A new derivation has a test that permutes arrival.
- Every write takes an idempotency key; a retry with the same key writes once.
- Tests: `tests/sim.rs` on the simulated network, with loss and partitions where ordering matters; `proptest` for resolvers. `tests/iroh.rs` covers the real transport on loopback. `tests/owner_history.rs` covers detached owner histories and peer bindings; `tests/owner_migration.rs` covers bootstrap from enrolled owners, rosters, history keys, and history archives. Fixtures shared by these targets are in `tests/common/mod.rs`.
- Write Node behaviour scenarios in executable Gherkin under `tests/features/`. The `sim` target reads `tests/features/sim/` and uses the seeded simulator. The `iroh` target reads `tests/features/relay/` and uses real loopback endpoints. Retain a Rust test only for a reason the [decision rule](../../docs/crate-behaviour-migration.md#decision-rule) names, in the owning test target. See [ADR 0039](../../docs/adr/0039-node-behaviour-tests.md) and the [BDD guide](../../docs/bdd-best-practices.md).
- In tests, `cucumber` names `airc-testing`, a renamed development dependency ([crate rules](../testing/AGENTS.md)). Both targets run through `cucumber::Features`; select one tag with `AIRC_NODE_SCENARIO` (`sim`) or `AIRC_NODE_RELAY_SCENARIO` (`iroh`).
- Contract state follows the arbiter's log. The arbiter uses local receipt order to select waiting requests.
