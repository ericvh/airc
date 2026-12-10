# Crate-local behaviour test migration

The proposals below extend the crate-level approach in
[ADR 0039](adr/0039-node-behaviour-tests.md). Their Gherkin migrations are
not yet built. Each applies the [decision rule](#decision-rule) to every
test in its crate. The
[workspace assessment](workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained these suites in Rust because exact bytes, on-disk contents,
fixture versions, and staged replay were their observations. Under the
decision rule those observations are expressible as steps and are not
reasons to retain Rust; the proposals replace those dispositions.
[ADR 0040](adr/0040-integration-behaviour-tests.md) owns the integration
study. Its desktop migration follows the notification families of ADR 0046.
Its MCP migration has no crate-local prerequisite.

| Decision | First family |
|---|---|
| [0041 Store](adr/0041-store-behaviour-tests.md) | Compaction waits for a reader and the checkpoint survives retry |
| [0042 Keys](adr/0042-keys-behaviour-tests.md) | A failed credential write leaves the keys in place and retry preserves the identity |
| [0043 Daemon](adr/0043-daemon-behaviour-tests.md) | An offline migration vote survives journal reopen and compaction |
| [0044 State](adr/0044-state-behaviour-tests.md) | An interrupted upgrade retries with the original backup |
| [0045 Runtime](adr/0045-runtime-behaviour-tests.md) | Datagrams wait at the send limit and start in order |
| [0046 Desktop](adr/0046-gui-behaviour-tests.md) | Notification eligibility depends on the event and mute scope |
| [0048 MCP](adr/0048-mcp-behaviour-tests.md) | The server follows the protocol over stdio |
| [0049 Mailbox](adr/0049-mailbox-behaviour-tests.md) | Members offline in turn exchange entries across a mailbox restart |
| [0050 Command line](adr/0050-cli-behaviour-tests.md) | Channel membership through `airc` commands |
| [0051 Local API](adr/0051-api-behaviour-tests.md) | Invitation tokens keep their encoding and parse back |
| [0052 Network](adr/0052-net-behaviour-tests.md) | Datagrams travel through a relay or directly |
| [0053 Protocol and cryptography](adr/0053-proto-and-crypto-behaviour-tests.md) | An envelope signs and opens on every suite |

## Decision rule

Executable Gherkin is the default form for a test at a crate boundary.
It gives four results that the Node migration demonstrated:

- A reviewer can read and judge the rule without the Rust code.
- An agent can load the rule as short text instead of its implementation.
- Missing cases are visible as absent rows or absent scenarios.
- A new variant is a new row or scenario, without new Rust code.

A test stays in Rust only for one of the reasons below. The crate's ADR
names the reason and the code construct for each retained test.

| Reason | Applies when |
|---|---|
| Generated cases | The test uses generated inputs, a property framework, or cases computed in a loop. A fixed list of cases is an Examples table and does not apply. |
| Non-linear control | The test branches on intermediate results, coordinates threads or tasks through interleavings, or repeats until a condition, and a step would hide that control. |
| No reader and no variants | The test checks an internal calculation with no action a caller performs, a scenario would restate the Rust, and no Examples table would add cases. |
| Measurement | The test is a benchmark or a performance budget over many iterations. |
| Extreme size | The feature text and new bindings would be about ten times the Rust. |

These are not reasons by themselves: exact bytes, on-disk contents,
historical fixtures or SQL setup, exact error variants, permissions, a
single timing bound, crate-internal access, and platform guards. A step
can establish a fixture, compare bytes, or read a file. Bindings can run
in the crate's own test module. Tags select platform-guarded scenarios.

Source size and execution time are recorded to detect an extreme ratio.
They do not otherwise decide a migration.

A step's text states what its binding checks. A binding that checks
less than its text states is a defect. Review each binding against its
step text when it lands, and keep bindings to one operation or one
observation.

## Migration procedure

1. Inventory every test in the crate. Classify each as a scenario, a
   split, or a retained Rust test with its reason from the decision rule.
   A split moves the journey into a scenario and keeps one Rust check
   whose reason applies.
2. Use an existing fixture and expose the first family's rule in short,
   [Simplified Technical English scenarios](bdd-best-practices.md).
   Group repeated conditions in backgrounds and independent examples in
   outlines. Use tables for comparable inputs and exact observations.
3. Map each original assertion to a scenario observation or a retained
   check. Preserve identities, order, errors, retries, fixture cleanup,
   platform guards, and any real file, socket, or input under test.
4. Run a selected scenario and the full owning target through Cargo.
   Change an expected value and verify that the output identifies its
   feature line and the actual result. Restore it and rerun. Undefined
   steps and empty selections must fail.
5. Add a second case that uses only existing steps. A second case that
   needs a new binding shows a gap in the vocabulary; record it.
6. Record the first family under [Migration records](#migration-records):
   the classification, the second case, the failure output, feature and
   binding line counts, and the target's run time before and after.
7. Repeat steps 2–5 for each later family. Remove a duplicate native
   test after checking its assertion map.

The proposals can land independently. Each crate owns its fixtures,
steps, and assertions. A crate can use its normal dependencies inside
the fixture when it exercises its own interface.

The existing [retraction authority](../crates/node/tests/features/sim/retraction/authority.feature)
and [quorum renewal](../crates/node/tests/features/sim/coordination/quorum-lease.feature)
features show rule backgrounds, exact outcomes, and independent outline
rows. The [attachment resend](../crates/node/tests/features/sim/recovery/resend.feature)
and [CLI restart](../crates/cli/tests/features/threads/watching.feature)
features show observations before and after retry or restart.

## Test location and dependencies

Store features in `crates/<crate>/tests/features/<subject>/`. Place the
bindings and runner in an integration target when the public interface
is sufficient. Place them in the crate's own test module when the rule
needs crate-internal access, and point the runner at the same feature
directory. Each ADR names which applies.

Each crate that runs features takes `airc-testing` as a development
dependency, under the name `cucumber`, and no direct `cucumber` or
executor dependency. [ADR 0047](adr/0047-shared-behaviour-test-crate.md)
states the mechanism. An integration target that needs the crate's own
`test-utils` fixtures takes the crate as a development dependency with
that feature, as `airc-node` does.

The scenario state must implement `Debug`. Cucumber can print it for a
failed step. A crate whose fixtures hold secrets implements `Debug` by
hand and leaves the secrets out.

## Common test helpers

`airc-testing` holds the runner contract (`Features`), the blocking and
Tokio entry points, and the step-argument parsing that more than one
test target uses (`arguments::names`, `arguments::quoted`,
`arguments::rows`). The
Node and CLI runners use it. Step definitions, scenario state, fixtures,
boundary observations, and domain assertions stay in their owning
crates. A helper moves into `airc-testing` once a second test target
needs it.
[ADR 0047](adr/0047-shared-behaviour-test-crate.md) ·
[Crate rules](../crates/testing/AGENTS.md) ·
[Node runner: `scenarios`](../crates/node/tests/sim/behaviour/gherkin.rs) ·
[CLI runner: `scenarios`](../crates/cli/tests/cli/thread_watch/gherkin.rs)

## Migration records

No migration has started. Each crate adds a subsection here with the
records from step 6.

## Native baselines

The baselines below use the existing Rust tests at `2063a5d`, with
default crate features on macOS. These counts establish the reference
suite before migration.

| Crate | Passed | Ignored |
|---|---:|---:|
| `airc-store` | 18 | 0 |
| `airc-keys` | 11 | 0 |
| `airc-daemon` | 55 | 4 |
| `airc-state` | 16 | 0 |
| `airc-runtime` | 10 | 2 |
| `airc-gui` | 167 | 3 |

`airc-store` has 19 tests; `a_backup_uses_the_exact_unix_path` runs
only on Linux.

The concurrent run failed
`connected_button_switches_local_daemons_and_keeps_their_drafts_separate`.
The complete GUI baseline passed on a serial rerun. The test shell used
a soft file descriptor limit of 4096 for the daemon fixtures. Whether
the failure is a flaky test or a resource limit is not established.
ADR 0046 requires it to be resolved before its migration uses this baseline.
[Daemon window tests](../crates/gui/src/app/tests/daemon_window.rs)
