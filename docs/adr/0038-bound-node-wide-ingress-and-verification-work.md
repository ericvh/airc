# ADR 0038: Bound node-wide ingress and verification work

## Status

Accepted on 2026-12-09. Implemented in the iroh transport, the daemon, and
the mailbox. Extends [ADR 0002](0002-multi-owner-agent-guardrails.md).
Verification outside the core lock is not implemented; see Consequences.

## Context

ADR 0002 bounds connections, streams, and the read rate of each connection,
and meters accepted entries per owner and channel. Three gaps remained
([architecture decision review](../adr-review.md#denial-of-service-and-resource-isolation)):

- No bound applied to the sum over connections: 256 connections with
  endpoints that connected by themselves could deliver 256 MiB/s.
- Owner quotas meter stored entries only. Input the node refuses still costs
  decoding and signature checks, and an envelope signed for a channel the
  node does not track is verified before it is dropped. One datagram of
  eight hybrid-suite envelopes costs about 6.5 ms of verification on an
  Apple M1 Pro, at 46,859 bytes.
- The daemon handled each datagram while holding the shared core, which
  every local request also locks. Received datagrams waited in one queue of
  256 in arrival order, and the daemon's loop accepted local connections
  between datagrams.

Measured before this decision with `benchmark_busy_ingress` (Verification),
32 endpoints sending such datagrams delayed a member's message to the hub by
2.4 s at the median and 4.2 s at the 99th percentile, and local requests by
157 ms and 2.3 s.

## Decision

The transport bounds bytes and schedules endpoints; the receiver reports
the work each datagram cost; the daemon lets local requests go first.

| Element | Rule |
|---|---|
| Node-wide byte budget | `Limits::node_bytes_per_second`, 16 MiB/s, after a burst of `node_burst_bytes`, 32 MiB, bounds the bytes `Transport::recv` hands over from all connections together. The per-connection read rate of 1 MiB/s after 8 MiB stays |
| Ingress queue | Each endpoint is a flow with at most one datagram waiting per open connection, and a connection reads its next stream only once its datagram is taken. A flow that is not served slows its sender through QUIC flow control. Waiting datagrams are bounded by the connections, as the queue of 256 bounded them before |
| Fair scheduling | `Transport::recv` serves flows by start-time fair queueing over their cost: each datagram's bytes, counted as the time they take at the node-wide rate, plus the work reported for the endpoint. A flow that starts to wait begins at its class's virtual time and saves up no idle time |
| Classes | Endpoints the node named (added by address or dialed) and all other endpoints are two classes. While both have datagrams waiting, each gets half the service, so endpoints that connected by themselves cannot take the processing of configured peers, as ADR 0002's admission already keeps their connection places |
| Verification accounting | The daemon and the mailbox measure the time the node takes for each datagram, decoding, signature checks, and ACL resolution included, whether it accepts or refuses the input, and report it with `Transport::charge`. The charge moves the endpoint back in the fair order and spends its work allowance, `Limits::work_per_second`, 500 ms per second, after a burst of `work_burst`, 4 s. An endpoint without allowance is not read until it refills. The accounting is per endpoint and apart from owner quotas: refused input spends no owner's quota, and an endpoint cannot spend another's allowance |
| Local requests | The daemon's loop handles one datagram per lock of the core. Before each datagram it waits, for at most 20 ms, until no local request is in progress and every caller waiting for the core has locked it. Requests that wait for an entry do not count. A local request therefore waits for at most the datagram in progress, and datagrams still progress while requests keep arriving |
| Local connections | A task of its own accepts local connections, so a busy loop delays no connection. The connection budget of [ADR 0003](0003-cli-first-daemon-contract.md#amendments) applies there |

The node and its verification are unchanged. A datagram is at most
`MAX_BATCH`, eight, envelopes, which bounds the work of one lock hold.

## Consequences

- With the defaults, the transport hands over at most 16 MiB/s, against
  256 MiB/s before. A catch-up from many peers at once is bounded by it; one
  peer is bounded by its connection's 1 MiB/s as before.
- An endpoint's datagrams cost at most 500 ms of handling per second after
  a burst of 4 s, accepted or refused. A catch-up from one peer that costs
  more, such as more than about 4,400 hybrid-suite entries at about 0.9 ms
  each, continues at that rate. Endpoints are free to create, so the
  allowance bounds work per endpoint and the fair order and the classes
  bound the share of all others.
- A local request waits for at most the datagram in progress, about 6.5 ms
  for the costliest input measured, and the loop yields for at most 20 ms
  per datagram, so a stream of local requests slows datagram handling to no
  fewer than about 50 datagrams per second.
- Verification still runs under the core lock. Moving it out needs a node
  interface that accepts envelopes verified beforehand; the bound above
  makes that unnecessary for the latency stated here. Review this if one
  datagram's work grows, for example with a larger `MAX_BATCH`.
- Work is measured as elapsed time, which includes time the thread was
  descheduled; under CPU contention an endpoint is charged more than its
  datagrams cost.
- The mailbox drives the same transport and reports its work the same way.

## Verification

`benchmark_busy_ingress` in `crates/daemon/tests/benchmark.rs` runs a hub
and a member daemon on loopback in one process with four Tokio workers. The
member was admitted by invitation and, unless `AIRC_BENCH_ADD_MEMBER=0`, the
hub added it by address. After 40 messages and 200 local requests at rest,
`AIRC_BENCH_FLOODERS` endpoints (32 by default) each send, from four
concurrent senders, datagrams of eight hybrid-suite envelopes for a channel
the hub does not track, and the measurement repeats: the member sends one
message at a time and the hub reads it with `message_read` waiting; then
the hub answers `status` and a page of 20 messages alternately, 5 ms apart.

```
cargo test --release -p airc-daemon --test benchmark benchmark_busy_ingress -- --ignored --nocapture
```

Apple M1 Pro, macOS 27, rustc 1.100.1, release profile, master `63973df`
before and this change after. Milliseconds; delivery over 40 messages,
local requests over 200:

| Under load | Delivery p50 / p99 / max | Local request p50 / p99 / max |
|---|---|---|
| Before, 32 endpoints, member added | 2,357 / 4,165 / 4,165 | 157 / 2,273 / 2,436 |
| After, 32 endpoints, member added | 20.3 / 28.6 / 28.6 | 6.68 / 7.27 / 7.49 |
| After, 32 endpoints, member not added | 20.2 / 34.2 / 34.2 | 6.60 / 7.16 / 7.99 |
| After, 128 endpoints, member not added | 20.2 / 106.8 / 106.8 | 6.61 / 7.11 / 9.42 |

At rest, delivery took 0.3–0.5 ms at the median and local requests
0.12–0.18 ms, before and after. The process used one core, 101–110% CPU,
under load in every run: the hub's loop is the bottleneck. The stated
bounds are a member's delivery within 110 ms at the 99th percentile and a
local request within 10 ms, with up to 128 busy endpoints sending the
costliest input measured. An intermediate step that kept local connections
accepted by the loop measured local requests at 26–28 ms median and
134–323 ms at the 99th percentile; accepting them in their own task gave
the figures above.

Unit tests in `crates/net/src/iroh/ingress.rs` check that a small flow is
served between the datagrams of a large one, that named endpoints get half
the service against 30 others, that charged work holds a flow back until
its allowance refills, that the node-wide byte allowance paces every flow,
and that a connection queues one datagram and waits for room. The
transport tests in `crates/net/tests/iroh.rs` pass unchanged. The benchmark
runs on one host; the bound across real networks and with many genuine
peers catching up at once is not measured.
[Transport limits](../architecture.md#iroh-transport) · [Ingress](../../crates/net/src/iroh/ingress.rs) · [Benchmark](../../crates/daemon/tests/benchmark.rs)
