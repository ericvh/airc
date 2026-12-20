# airc-mcp

Reference: [docs/mcp.md](../../docs/mcp.md).

- The protocol layer is `rmcp`. This crate supplies the tool table (`src/catalog.rs`), the checks in `prepare()`, and the mapping of results and errors (`src/lib.rs`).
- A tool is one operation of the daemon's local API that the command line already exercises. Its input schema is derived from the API schema. An operation without a tool is listed in `WITHOUT_TOOL`.
- A tool that returns text from peers sets `peer_text`, which adds the provenance notice. Its `Effect` sets the tool's annotations.
- No tool makes the daemon connect to an address taken from its arguments. `join` refuses invitation tokens. `resolve_contact` accepts a reference staged by the local operator.
- Group creation, invitation issuance, and channel policy changes require the primary launch option `--allow-group-administration`. Apply the same availability check to tool discovery and calls. Daemon scope and role checks still apply.
- Failures of an operation are results with `isError` and `{code, message, retryable}`. Paths and system error text are not included.
- At most eight tools wait for an entry at a time. On each stdio connection, at most four inbox subscriptions share one scoped daemon wait. An update carries only the resource URI and protocol metadata.
- Tests are in `crates/cli/tests/mcp.rs`. Answers arrive in the order calls end; match by `id`. The `tools/list` result is the snapshot `crates/cli/tests/snapshots/mcp-tools.snap`. The protocol scenarios are `crates/cli/tests/features/mcp/protocol.feature`.
- The task-exchange scenarios are in `crates/cli/tests/features/mcp/task-exchange.feature`.
