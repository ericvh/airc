# Runtime step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Set send limits and queue datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the driver has a send limit of {int}` | [Runtime](../behaviour/outbox.rs#L110) |
| When | `^the driver queues (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$` | [Runtime](../behaviour/outbox.rs#L115) |
| Then | `^the driver has admitted (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+ in order)$` | [Runtime](../behaviour/outbox.rs#L160) |
| Then | `^(datagrams are\|no datagrams are) waiting$` | [Runtime](../behaviour/outbox.rs#L168) |

## Finish sends and clear waiting datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the transport finishes sending (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$` | [Runtime](../behaviour/outbox.rs#L123) |
| When | `the driver checks the queue for sends it can start` | [Runtime](../behaviour/outbox.rs#L147) |
| When | `the driver clears the waiting datagrams` | [Runtime](../behaviour/outbox.rs#L155) |
| Then | `the send of datagram {int} is still in progress` | [Runtime](../behaviour/outbox.rs#L196) |

## Observe send deadlines and cancellation

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the clock reaches just before the deadline for datagram {int}` | [Runtime](../behaviour/outbox.rs#L176) |
| When | `the clock reaches the send deadline` | [Runtime](../behaviour/outbox.rs#L191) |
| Then | `the send of datagram {int} is cancelled` | [Runtime](../behaviour/outbox.rs#L206) |
