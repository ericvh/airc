# Workspace behaviour test assessment

Follow-up to [ADR 0039](adr/0039-node-behaviour-tests.md). The CLI
thread-watch pilot runs commands through real daemon processes. The
dispositions below follow the boundary each family exercises, including
suites hosted in a different crate.

## CLI thread watching

The restart scenario replaces the participant-facing part of the original
thread-watch test. It names who posts each message, who receives it, whose
wait returns its ID, and whose daemon restarts. The process fixture uses
the local API to create the channel and admit its writer. All sends, history
and thread reads, waits, watch changes, and stop requests use the built
`airc` executable. Every successful command checks exit status 0, the JSON
success flag, one JSON line on stdout, and empty stderr. The watch result
checks the exact root ID, the effective watch, and the optional choice.
The native validation test checks `invalid_argument` and exit status 1
when a channel ID is supplied as the message ID.
[Feature](../crates/cli/tests/features/threads/watching.feature) ·
[Fixture and commands](../crates/cli/tests/cli/thread_watch.rs) ·
[Validation](../crates/cli/tests/cli/conversations.rs)

The second scenario explicitly starts a watch before Bob replies. It adds
9 feature lines and reuses the fixture and all step definitions. The
shared choice binding handles start, stop, and default. The experiment
counted physical source lines, including blanks, in the two matched
implementations before removal of the duplicate Rust examples.

| Source | Native | Gherkin |
|---|---:|---:|
| Shared channel fixture and module wiring | 110 | 110 |
| Case and case setup source | 43 | 39 |
| Bindings and scenario state | 0 | 93 |
| Runner | 0 | 26 |
| Total | 153 | 268 |

The common `Party` and subprocess helpers predate the experiment and
serve both variants. The Gherkin total includes 115 additional lines.
Eight alternating pairs after one warm-up used the same built binaries,
two cases, and sequential execution on macOS. Native Rust took a median
of 2.508 s (1.187–3.795 s). Gherkin took 2.553 s (1.226–3.882 s).
The ranges overlap. Compilation and authoring time were outside the
measurement.

A temporary expectation of an empty wait for Bob failed at the feature
line. The failure included Bob, the expected result, and the exact ID
returned for his reply. An undefined step failed at the same line.
Each tag selected one passing scenario. An unknown tag failed the run.

Adopt the split for this family. The scenario records a process restart
and its user-visible result in one sequence. The second case extends that
sequence vocabulary without adding a binding. Retain exit-code and error
cases in native process tests. The measured scope supports this family
and provides a baseline for assessing other process tests.

```sh
cargo test --locked -p airc-cli --test cli thread_watch
AIRC_CLI_SCENARIO=watch_restart cargo test --locked -p airc-cli --test cli cases::thread_watch::gherkin::scenarios -- --exact
AIRC_CLI_SCENARIO=watch_explicitly cargo test --locked -p airc-cli --test cli cases::thread_watch::gherkin::scenarios -- --exact
```

## Dispositions by crate and integration family

