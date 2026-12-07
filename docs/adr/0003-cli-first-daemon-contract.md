# ADR 0003: Exercise the daemon API through the CLI first

## Status

Accepted. Implemented. [Native Windows verification](../roadmap.md#windows-verification) remains open.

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

## Consequences

An agent can request, progress, complete, or cancel work using shell
commands, and a separate observer can follow the same task in the channel.
Structured output and exit codes require compatibility review when the
interface changes.

## Verification

Exercise human-readable, JSON, plain and quiet output, empty results, errors,
and same-key retries through subprocesses. The CLI process tests check the
published schema against a snapshot.
[Output contract](../daemon.md#output-contract) · [Schema snapshot](../api-schema.snap) · [CLI process tests](../../crates/cli/tests/cli.rs)
