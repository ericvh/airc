# ADR 0054: Show that each scenario can fail with mutation patches and generated mutants

## Status

Proposed on 2026-12-10. [`cargo xtask mutate`](../../crates/xtask/AGENTS.md)
runs patches kept in [Local API](../../crates/api/tests/mutations),
[Crypto](../../crates/crypto/tests/mutations),
[Keys](../../crates/keys/tests/mutations), [CLI](../../crates/cli/tests/mutations),
[Daemon](../../crates/daemon/tests/mutations),
[Mailbox](../../crates/mailbox/tests/mutations), [Node](../../crates/node/tests/mutations),
[Protocol](../../crates/proto/tests/mutations), [Runtime](../../crates/runtime/tests/mutations),
[State](../../crates/state/tests/mutations) and [Store](../../crates/store/tests/mutations).
The [measured runs](#verification) cover generated mutants in Store, Protocol
and Crypto. The [workflow](../../.github/workflows/mutations.yml) implements
the [trigger policy](#when-to-run). The first [push to master](https://github.com/hugoferreira/airc/actions/runs/48970328582)
passed all five package checks. All five also passed on a
[pull request](https://github.com/hugoferreira/airc/actions/runs/48971084031)
at `29885a7d`, with the generated job skipped as intended. The scheduled
generator still needs hosted verification.

## Context

A scenario that passes shows that the code meets the scenario. It does
not show that the scenario states its rule. The native erasure test of
the store passed with `secure_delete` off, because it searched for a
whole body and a partial overwrite hid the rest. A hard-link check never
ran, because the fixture's file mode caused an earlier refusal.
[Store migration record](../crate-behaviour-migration.md#store)

The [BDD guide](../bdd-best-practices.md#gate-for-each-scenario) requires
that a scenario fails when its behaviour is taken out of the code under
test. Until this decision each such check was a manual edit, a test run,
and a manual restore. The changes were listed in prose and could not be
run again.

Two sources of mutations exist. A person writes a change that breaks one
rule of a feature. A tool generates changes from the syntax of the code:
`cargo-mutants` replaces function bodies with default values and changes
operators. Much of the store's behaviour is in SQL text and SQLite
settings, which the tool does not change.

## Decision

Use both sources, each for what the other cannot do.

1. **Patches for rules.** A crate keeps one unified diff per removed
   behaviour in `tests/mutations/`, named for the behaviour. Each patch
   changes one behaviour of the code under test and nothing else.
   `cargo xtask mutate <package> <patch>...` applies each patch, runs the
   tests of the package, prints the failed steps, and restores the
   files. A patch under which no test fails is a failure of the run.
2. **Generated mutants for gaps.** `cargo mutants -p <package>` runs
   per crate, or per file for a large crate, when a crate's features are
   written or reviewed. A run is finished when each missed mutant has a
   category and one of four outcomes; the count alone is no result.
   The outcomes are a scenario that catches it, a limit in the
   migration record of the crate, a note that it is equivalent to the
   original, or a note that it changes the value of an arbitrary limit.
3. **A changed value of an arbitrary limit stays missed.** A scenario
   names a limit and its binding takes the value from the code, so no
   test repeats the literal, and a mutant that changes only the value
   passes. A scenario catches a mutant of a limit when the mutant
   changes a comparison at the boundary, or breaks a relation that the
   contract states between limits.
   [Limits](../bdd-best-practices.md#what-each-level-states)
4. **More than one job needs a target directory for each copy.** Use
   `-j 1`, or `CARGO_TARGET_DIR=target`.
5. **A patch for a missed mutant only when the tool cannot repeat it
   cheaply or the rule is in a feature.** The two store mutants that
   became scenarios also became patches, because each names a rule of
   the backup feature.
6. **The feature text does not change to fit a mutation.** A mutant that
   no scenario catches adds a case that the contract supports, or a
   limit. It does not add a constraint that the contract lacks.
   [Order of authority](../bdd-best-practices.md#order-of-authority)

`cargo-mutants` is an installed cargo subcommand and no dependency of
the workspace. `cargo xtask mutate` has no dependency. A patch that no
longer applies stops the run; the change that moved the code updates the
patch.

Alternatives. Patches alone cover only the changes that a person thinks
of: the tool found an upgrade of the current version that makes a copy,
which no patch and no reviewer had named as a mutation. Generated
mutants alone cannot reach `PRAGMA secure_delete`, an `ORDER BY`, or an
`ON CONFLICT` clause.

### When to run

On pull requests and pushes to master that touch crates, workspace
manifests, Cargo configuration or the workflow, check that **every**
rule patch still applies. Run affected patches automatically for
Store and Protocol, the two measured packages, plus Keys, Crypto and
Runtime. Keep full Node, Daemon, State and CLI runs available locally
while their larger suites are timed. Supersede earlier runs for the same
pull request. Keep each push to master independent because its comparison
starts at the previous pushed revision.

Use `cargo xtask mutate-changed airc-store BASE` with the Git revision
before the change. The command includes working tree and untracked
files. Select all of a package's patches for changes to its source,
build script, manifest, fixtures or tests. Select an edited patch individually.
A source file named by another package's patch selects that patch too.
Changes to the shared runner, xtask, root manifests, Cargo configuration
or workflow select all patches in each automatic package. First run
the package without a mutation. A failing baseline stops the run.
The selector does not infer indirect dependencies. Run the affected
package explicitly for such a change.

Generate mutants each Monday at 03:17 UTC and on manual dispatch.
Use one worker in each independent job. Split Protocol into three
shards on separate runners to limit elapsed time. Cover Store and the five
Protocol files in the measured runs. A weekly run separates these
longer searches from change checks. The workflow retains each
`mutants.out` directory for 21 days, including on failure. Review missed
mutants against the previous report and record the disposition of each
new miss using the four outcomes above. A timeout, an unbuildable
mutant and an arbitrary limit are separate outcomes. The workflow
does not suppress missed limits or treat them as caught. Expect a failed
weekly job while known limits survive. Check the retained report to
distinguish these cases from runner failures.

## Consequences

Each rule of the store features has a repeatable check that its scenario
can fail, and the output names the scenario. A scenario that fails under
a patch for another rule shows a title or a grouping to review.

A patch needs an update when its lines change. A run of
`cargo xtask mutate` costs one build and one test run per patch, about
three seconds each for the store. A run that a signal stops leaves the
patch applied.

`cargo-mutants` costs one build and one test run per mutant. `airc-proto`
has 1,397 mutants and `airc-node` more; a full run of those crates takes
hours, so runs are per file or on a diff. Review this decision if such
runs produce mostly equivalent mutants for a crate.

With more than one job, the copies that `cargo-mutants` builds must not
share a target directory. A Cargo configuration that sets one absolute
target directory made four jobs report five store mutants as missed that
one job catches.

Mutants of limit values stay in each report of a file that holds
limits: 51 for `limits.rs`. A reader of a report separates them from
new misses by their category.

Neither source shows that all behaviour is covered. A behaviour with no
patch and no generated mutant has no evidence.

## Verification

On 2026-12-12 all 169 patches applied after integration. From passing baselines in a
disposable macOS source copy, `cargo xtask mutate` reported the intended
scenario failures for ten additional rules.

| Package | Change detected by the scenarios |
|---|---|
| Crypto | Omit the suite from the peer fingerprint. |
| Keys | Reverse the directory sync condition for retiring the previous credential. |
| Protocol | Exclude the last valid edit millisecond, check only the presence of a retraction target, or omit the recipient from both sides of a wrap. |
| Runtime | Commit individual records, check only the first record for retention, forget expiry during a hold, accept a previous challenge, or leave delivery open for a late signed decline without a receipt. |

A single-worker `cargo mutants -p airc-crypto -f crates/crypto/src/fingerprint.rs`
run generated ten changes. Constant zero or one output bytes and empty
debug output were caught. Six replacements could not build because
`KeyFingerprint` and `CompactSecret` lack `Default`. Removing the drop
handler survived. The [Crypto migration record](../crate-behaviour-migration.md#crypto)
records that observation limit. No change timed out.

Recorded on 2026-12-10, on macOS:

- `cargo xtask mutate airc-store crates/store/tests/mutations/*.patch`:
  each of the fifteen patches fails at least one scenario, and the
  source files are byte-identical after the run. A patch that changes
  only a comment gives `NO TEST FAILED` and a failed exit.
- `cargo mutants -p airc-store -j 1`: 70 mutants, 55 caught, 7 that do
  not build, 8 missed. Two became scenarios and patches, one is
  equivalent, and five are limits in the
  [store migration record](../crate-behaviour-migration.md#store).

- `CARGO_TARGET_DIR=target cargo mutants -p airc-proto -j 4` on
  `src/limits.rs` and `src/body/validate.rs`: 248 mutants, 101 caught,
  1 that does not build, 146 missed (59 in `limits.rs`, 87 in
  `body/validate.rs`). The run used the tests of `airc-proto` only.
  The tests of `airc-node` also reach body validation and the limits,
  so the 146 are missed by the crate's own tests and are not shown to
  be missed by the workspace. Classified by the rule each one removes:
  52 change the value of one of 27 limit constants, and no test states
  a value; 7 are in `lease_in_range`, which no test of the crate calls;
  19 remove a whole stateless check of a body kind; 22 concern a
  reference or key of another suite; 17 a range or boundary; 8 an
  order or a distinctness rule; 21 a structural rule of one body kind.
  None is equivalent. No test of `airc-proto` offers an invalid body of
  these kinds, so each is a missing refusal case.

- After the first features of `crates/proto/tests/features/body/`, the
  same run gives 196 caught, 1 that does not build, and 51 missed.
  `body/validate.rs` has no missed mutant. The 51 in `limits.rs` each
  change the value of a constant: 45 of an arbitrary limit, and 6 of a
  constant that is derived from others, whose relation belongs to the
  features of owner records.
- The same command with `src/quorum.rs`, `src/subchannel.rs`, and
  `src/rotation.rs` added: 333 mutants, 256 caught, 6 that do not
  build, 71 missed. Besides the 51, 10 are in `Threshold::required`, 8
  in the validity of a seat rotation consent, 1 in a quorum statement,
  and 1 in forge repository paths. Each became scenarios.
  With them, the run gives 276 caught, 6 that do not build, and 51
  missed, all in `limits.rs`.

On 2026-12-12 the local selector tests covered package inputs,
unrelated changes, a cross-package source and shared inputs. All 153
patches applied in a dry run after integrating ADR 0075. Restarting the
deletion claim lifetime on receipt failed all three expiry scenarios.
Clearing the pending purge before compaction failed the journal recovery
test. The new credential rollback, duplicate suite, roster domain,
overlapping span, introduction trust and retention patches each failed
their intended scenarios.
The isolated runs also caught stale-rule replacements for the current
Store reader and required Protocol approvals.
A retired-observer mutation originally survived because the existing
scenario exercised a transferred seat. With the seat unchanged the
[new scenario](../../crates/node/tests/features/sim/lifecycle/durable-receipt.feature)
refused the retired key and failed under that patch. The patched archive
boundary, archive backup and socket wait also failed their selected
scenarios. A generated `Registry::register` mutant was caught.
The subsequent journal 35 run caught all 19 Store patches. Removing
the comparison against the previously read private value failed the
[withdrawal scenario](../../crates/store/tests/features/journal/private-state.feature).
With introducer blocks, all 20 Store mutations failed their checks.
Ignoring the block on an unchanged retry failed the same feature after
the log reopened.
The earlier local generator listed 95 Store mutants and 367 across the five Protocol files. These are
inventory counts. The measured outcomes above are from the earlier runs.
