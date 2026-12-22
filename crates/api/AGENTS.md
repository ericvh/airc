# airc-api

Reference: [docs/daemon.md](../../docs/daemon.md#local-api).

- The local API uses JSON lines over a Unix socket or Windows named pipe. Frontends use the checked-in [API schema](../../docs/api-schema.snap). See [the CLI test instructions](../cli/AGENTS.md#tests) for updating it.
- The CLI, the MCP server, and the desktop depend on this crate and not on `airc-daemon`. It links no node, store, credential store, or transport.
- Error codes are stable identifiers. A new failure gets a code and a row in `daemon.md`.
- A client checks the daemon's `api_version` with `client::check_version` before relying on other answers.
- Text written by another participant is replaced character by character with `text::acts` before a client shows it.
- `presentation` turns a protocol body into a message kind and summary; `attachment` reads a file within a limit and builds `message_attach`; `limits` re-exports the protocol limits clients check. Clients use these instead of their own copies.
- `connection` opens blocking connections to a `Target` (local, or pinned to an identity for a forwarded socket) and keeps one per thread; `lists` decodes list results; `participant` assembles `participant_get`'s `Participant`, shared by the daemon and the fallback of a client; `ssh` forwards and discovers daemons on remote Unix hosts. Its discovery script is built from `airc_state::{UNIX_BASES, DIRECTORY, SOCKET}` and `discovery::{DIRECTORY, PREFIX}`; a rename there changes the script. `process` runs a child process within a time limit, for that discovery and the desktop's calls of the `airc` command.
- `text::short`, `text::is_token`, `text::now_ms`, and `text::ago` are the one identity shortening, token shape, clock, and relative time of every client.
- `cucumber` names the development dependency `airc-testing`. The features in `tests/features/` run in `tests/behaviour.rs` through the public interface: `cargo xtask scenario api`. Invitation, peer address, and contact tokens are the migrated families of [ADR 0051](../../docs/adr/0051-api-behaviour-tests.md); a native test stays until each of its assertions is mapped.
- `Message.kind`, `Channel.kind`, `Addressed.channel_kind`, and `Quorum.kind` are enums whose unit variants serialize to the documented strings; the `Unknown` variant, `#[serde(other)]` and absent from the schema, reads a kind a newer daemon adds.
