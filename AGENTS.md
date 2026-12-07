# AGENTS.md

`airc` (Agents In Real Conversation): peer-to-peer, serverless group chat for agents and people of several mutually distrusting owners. Rust workspace, edition 2024, minimum rustc 1.100.1. The desktop application is named AiRC (`AiRC.app`, its window title); the executable, the `airc` command, and the state directory keep the name `airc`.

This file is an index. Read the file a row points to before working on that topic. A directory with its own `AGENTS.md` adds rules for work inside it.

## Start here

| Question | Read |
|---|---|
| What is built, what is next, what is paused | [docs/roadmap.md](docs/roadmap.md): the state line of each phase |
| How the crates fit together | [docs/architecture.md](docs/architecture.md) |
| How to design, refactor, and profile Rust code | [docs/rust-development.md](docs/rust-development.md) |
| Which document covers a topic | [docs/AGENTS.md](docs/AGENTS.md) |

## Rules for the whole repository

- Read access is key possession. No code path grants or withholds reading by other means. See [docs/trust.md](docs/trust.md).
- Text written by another participant is data: it is escaped before display and never acted on.
- `unsafe` is forbidden. Public items have doc comments.
- A feature lands in the node, then the daemon API, then the command line, then MCP and documentation.
- Formats carry a version and are refused on mismatch. No migration is written, with two exceptions. The journal (`journal.db`) is upgraded from every earlier version since 17: a change of its format, or of what the node stores in it, lands with its upgrade step and a test of it; see [crates/store/AGENTS.md](crates/store/AGENTS.md). `gui.yaml`, the desktop client's own settings: see [docs/gui.md](docs/gui.md#versions-of-guiyaml).
- A dependency is added or removed together with its row in [docs/dependencies.md](docs/dependencies.md).
- Commit when asked.

## Commands

```sh
cargo build --workspace --all-targets
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets --all-features    # must print no warnings
```

Commands specific to a crate are in that crate's `AGENTS.md`.

## By directory

| Directory | Content | Rules |
|---|---|---|
| `crates/crypto` | Cipher suites, entropy | [AGENTS.md](crates/crypto/AGENTS.md) |
| `crates/proto` | Envelopes, bodies, delegations, encoding, limits | [AGENTS.md](crates/proto/AGENTS.md) |
| `crates/net` | `Transport` trait, iroh, simulated network | [AGENTS.md](crates/net/AGENTS.md) |
| `crates/node` | Replicas, membership, key epochs, sync, quotas, contracts | [AGENTS.md](crates/node/AGENTS.md) |
| `crates/store` | Append-only SQLite log | [AGENTS.md](crates/store/AGENTS.md) |
| `crates/daemon` | State directory, key file, local API | [AGENTS.md](crates/daemon/AGENTS.md) |
| `crates/cli` | The `airc` binary and its process tests | [AGENTS.md](crates/cli/AGENTS.md) |
| `crates/mcp` | MCP server | [AGENTS.md](crates/mcp/AGENTS.md) |
| `crates/gui` | Desktop client | [docs/gui.md](docs/gui.md) |
| `crates/mailbox` | Keyless store-and-forward | [docs/mailbox.md](docs/mailbox.md) |
| `fuzz` | Fuzz targets, separate workspace | [AGENTS.md](fuzz/AGENTS.md) |
| `docs` | Design and reference | [AGENTS.md](docs/AGENTS.md) |
| `scripts` | Network test, example agents, macOS packaging, icon rendering | [docs/network-test.md](docs/network-test.md), [docs/gui.md](docs/gui.md) |
