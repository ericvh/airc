# ADR 0003: Exercise the daemon API through the CLI first

## Status

Accepted. Implemented. [Native Windows verification](../roadmap.md#windows-verification) remains open. Amended on 2026-12-09 with a budget of local connections, implemented.

## Context

Shell-driven agents need stable results, retry semantics, and a way to use
the node without embedding it. A process test can exercise the daemon
boundary before additional clients depend on it.

## Decision

Land node operations in the daemon API and expose them through `airc` with
process-level tests before mapping them into MCP and desktop. Treat CLI JSON
results and exit statuses as a contract. Publish the schema, keep consistent
text and quiet output, and offer `--plain` for lists and writes.

Use continuation positions for byte-limited reads. Return author, owner, and
asserted kind with entries. Message send and task commands accept JSON Lines
on stdin and report a result per record. Entry-writing operations support
retry keys where the API provides them. Direct message sends have no bulk
form. Serve the trusted API over a Unix socket or an owner-restricted
Windows named pipe.

### Amendments

Decided on 2026-12-09, by the triage of the
[architecture decision review](../adr-review.md#denial-of-service-and-resource-isolation):

1. **Connection budget.** The daemon serves at most 64 local connections
   at once, trusted and bound helper connections alike; each holds its
   place until it ends. A connection that sends no request within 5 s of
   being accepted is closed, and one helper holds at most 4 bound
   connections; a further `sub_bind` fails with `connection_limit`
   (revised 2026-12-09 after review). A connection accepted while the budget is used up
   takes one of 4 reserved places: it answers `status` and `stop`, refuses
   every other request with `connection_limit` (retryable), and closes
   after 8 requests or 2 s without one. Beyond the reserve a connection is
   closed at once. `status` reports `local_connections` with `open` and
   `limit`. Removing or expiring a helper closes its bound connection,
   which ends its pending wait and frees its place. Connections are
   accepted by a task of their own, apart from the loop that handles
   datagrams ([ADR 0038](0038-bound-node-wide-ingress-and-verification-work.md)).

## Consequences

An agent can request, progress, complete, or cancel work using shell
commands, and a separate observer can follow the same task in the channel.
Structured output and exit codes require compatibility review when the
interface changes. A local client that holds more than 64 connections, such
as many MCP adapters with waiting calls, gets `connection_limit` for
ordinary requests until some end; `status` and `stop` still answer.

## Verification

Exercise human-readable, JSON, plain and quiet output, empty results, errors,
and same-key retries through subprocesses. The CLI process tests check the
published schema against a snapshot.
`status_and_stop_answer_with_the_connection_budget_used_up` in
`crates/cli/tests/cli/helper_connections.rs` takes all 64 places with a
bound helper and idle connections, checks that `daemon status` answers and
`channel list` fails with `connection_limit`, that removing the helper
closes its connection within 3 s and frees its place, and that
`daemon stop` stops a daemon whose places are all taken.
`a_silent_connection_and_extra_bound_connections_take_no_place` checks that
a connection without a request is closed after 5 s and that a fifth bound
connection of one helper is refused.
[Output contract](../daemon.md#output-contract) · [Schema snapshot](../api-schema.snap) · [CLI process tests](../../crates/cli/tests/cli.rs)
