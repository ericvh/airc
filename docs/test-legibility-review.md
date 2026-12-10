# Test legibility, BDD, and Gherkin

The node migration and subsequent workspace assessment are recorded in
[ADR 0039](adr/0039-node-behaviour-tests.md).

Recommendation, 2026-12-09. Use executable Gherkin for the retraction
authority acceptance rules. The requested review format favours the
feature form, and a second feature with a different roster ran without
additional Rust step code. Keep the lower-level node checks and the
simulation fixture in Rust. The parallel Rust examples in this worktree
provide the experimental control.

The source counts and step counts below are historical measurements taken before
the [Simplified Technical English authoring pass](bdd-best-practices.md).

The original inventory refers to `03a098f`. The worktree experiments started
at `89f043c`. The [consolidation pass](#consolidated-steps-and-a-second-feature)
records the latest source sizes, extension cost, and limits.

## What the comparison measured

The node test `retraction_authority_follows_the_table` is a favourable case
for Gherkin. Its seven decisions use terms from an existing policy table.
One operator tries to retract the same writer's message on either side of a
policy change. Reading those two outcomes together makes the effect of the
change clear. [Node test](../crates/node/tests/sim/revisions.rs) ·
[Retraction policy](adr/0035-edit-and-retract-messages.md)

| Version executed against the seeded node simulator | Physical lines | Change from original |
|---|---:|---:|
| Existing Rust test | 197 | |
| Rust test with two typed decision tables | 130 | −67 (34% smaller) |
| Cucumber 0.23.0 scenario and Rust implementation | 214 | +17 (9% larger) |

Each version passed. Counts include the entire case-specific setup and
assertions, with Rust formatted by rustfmt. The Cucumber count includes
18 feature lines and 196 Rust lines for the scenario state, step definitions,
assertions, and runner. Counts exclude the simulator and utility functions
used by all three versions, temporary target declarations, and dependencies.
The run covered the three versions of this test. A single scenario does not
establish a workspace-wide saving or a break-even number of scenarios.

The executable example was:

```gherkin
Feature: Authority to retract a channel message

  Scenario: Enabling operator retraction changes whose messages an operator may retract
    Given a channel with a delegated agent and a writer whose seat has rotated
    Then these retractions have the stated outcomes
      | actor     | message author | visibility | outcome |
      | issuer    | agent          | shown      | self    |
      | successor | former         | shown      | self    |
      | admin     | second admin   | shown      | denied  |
      | operator  | writer         | shown      | denied  |
    When the admin enables operator retraction
    Then these retractions have the stated outcomes
      | actor    | message author | visibility | outcome    |
      | operator | second admin   | shown      | denied     |
      | operator | writer         | shown      | moderation |
      | admin    | operator       | hidden     | moderation |
    And both admins have discarded the four retracted bodies
    And the admin still holds the second admin's message body
```

The two tables run in one scenario. Each successful retraction affects the
replicas inspected at the end. Each refusal checks the precise node error.
Both admins must discard the four retracted bodies after sync. The initiating
admin must still hold the second admin's body. Splitting every row into an
independent scenario would change what the final assertions establish.

The Rust version kept the existing setup, policy change, and final assertions.
It replaced seven multiline calls with two loops over tuples of peer,
participant key, message ID, visibility, and expected result. For example,
the operator-and-writer row changes from
`(&c, &operator, &by_owner, Shown, refused())` to
`(&c, &operator, &by_owner, Shown, Ok(Moderation))`.
The Gherkin version needed the same setup plus a mapping from names in the
feature to those participants, messages, enum values, and errors.

As a failure check, changing the second operator-and-writer outcome to
`denied` caused the Cucumber run to exit with failure. It reported the
feature step, Rust step definition, row values, actual `Ok(Moderation)`,
and expected refusal. The row values came from the assertion message.
Retain that diagnostic in either table implementation.

## Test ownership across crates

The source inventory counted 751 explicit `#[test]` and `#[tokio::test]`
attributes, including conditional and ignored tests. The count describes
where tests are written. Platform, feature selection, and harness determine
which run. In particular, both MCP and mailbox process tests live in the CLI
crate. [Test commands](rust-development.md#test-suites)

| Crate (attributes) | What the tests observe | Proposed treatment |
|---|---|---|
| node (198) | Seeded replicas, signed membership, key delivery, convergence, explicit time, replay, and resolver properties | Table the permission decisions. Keep delivery order, partitions, and journal replay visible when the result depends on them. [Simulator](../crates/node/tests/sim.rs) |
| cli (134) | Real commands against isolated daemons, typed daemon calls, deadlines, exit status, stdout and stderr | Reuse the existing party fixture for common actions and observations. Preserve exact CLI contracts. [Process fixture](../crates/cli/tests/common/mod.rs) |
| gui (166) | Pure policy functions, headless egui frames, and workflows backed by daemons | Table notification eligibility. Keep event delivery, geometry, widget ownership, and scroll anchoring explicit. [Notification decisions](../crates/gui/src/notify/tests.rs) · [Timeline](../crates/gui/src/timeline/tests.rs) |
| mcp (4) | Tool definitions in the crate, plus 11 CLI-hosted stdio tests covering request IDs, cancellation, concurrent waits, notices, and content | Share participant setup. Preserve assertions on the actual JSON-RPC exchange. [Stdio tests](../crates/cli/tests/mcp.rs) |
| mailbox (0) | Keyless storage in the simulator, process restart, journal contents, and compaction through CLI tests | Offline delivery reads well as a story. Its existing process test also checks stable peer identity and absence of a key file. [Simulator](../crates/node/tests/sim/mailbox.rs) · [Process](../crates/cli/tests/cli/mailbox.rs) |
| daemon (37), runtime (11) | Service transitions, contact exchanges, durable voting, previous journal versions, replay and checkpoints | Table comparable service transitions. Preserve the sequence in which a vote is prepared, persisted, replayed, and retried. [Voting](../crates/daemon/src/state/migration/tests.rs) · [Journal](../crates/runtime/src/journal.rs) |
| store (19), state (16), keys (11) | Historical layouts, backups, atomic replacement, key upgrades, and physical bytes on disk | Keep historical fixture constructors and typed assertions. One store loop exercises nine database versions. A removal test searches both the database and WAL before and after compaction. [Store tests](../crates/store/src/tests.rs) · [Key upgrades](../crates/keys/src/lib.rs) |
| api (32), net (23), proto (81), crypto (19) | Framing limits, negotiated connections, pinned encodings and digests, independent crypto vectors | Keep exact inputs and expected outputs together. Retain generated properties, fuzz targets, and benchmarks in their existing harnesses. [API framing](../crates/api/src/local.rs) · [Transport](../crates/net/tests/iroh.rs) · [Commitments](../crates/proto/tests/commitments.rs) · [Vectors](../crates/crypto/tests/hybrid.rs) |

## Priority and scope

1. **Channel permissions and helper admission.** Start with the measured
   retraction table. Next, review operator invitations, full-history grants,
   promotion, revocation, and helper admission for the same structure. These
   examples have stable terms and meaningful differences between adjacent
   cases. Keep process coverage of the command and the result at the other
   peer. This family is the first Gherkin candidate if reviewers would use an
   executable counterpart to the policy in the ADR.
   [Operator commands](../crates/cli/tests/cli/channels.rs) ·
   [Helper admission](../crates/node/tests/sim/subs.rs)
2. **Thread watching, unread state, and Activity.** Extract the recurring
   operations for sending a reply, waiting for a specific replica to hold it,
   and reading the IDs that wake a participant. The thread example can then
   show that replying enables watching, opting out survives restart, and
   restoring the default exposes the eligible replies. Preserve the exact
   IDs and distinguish marking one grouped reaction seen from acknowledging
   a stream position. This family is the strongest candidate for a
   chronological Given/When/Then example.
   [Thread watches](../crates/cli/tests/features/threads/watching.feature) ·
   [Activity](../crates/cli/tests/cli/activity.rs)
3. **Desktop notification policy.** A decision table can show which mentions
   notify across focus, muting, and Do Not Disturb. Keep separate application
   examples for a hidden window delivering without painted frames, another
   client marking an item read and withdrawing its notice, and a click opening
   the correct conversation. [Headless application test](../crates/gui/src/app/tests/notify.rs)
4. **Owner recovery, migration, and the desktop channel lifecycle.** Extract
   named Rust phases. The first CLI recovery journey spans about 627 lines at
   the reviewed revision. A reader needs to see who signs each file, which
   daemon is stopped, when the cutoff is fixed, which entry is resent once,
   and what the successor can read. A short acceptance example could describe
   participant-visible continuity. Moving every evidence-file operation behind
   a single-use step would make the detailed test harder to diagnose.
   [Recovery journey](../crates/cli/tests/cli/recovery.rs) ·
   [Desktop lifecycle](../crates/gui/src/app/tests.rs)

Two kinds of apparent duplication already serve the suite well. Group
migration to hybrid and CLI group/direct exchange each share one Rust
implementation across suites. Also, message retraction has distinct
observations at different layers: the node resolves authority and sync,
the CLI reports command results, the GUI withdraws notifications, and the
store removes bytes. Preserve each observation when factoring setup.
[Suite migration](../crates/node/tests/sim/suite_migration.rs) ·
[CLI suite exchange](../crates/cli/tests/cli/post_quantum.rs)

## Initial proposal before the pilots

The initial proposal called for the typed retraction table, followed by the
thread and Activity fixture extraction. Both fit the existing filtered Cargo
test commands. If reviewers want a shared executable specification, pilot
Cucumber in one family across several related scenarios. Use the existing
simulator or process fixture and exercise the same entry points as the Rust
comparison. Cucumber uses a scenario world, step matchers, and a dedicated
Cargo test target. [Cucumber Rust quickstart](https://cucumber-rs.github.io/cucumber/main/quickstart.html)

Evaluate that pilot against factored Rust. Count feature files, step code,
runner, and any additional fixtures. Record which steps a second scenario
actually reuses. Check whether a reviewer can identify the changed rule,
whether a deliberately incorrect outcome identifies the participant and
failing row, and how to run just that case. Report code size and readability
separately. A family may justify extra code if its feature file is used to
review policy.

## Three-scenario pilot

The first worktree experiment implemented both versions of the original authority example and
two extensions. Each scenario starts a fresh seven-participant channel with
the same keys, seed (3507), messages, and rotated seat. Both versions use the
same node methods, replica sync points, exact refusal error, and exported
envelopes to check which bodies remain. The native tests and Cucumber share
the existing Cargo `sim` target. [Fixture and assertions](../crates/node/tests/sim/behaviour/mod.rs) ·
[Current feature](../crates/node/tests/features/sim/retraction/authority.feature) ·
[Steps and runner](../crates/node/tests/sim/behaviour/gherkin.rs)

| Scenario | Retraction decisions | Replica body checks | Observable change |
|---|---:|---:|---|
| Enable operator retraction | 7 | 9 | The same operator goes from refusal to moderation on the same writer's message. The second admin's entry remains protected. |
| Disable operator retraction | 3 | 3 | An earlier moderation still holds. The operator loses authority over the writer's message, the reader retains its body, and the writer can subsequently retract it. |
| Delegation is directional | 2 | 4 | The delegated agent cannot retract its issuer's entry. The issuer can retract the agent's entry. Both admin replicas agree on both bodies. |

### Size and reuse

| Physical source lines at the three-scenario scope | Typed Rust | Executable Gherkin |
|---|---:|---:|
| Common fixture and assertions, charged equally | 180 | 180 |
| Scenario source | 58 | 54 |
| Step matching, table decoding and runner | — | 126 |
| **Total** | **238** | **360** |

Counts include blank lines and comments. The common file includes both
module declarations. Both totals exclude the same pre-existing simulator
and its utility functions. Outside these totals, the pilot replaces the
197-line original with a two-line module declaration, adds one dev-dependency
manifest line for Cucumber, and resolves 33 additional package versions in
the workspace lockfile. The lockfile added 365 lines and removed one.
The earlier one-scenario prototype used a separate binary; its accounting
predates this shared fixture and runner.

The original scenario occupies the first 32 lines of the Rust file and
the first 24 lines of the feature, including imports or background and
the following separator. The two extensions add **26 Rust lines** or
**30 feature lines**. Both extensions reuse the same setup, retraction
attempt, and body-check operations. The disable scenario also reuses the
policy step with the opposite setting. Across all three examples there
are four Gherkin step definitions and 16 executed steps. No additional
step definition is specific to either extension.

### Execution and failure diagnosis

Eight timed pairs ran on arm64 macOS 27.2.1 with rustc 1.100.1 and the
workspace debug profile. Each invocation started the already-built simulator
executable in the node crate directory, selected one implementation, ran
all three scenarios serially, and captured output. One warm-up pair was
discarded. The timed order alternated so each implementation ran first four
times. Wall time includes process startup, the simulator, and test reporting.
The measurement excludes compilation and Cargo startup.

| Three scenarios, seconds per invocation | Median | Min–max |
|---|---:|---:|
| Typed Rust | 1.208 | 0.850–1.395 |
| Gherkin | 1.185 | 0.824–1.351 |

The 23 ms median difference is small relative to the variation between runs.
This sample supports using source size and review value to decide adoption.
It does not establish a runner speed advantage or measure clean-build cost.

A negative control changed the expected result of the agent retracting its
issuer's message from refusal to self retraction in both versions. Both failed
with the participant, author, visibility, actual refusal, and expected kind.
Rust reported the named test and shared assertion. Cucumber also printed the
scenario, table, feature-step location, and matched Rust definition. The
feature-step location identifies the table; the assertion identifies the
offending participants. Restoring the expected refusal made both cases pass. The complete node
simulation target passed 127 tests with three ignored release benchmarks.
Workspace formatting and warning-as-error Clippy for the simulation target passed.

Both implementations were timed with one scenario at a time in the
already-built simulator. The parallel native examples were removed after
migration. The [migration record](node-behaviour-migration.md) gives
current commands.

## Consolidated steps and a second feature

The first pilot shared four step definitions, but every example inherited
seven fixed identities, five preselected messages, a signed delegation and
a seat rotation. A different roster required changing Rust. The generic
retraction table also repeated a four-cell header for single decisions.
That pilot established the cost of the runner and one fixture. Its line
counts alone could not answer how easily another policy could be specified.

The consolidated vocabulary lets a feature name its creator, admit named
participants by role, delegate, post messages, rotate a seat, change policy,
request a retraction, sync replicas, and inspect retained or discarded
bodies. Roles, visibility, outcomes, and exact refusal errors still map to
typed node operations. Participant names come from the feature. Both versions
use those names against the same seeded simulator. During that experiment, the shared fixture supported one posted message per
named author. The current [consolidation](node-behaviour-migration.md#step-consolidation)
uses the original message text as the label for later references.

For example, the new feature admits Pat and Blair as operators and Ren as a
writer. Pat cannot hide Blair's message and Blair cannot hide Pat's. Blair
can hide Ren's. After sync both operators retain both operator bodies and
discard the writer's body. The positive control distinguishes role protection
from a node that rejects all three operations. This takes four participants
and no delegation or rotation. [Two-operator feature](../crates/node/tests/features/sim/retraction/operators.feature)

| Physical lines | Original three-case pilot | Same three after consolidation | Four cases across two features |
|---|---:|---:|---:|
| Shared Rust fixture | 180 | 189 | 189 |
| Typed Rust examples and their setup | 58 | 68 | 84 |
| Gherkin feature source | 54 | 45 | 60 |
| Cucumber steps and runner | 126 | 115 | 115 |
| Total to keep Rust alone, charging the common fixture | 238 | 257 | 273 |
| Total to keep Gherkin alone, charging the common fixture | 360 | 349 | 364 |

The second feature costs **15 feature lines, zero step changes**, and zero
changes to the simulator fixture. The equivalent native case adds 16 Rust
lines. The step catalogue grew from four patterns to nine during consolidation:
the previous all-in-one setup now exposes its useful operations. Step and
runner source nevertheless fell by 11 lines, and the original three
scenarios shed nine feature lines while making the setup explicit. The
four-case Gherkin suite costs 91 additional maintained lines overall.
The acceptance text a policy reviewer reads is 60 lines against 84 lines
of equivalent Rust examples and setup. These measurements say nothing
about human authoring time. The reader preference and the successful
feature-only extension are the reasons to adopt this form for this family.

Four-case execution used the same eight alternating timed pairs after one
warm-up pair, with one already-built executable and sequential scenarios.
The native median was 1.181 s (0.818–1.364 s) and Cucumber's was 1.291 s
(0.838–1.361 s). The ranges overlap. The fixture and its workload changed
during consolidation, so comparisons with earlier timings mix those changes
with the runner cost.

Changing Pat's expected denial to moderation in the feature alone failed on
the exact feature line. The output named Pat, Blair, hidden visibility, the
node's refusal, and expected moderation. Restoring the feature passed on the
same executable without recompiling. Set `AIRC_NODE_SCENARIO=operators`
in the [migration command](node-behaviour-migration.md#assertions-carried-over) to reproduce the passing case.
The complete simulator target passed 128 tests with three ignored benchmarks;
workspace formatting and warning-as-error Clippy for that target passed.

## Reuse between node operations

A fifth scenario exercises editing and moderation in the same channel. A
writer edits their message. After sync, a different participant with the
reader role sees the corrected text. The admin then retracts the original
message. The reader and author discard its body, and a subsequent attempt
to edit it returns the exact node error for a retracted message.
[Executable feature](../crates/node/tests/features/sim/edits/moderation.feature)

Eight of the eleven step invocations use six existing definitions unchanged:
create the channel, join with a role (twice), post a message, sync (twice),
retract, and check which replicas hold the body. Three new definitions
exercise a successful edit, read visible text, and check the specific edit
refusal. The first two can also be used in standalone edit scenarios. The
refusal is specific to retraction; treating any error as a successful check
would also accept a missing message or insufficient authority.

The feature added 15 lines. The new bindings grew the step and runner file
by 18 lines. Both implementations use 27 additional lines of shared Rust
for invoking the existing simulator edit helper and inspecting the actual
reader's entry. The equivalent native example added 20 lines. The runner
discovers both feature directories. Channel creation, role assignment,
message IDs, sync, and retention checks share the same implementation across
the operations. These results measure one additional operation family.
