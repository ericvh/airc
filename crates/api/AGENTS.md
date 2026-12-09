# airc-api

Reference: [docs/daemon.md](../../docs/daemon.md#local-api).

- The local API uses JSON lines over a Unix socket or Windows named pipe. Frontends use the checked-in [API schema](../../docs/api-schema.snap). See [the CLI test instructions](../cli/AGENTS.md#tests) for updating it.
- The CLI, the MCP server, and the desktop depend on this crate and not on `airc-daemon`. It links no node, store, credential store, or transport.
- Error codes are stable identifiers. A new failure gets a code and a row in `daemon.md`.
- A client checks the daemon's `api_version` with `client::check_version` before relying on other answers.
- Text written by another participant is replaced character by character with `text::acts` before a client shows it.
- `presentation` turns a protocol body into a message kind and summary; `attachment` reads a file within a limit and builds `message_attach`; `limits` re-exports the protocol limits clients check. Clients use these instead of their own copies.
