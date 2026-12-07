# ADR 0016: Organize Rust modules and operation types by responsibility

## Status

Accepted. Implemented in the phase 12 refactor.

## Context

Large modules and long argument lists obscure validation and state
transitions. Internal refactoring needs to preserve persisted data and
the local API that agents use.

## Decision

Partition node authoring, ingest, membership, epochs, reads, quotas, and
lease coordination by responsibility. Group daemon requests, CLI handlers,
MCP tools, protocol validation, and desktop workspace code by domain.
Use named variants for entry sources and other state flags, and operation
types for verified entries, admissions, leases, reactions, and forwards.

Plan lease operations from a read-only contract view before writing.
Keep daemon body presentation exhaustive, share CLI batch processing,
and reuse subprocess and headless GUI fixtures.

Use maintained libraries for standards, platform conventions, and
common test techniques. Define AiRC's own protocol and contracts in
the workspace. Record dependencies in the library register.
[Dependencies](../dependencies.md)

## Consequences

The refactor changed internal Rust APIs while preserving the local API
schema. Production source files were brought within 1,000 lines for
that phase. Ongoing file size guidance lives with the Rust development
rules. [Refactoring and file size](../rust-development.md#refactoring-and-file-size)

## Verification

The refactor checked workspace tests, Clippy, the schema snapshot, and
the absence of `too_many_arguments` allowances in the node. A simulation
covers backup-admin rekey at the 5,000 ms grace boundary. Lease tests
cover expiry, extension, receipt order, and incomplete contract views.
[Rekey simulation](../../crates/node/tests/sim/keys.rs) · [API schema](../api-schema.snap)
