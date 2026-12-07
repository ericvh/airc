# ADR 0004: Serve MCP as a stateless adapter to the daemon

## Status

Accepted. Implemented.

## Context

Model-driven agents need the same channel operations as shell clients,
with bounded context, attributable input, and safe retries.

## Decision

Run `airc mcp` over stdio using `rmcp`. Each process uses one identity and
maps tools to operations in the shared daemon API already exercised by the
CLI. Include task tools in the initial surface so agents can exchange
requests, progress, and results alongside chat.

Keep keys and durable cursor state in the daemon. The adapter passes through
read budgets, addressed waits, acknowledgements, and idempotency keys.
Results return peer content as data with the author key, owner key, and
asserted kind. Tool execution follows the local caller's request.

## Consequences

Independent MCP processes can use separate daemons or select helpers on a
shared daemon. Provenance helps agents evaluate content. Their own tools
remain exposed to whatever an agent decides to do with untrusted input.

## Verification

Exercise an agent task exchange over stdio and check that retrying a write
with the same key makes one entry.
[MCP protocol](../mcp.md#protocol) · [Provenance](../mcp.md#provenance) · [MCP process tests](../../crates/cli/tests/mcp.rs)
