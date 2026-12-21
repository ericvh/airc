# ADR 0052: Migrate network behaviour tests to executable Gherkin

## Status

Proposed. The first family, `transport/paths.feature`, covers relay and
direct delivery and the datagram size boundary. Run it with
`cargo xtask scenario net paths`. The native tests stay until their
assertions are mapped.

## Context

`airc-net` owns peer IDs and datagrams, the iroh transport with its
pacing, ingress fairness, connection limits, key exchange, and peer
authentication, and the seeded simulator.
[Network crate contract](../../crates/net/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained the simulator, pacing, ingress, and real transport tests because
they assert negotiated groups, actual addresses, and datagrams. A step
can observe each of those, so under the
[decision rule](../crate-behaviour-migration.md#decision-rule) they are
not reasons to retain Rust. This ADR replaces that disposition. Transport
scenarios use the real iroh transport and a loopback relay, as the
native tests and the Node relay features do.

The crate has 33 tests. Laid out as Examples rows, they show these gaps:

- The per-peer connection limit is tested only at one.
- Address validation, lookup, discovery with shared peers, and work
  charging through the transport have no network-level test.
- The simulator is tested at loss and duplication rates of 0 and 1000
  per mille only; pacing has no row for a zero read rate, and the read
  rate has one row.
- No row presents an acceptor-role proof from a dialer, or a proof over
  the wrong endpoint IDs.

## Decision

Migrate the network tests into features under
`crates/net/tests/features/<subject>/`. Transport and peer-authentication
bindings use the public `Transport` API with `test-utils` and raw iroh
endpoints for forged peers, in an integration target. Pacing and ingress
use `pub(super)` items, so their bindings run in the crate's own test
module under `src/iroh`, with a runner there. A step that retries until
a deadline says so in its text.

| Source | Disposition |
|---|---|
| `src/sim.rs`, 3 tests | Scenarios and an outline in `sim/delivery.feature`. |
| `src/iroh/pacing.rs`: `reads_beyond_the_burst_wait_for_the_refill` | Outline in `pacing/read-allowance.feature`. |
| `src/iroh/pacing.rs`: `sub_millisecond_reads_sustain_the_configured_rate` | Rust: non-linear control. Each returned pause feeds the next read time. |
| `src/iroh/pacing.rs`: `reads_slower_than_the_rate_never_wait` | Rust: generated cases, 10,000 computed read times. |
| `src/iroh/ingress.rs`: service order, work allowance, debt, and node-wide allowance, 5 tests | Scenarios and outlines in `ingress/fair-service.feature`. |
| `src/iroh/ingress.rs`: `named_endpoints_get_half_the_service_against_many_others`, `a_class_waiting_for_allowance_banks_no_service` | Rust: non-linear control. Each round refills a queue only when it is empty. |
| `src/iroh/ingress.rs`: `flows_stay_bounded_while_endpoint_keys_cycle` | Split. A debt cap at the limit and one past it becomes a scenario. The cycle over 20,000 computed keys stays in Rust: generated cases. |
| `src/iroh/ingress.rs`: `a_connection_queues_one_datagram_and_waits_for_room` | Rust: non-linear control. A spawned push is observed blocked before room is made. |
| `tests/iroh.rs`: paths, restart, shared connection, limits, read rate, key exchange, contact record, 10 tests | Scenarios and outlines in `transport/`. Node relay wording carries over. |
| `tests/iroh.rs`: `a_send_after_a_corrected_route_does_not_wait_for_the_dial_to_the_stale_one` | Rust: non-linear control. A spawned stale send, a poll until dialing, and a branch on arrival order. |
| `tests/iroh.rs`: `a_send_cancelled_during_peer_authentication_frees_its_connection` | Rust: non-linear control. A spawned acceptor switches on a flag and drains channels until timeouts. |
| `tests/iroh.rs`: pinning, earlier builds, and forged proofs, 6 tests | Outlines in `peer-auth/pinning.feature` and `peer-auth/forged-proofs.feature`. |
| `tests/connection_benchmark.rs`: `benchmark_connection_setup` | Rust: measurement. |

New rows cover the gaps listed in the context.

Start with `transport/paths.feature`, reusing the Node relay wording for
using the relay and knowing a relay address. Add the size-limit rows from
the same steps. Apply the [BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show which paths, limits, groups, and proofs the transport
accepts, as rows. Nine Rust tests remain: six for non-linear control, two
for generated cases, and one measurement. The crate gains `airc-testing`
as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

`cargo test --locked -p airc-net --all-features` runs the native
baseline. Map each assertion to a scenario observation or a retained
test. Change an expected group and check that the failure names the
feature line and the actual group. Review each binding against its step
text.
