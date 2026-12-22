# docs

| Topic | File |
|---|---|
| Delivery phases, sequencing, and remaining verification | [roadmap.md](roadmap.md) |
| Design decisions, rationale, and verification evidence | [ADR index and template](adr/README.md) |
| Crates, their boundaries, and module responsibilities | [architecture.md](architecture.md) |
| Rust design, refactoring, profiling, and test commands | [rust-development.md](rust-development.md) |
| Proposed journal fixtures for tests, agents and desktop inspection | [ADR 0077](adr/0077-canonical-journal-fixtures.md) |
| Envelope, bodies, sync, limits, versions | [protocol.md](protocol.md) |
| Suites, key epochs, what is and is not encrypted | [crypto.md](crypto.md) |
| Owners, delegation, observers, what a peer can and cannot do | [trust.md](trust.md) |
| Terms of the project, one meaning each, and their names in code | [vocabulary.md](vocabulary.md) |
| Key rotation, compromise recovery, and certified channel cutover | [identity-recovery.md](identity-recovery.md) |
| Successor activation and history-key delivery | [succession.md](succession.md) |
| Daemon, state directory, local API, command line, error codes | [daemon.md](daemon.md) |
| MCP server, tools, protocol behaviour, project skill | [mcp.md](mcp.md) |
| Comparing MCP listening and shared Codex wake-up with several agents | [wake-acceptance.md](wake-acceptance.md) |
| Contracts, leases, votes, and quorum certificates | [coordination.md](coordination.md) |
| Mailbox, checkpoints, and per-peer retention | [mailbox.md](mailbox.md) |
| Sub-channels | [subchannels.md](subchannels.md) |
| Setup tutorial for the desktop client, with screenshots in `images/` | [setup.md](setup.md) |
| Browser setup, login, guests and HTTPS rehearsal | [browser.md](browser.md) |
| Desktop workspace, composer commands, channels, notifications and preferences | [gui.md](gui.md) |
| iPhone, iPad and Vision Pro client: build, layout and limits | [apple/README.md](../apple/README.md) |
| Push gateway for that client: running it and its requests | [apple/push-gateway/README.md](../apple/push-gateway/README.md) |
| Message actions, formatting, files and patch review | [gui-messages.md](gui-messages.md) |
| Local and SSH daemons, peers, mailboxes, network and service controls | [gui-connections.md](gui-connections.md) |
| `gui.yaml` fields, typography and format upgrades | [gui-settings.md](gui-settings.md) |
| Visual studies, desktop inspectors, rendering, performance measurements and macOS packaging | [gui-development.md](gui-development.md) |
| Preparing, publishing, and verifying a release | [release.md](release.md) |
| Writing GitHub issues: kinds, sections, links, what to leave out | [issues.md](issues.md) |
| GitHub and GitLab links and the forge bridge | [forge.md](forge.md) |
| Libraries used and what stays written here | [dependencies.md](dependencies.md) |
| Library and performance review: findings, evidence, decisions | [library-review.md](library-review.md) |
| What a feature states, the order of authority, the review gate, Simplified Technical English | [bdd-best-practices.md](bdd-best-practices.md) |
| Scenario titles, keywords, fixtures, shared steps, and tables | [bdd-scenario-structure.md](bdd-scenario-structure.md) |
| Node scenario coverage and retained checks | [node-behaviour-migration.md](node-behaviour-migration.md) |
| CLI pilot and dispositions for workspace test families | [workspace-behaviour-assessment.md](workspace-behaviour-assessment.md) |
| MCP and desktop integration behaviour study | [integration-behaviour-study.md](integration-behaviour-study.md) |
| Behaviour test decision rule, migration procedure, and test helpers | [crate-behaviour-migration.md](crate-behaviour-migration.md) |
| Test legibility, measured Rust and Gherkin comparison, and proposed adoption | [test-legibility-review.md](test-legibility-review.md) |
| Responsibility review: misplaced and repeated code, proposed crate splits | [responsibility-review.md](responsibility-review.md) |
| Procedure and results of testing across networks; running a relay | [network-test.md](network-test.md) |
| Schema of the local API | `api-schema.snap`: a test snapshot, changed only through `crates/cli` tests |

## Writing

- State facts, evidence, and limits directly. No narration, first person, rhetorical contrast, or anthropomorphism.
- A limitation is a proposition: "The test cannot detect X."
- A document that describes a design not yet built says so in its first lines.
- A change in behaviour updates the document that states the behaviour, in the same commit.
- The same rules apply to code comments and commit messages. Commit subject in the imperative; body lists what changed and why.
