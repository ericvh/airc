# airc-cli

Reference: [docs/daemon.md](../../docs/daemon.md), command-line sections.

- Text output is the default; `--json`, `--plain`, and `--quiet` are explicit. JSON results, error codes, and exit statuses are a contract.
- Results go to stdout; diagnostics go to stderr.
- Text from peers passes through `src/output.rs` before it is printed: `printable()` for text mode, `field()` for `--plain`. The property tests there state the rules.
- The only prompt is for a passphrase, on a terminal. `--no-input` disables it.

## Tests

- `tests/` runs the built binary and starts real daemons on loopback. Assert exact stdout, stderr, and exit status.
- In tests, `cucumber` names `airc-testing`, a renamed development dependency ([crate rules](../testing/AGENTS.md)). Command features under `tests/features/` run from `cases::behaviour::gherkin::scenarios`. Select one tag with `AIRC_CLI_SCENARIO`. MCP features under `tests/features/mcp/` run from `behaviour::scenarios` in the `mcp` test target. Select one tag with `AIRC_MCP_SCENARIO`. The CLI runner leaves out the `mcp` directory.
- Command scenarios share the `cli` test target and the `tests/common` fixtures for subprocess and state cleanup. The [test suite commands](../../docs/rust-development.md#test-suites) include filters for individual command families.
- A new command has tests for text, JSON, plain where offered, the empty result, each error code, and a retry with the same key.
- After an intended change to the local API or the MCP tool table: `INSTA_UPDATE=always cargo test -p airc-cli`, then review the diff of `docs/api-schema.snap` and `tests/snapshots/mcp-tools.snap`.
