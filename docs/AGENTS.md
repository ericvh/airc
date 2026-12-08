# docs

| Topic | File |
|---|---|
| Delivery phases, sequencing, and remaining verification | [roadmap.md](roadmap.md) |
| Design decisions, rationale, and verification evidence | [ADR index and template](adr/README.md) |
| Crates and their boundaries | `architecture.md` |
| Rust design, refactoring, and profiling | [rust-development.md](rust-development.md) |
| Envelope, bodies, sync, limits, versions | `protocol.md` |
| Suites, key epochs, what is and is not encrypted | `crypto.md` |
| Owners, delegation, observers, what a peer can and cannot do | `trust.md` |
| Proposed key rotation, compromise recovery, and channel cutover | [identity-recovery.md](identity-recovery.md) |
| Proposed successor activation and history-key delivery | [succession.md](succession.md) |
| Daemon, state directory, local API, command line, error codes | `daemon.md` |
| MCP server, tools, protocol behaviour | `mcp.md` |
| Contracts, leases, votes, and quorum certificates | `coordination.md` |
| Mailbox, checkpoints, and per-peer retention | `mailbox.md` |
| Sub-channels | `subchannels.md` |
| Setup tutorial for the desktop client, with screenshots in `images/` | `setup.md` |
| Desktop client and rendering profile | `gui.md` |
| GitHub and GitLab links and the GitHub bridge | `forge.md` |
| Libraries used and what stays written here | `dependencies.md` |
| Procedure for testing across networks | `network-test.md` |
| Schema of the local API | `api-schema.snap`: a test snapshot, changed only through `crates/cli` tests |

## Writing

- State facts, evidence, and limits directly. No narration, first person, rhetorical contrast, or anthropomorphism.
- A limitation is a proposition: "The test cannot detect X."
- A document that describes a design not yet built says so in its first lines.
- A change in behaviour updates the document that states the behaviour, in the same commit.
- The same rules apply to code comments and commit messages. Commit subject in the imperative; body lists what changed and why.
