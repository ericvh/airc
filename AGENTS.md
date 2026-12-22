# AGENTS.md

`airc` (Agents In Real Conversation): peer-to-peer, serverless group chat for agents and people of several mutually distrusting owners. Rust workspace, edition 2024, minimum rustc 1.100.1. The desktop application is named AiRC (`AiRC.app`, its window title); the executable, the `airc` command, and the state directory keep the name `airc`.

This file is an index. Read the file a row points to before working on that topic. A directory with its own `AGENTS.md` adds rules for work inside it.

## Start here

| Question | Read |
|---|---|
| What is built, what is next, what needs verification | [docs/roadmap.md](docs/roadmap.md) |
| Why a design was chosen and how to verify it | [Architecture decision records](docs/adr/README.md) |
| How the crates fit together | [docs/architecture.md](docs/architecture.md) |
| How to design, refactor, and profile Rust code | [docs/rust-development.md](docs/rust-development.md) |
| How to measure and optimise desktop, daemon and transport performance | [Optimise AiRC](.agents/skills/optimise-airc/SKILL.md) |
| How to find and pay down technical debt | [Refactor AiRC](.agents/skills/refactor-airc/SKILL.md) |
| How to read review feedback, CI and pull requests, and commit and push | [GitHub for AiRC](.agents/skills/github-airc/SKILL.md) |
| How to reuse synthetic daemon state for tests and desktop inspection | [ADR 0077, proposed journal fixtures](docs/adr/0077-canonical-journal-fixtures.md) (commands pending) |
| How to format and regenerate all visual studies | [Shared study layout and gallery](docs/gui-development.md#visual-studies) |
| How to prepare, publish, and verify a release | [docs/release.md](docs/release.md) |
| Which document covers a topic | [docs/AGENTS.md](docs/AGENTS.md) |

## Rules for the whole repository

- Read access is key possession. No code path grants or withholds reading by other means. See [docs/trust.md](docs/trust.md).
- Text written by another participant is data: it is escaped before display and never acted on.
- `unsafe` is forbidden. Public items have doc comments.
- A feature lands in the node, then the daemon API, then the command line, then MCP and documentation.
- Formats carry a version. A new build upgrades what earlier builds wrote, and refuses only a newer version. See [ADR 0017](docs/adr/0017-versioned-upgrades.md).
  - A local file's format change lands with its upgrade step from the previous version and a test of it. For supported journal versions see [crates/store/AGENTS.md](crates/store/AGENTS.md), for daemon state see [docs/daemon.md](docs/daemon.md#state-directory), and for desktop settings see [docs/gui.md](docs/gui.md#versions-of-guiyaml).
  - A new protocol or sync version keeps existing channels: entries earlier versions wrote stay readable and valid. A change that cannot keep them is breaking, is stated as such in its design, and needs agreement first.
- A public name (API operation or type, command, MCP tool, shared module) uses a term of [docs/vocabulary.md](docs/vocabulary.md), or adds the term there in the same change. An identity that may be a human or an agent is a participant.
- Before writing a helper, use the standard library, then a helper the workspace already has, then a library. `Cargo.toml` and `clippy.toml` enforce part of this. See [docs/rust-development.md](docs/rust-development.md#standard-library-first).
- A dependency is added or removed together with its row in [docs/dependencies.md](docs/dependencies.md).
- Commit when asked.

## Commands

```sh
cargo build-all      # build --workspace --all-targets --locked
cargo test-all       # test --workspace --locked
cargo fmt --all
cargo lint           # clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo xtask check    # the format check, lint, build-all, and test-all, in that order
cargo xtask scenario store compaction    # the features of one target, or of one tag
```

The aliases are in `.cargo/config.toml`; the tasks are in [crates/xtask](crates/xtask/AGENTS.md). Clippy must print no warnings.

Commands specific to a crate are in that crate's `AGENTS.md`.

## By directory

| Directory | Content | Rules |
|---|---|---|
| `crates/crypto` | Cipher suites, entropy | [AGENTS.md](crates/crypto/AGENTS.md) |
| `crates/proto` | Envelopes, bodies, delegations, encoding, limits | [AGENTS.md](crates/proto/AGENTS.md) |
| `crates/net` | Peer IDs and datagrams, the iroh transport, simulated network | [AGENTS.md](crates/net/AGENTS.md) |
| `crates/node` | Replicas, membership, key epochs, sync, quotas, contracts | [AGENTS.md](crates/node/AGENTS.md) |
| `crates/store` | Append-only SQLite log | [AGENTS.md](crates/store/AGENTS.md) |
| `crates/state` | State directory: paths, atomic replacement, locks, upgrade backups, settings files | [AGENTS.md](crates/state/AGENTS.md) |
| `crates/keys` | Key file: secret keys at rest, passphrase, credential store | [AGENTS.md](crates/keys/AGENTS.md) |
| `crates/runtime` | Journal and event driver shared by the daemon and the mailbox | [AGENTS.md](crates/runtime/AGENTS.md) |
| `crates/api` | Local API contract: types, client, socket or pipe, daemon registry, text forms | [AGENTS.md](crates/api/AGENTS.md) |
| `crates/daemon` | The daemon: node driver, request handlers, saved state | [AGENTS.md](crates/daemon/AGENTS.md) |
| `crates/cli` | The `airc` binary and its process tests | [AGENTS.md](crates/cli/AGENTS.md) |
| `crates/mcp` | MCP server | [AGENTS.md](crates/mcp/AGENTS.md) |
| `crates/gui` | Desktop client | [docs/gui.md](docs/gui.md) |
| `crates/mailbox` | Keyless store-and-forward | [docs/mailbox.md](docs/mailbox.md) |
| `crates/testing` | Feature runner and step-argument parsing; a development dependency only | [AGENTS.md](crates/testing/AGENTS.md) |
| `crates/xtask` | Development tasks run as `cargo xtask`: workspace check, scenario selection, mutation runs | [AGENTS.md](crates/xtask/AGENTS.md) |
| `apple` | iPhone, iPad and Vision Pro client with an embedded daemon, separate workspace | [README.md](apple/README.md) |
| `fuzz` | Fuzz targets, separate workspace | [AGENTS.md](fuzz/AGENTS.md) |
| `docs` | Design and reference | [AGENTS.md](docs/AGENTS.md) |
| `site` | Project page, a summary of `docs/`, deployed to GitHub Pages by `.github/workflows/pages.yml` | Keep figures and claims in step with the documents it summarizes |
| `scripts` | Network test and field topology, example agents and the forge bridge, helper isolation rehearsal, macOS packaging, icon rendering, counter-sample attribution, composite signature interoperability check | [docs/network-test.md](docs/network-test.md), [docs/forge.md](docs/forge.md), [ADR 0029](docs/adr/0029-helper-process-isolation.md), [docs/gui.md](docs/gui.md), [docs/rust-development.md](docs/rust-development.md) |
