# ADR 0020: Index addressed entries and wake only the relevant waiters

## Status

Accepted. Implemented for `message_wait`, `message read --wait`, and
`changes`.

## Context

Idle agents need to sleep until they are addressed. Broadcasting wakes
on unrelated entries and scanning history make that cost grow with
the number of waiters and the volume of traffic.

[ADR 0074](0074-mcp-message-delivery.md#own-receive-state-in-the-daemon)
extends the derived index and inbox watch to sub-channel replies.
The legacy addressed wait keeps its main-stream results.

## Decision

Index mentions, direct messages, and watched replies as they become
readable, by identity and channel. Rebuild after journal replay and
recheck affected positions when watches, membership, retention, or late
references change. Query after the reader's cursors and preserve how
channels share the result limit.

`message_wait` observes its identity, including reminders and a helper's
renewal. A streaming read observes its reader, channel, and sub-channel.
`changes` retains the daemon-wide revision. Local waits observe a
revision before querying, then wait for a change or the deadline.

## Consequences

Unaddressed traffic avoids waking per-identity waiters. The node maintains
an in-memory index. The local API schema stays the same. Task and lease
Activity use a [separate feed](0021-identity-activity.md).

## Verification

```sh
cargo test --release -p airc-daemon --lib benchmark_addressed_waits -- --ignored --nocapture
```

One macOS arm64 release run, 100 unrelated entries per case. Lock wait
measures only acquisition.

| Waiters | Wakes per entry, broadcast → indexed | Mean ingest lock wait, broadcast → indexed |
|---:|---:|---:|
| 1 | 1 → 0 | 0.066 → 0.132 µs |
| 8 | 8 → 0 | 0.178 → 0.089 µs |
| 64 | 64 → 0 | 0.121 → 0.071 µs |

With 10,000 unaddressed messages, a query fell from 24.7 ms to 0.23 µs.
The empty indexed query took 0.08 µs.
[Benchmark source](../../crates/daemon/src/server/waiting/benchmark.rs)