| Crate or boundary | Disposition and basis |
|---|---|
| Node simulator, signed recovery fixtures, and iroh relay | Split participant-visible rules into features and preserve signed bytes, arrival order, replay, permutations, and performance in their owning Node targets. [Node inventory](node-behaviour-migration.md) |
| CLI conversation process tests | Split thread watching as measured above. Retain native Activity, history/search, read markers, contents, revisions, forwarding, attachments and names tests. Their assertions cover pagination, cursor positions, ordering, IDs and structured output across commands. [CLI cases](../crates/cli/tests/cli) |
| CLI membership and coordination process tests | Retain channel, profile and identity commands, helper connection admission, peer authentication, coordination, quorum, rotation and recovery. The process cases bind tokens, keys, votes and error codes across calls. Node features cover the adjacent participant rules. [Membership](../crates/cli/tests/cli/channels.rs) · [Recovery](../crates/cli/tests/cli/recovery.rs) |
| CLI command contracts and local services | Retain argument parsing, output and escaping properties, batch, runtime, discovery, programs, update and version handling, settings, skills, and launchd tests. These observe exact streams, statuses, process or file state, old clients, and platform operations. API and tool schemas remain snapshots. [CLI targets](../crates/cli/tests) · [Output properties](../crates/cli/src/output.rs) |
| MCP crate and CLI-hosted stdio | Retain tool-to-request mapping and schema and annotation checks. Retain the actual stdio task exchange, requests that share a connection, cancellation, concurrent waits, provenance and errors. Each response is correlated by JSON-RPC ID in the current harness. [Tool mapping](../crates/mcp/src/lib.rs) · [Stdio](../crates/cli/tests/mcp.rs) |
| Mailbox crate and CLI-hosted mailbox process | Retain storage credentials, restart, retention and compaction checks. Node's offline delivery feature covers the participant view. The process tests also check key-file absence, the persisted endpoint, journal and compaction. [Mailbox tests](../crates/cli/tests/cli/mailbox.rs) · [Storage](../crates/mailbox/src/storage.rs) |
| GUI policy, headless frames, and daemon-backed journeys | Retain notification eligibility and formatting decisions in native tests. Retain recorded notification delivery, withdrawal and activation in headless frames. Timeline, keyboard focus, scrolling, geometry, and administration workflows need egui event and widget observations. [Eligibility](../crates/gui/src/notify/tests.rs) · [Headless notification delivery](../crates/gui/src/app/tests/notify.rs) · [Timeline](../crates/gui/src/timeline/tests.rs) |
| Daemon API, lifecycle, and service state | Retain direct owner and helper requests, connection authority, wait admission and cancellation, status and profile, signing hold, backup, owner contacts, migration votes, and helper process tests. Keep native tests at the local socket or state-machine boundary, including commit-before-response and persisted retry evidence. [Daemon integration targets](../crates/daemon/tests) · [Voting tests](../crates/daemon/src/state/migration/tests.rs) |
| Runtime journal and driver | Retain old-journal replay, checkpoint and crash-consistency cases, event scheduling and ship/retry timing, and benchmarks. They use exact records and staged replay. [Runtime](../crates/runtime/src) |
| Store, state, and keys | Retain historical versions, atomic replacement, path and settings parsing, storage migration, backup identity, key protection and byte retention checks. Fixture versions and on-disk contents are the observations. [Store tests](../crates/store/src/tests.rs) · [State](../crates/state/src) · [Keys](../crates/keys/src/lib.rs) |
| Local API | Retain encoding, release and discovery, SSH forwarding, presentation, bounded input and socket or pipe checks. Their cases pin exact types, forms, endpoints and limits. [API](../crates/api/src) |
| Network | Retain deterministic simulator, pacing, ingress and real iroh transport tests. Transport tests assert negotiated groups, actual addresses and datagrams. Keep the performance target and its measurements in Rust. [Network integration](../crates/net/tests) |
| Protocol and crypto | Retain wire and historical fixtures, exact digests and signatures, format validation, hybrid vectors, generated checks and microbenchmarks. Keep fuzz targets at the decoder boundary. [Protocol targets](../crates/proto/tests) · [Crypto targets](../crates/crypto/tests) · [Fuzz targets](../fuzz/AGENTS.md) |

Proposed ADRs 0040–0053 replace these dispositions, except the Node
row, which amended ADR 0039 covers. They make
executable Gherkin the default and retain a Rust test only for generated
cases, non-linear control, an internal calculation with no reader and
no variants, measurement, or an extreme size ratio. Exact bytes, on-disk
contents, historical fixtures, and staged replay, the basis of several
rows above, are not reasons under that rule. Each ADR classifies every
test in its crate:
[store](adr/0041-store-behaviour-tests.md),
[keys](adr/0042-keys-behaviour-tests.md),
[daemon](adr/0043-daemon-behaviour-tests.md),
[state](adr/0044-state-behaviour-tests.md),
[runtime](adr/0045-runtime-behaviour-tests.md),
[desktop](adr/0046-gui-behaviour-tests.md),
[MCP](adr/0048-mcp-behaviour-tests.md),
[mailbox](adr/0049-mailbox-behaviour-tests.md),
[command line](adr/0050-cli-behaviour-tests.md),
[local API](adr/0051-api-behaviour-tests.md),
[network](adr/0052-net-behaviour-tests.md),
[protocol and cryptography](adr/0053-proto-and-crypto-behaviour-tests.md),
and the first integration journeys ([ADR 0040](adr/0040-integration-behaviour-tests.md)).
The retained Node tests are classified again in the
[Node migration record](node-behaviour-migration.md).
[Decision rule](crate-behaviour-migration.md#decision-rule)
