# ADR 0039: Migrate node behaviour tests to executable Gherkin

## Status

Accepted on 2026-12-09. The initial node migration covers editing,
retraction, membership, history access, helper lifecycle, thread watching,
Activity, forge links, and a quorum vote deadline.
The follow-up Node inventory adds examples for the remaining 31 source
tests and preserves lower-level coverage in Rust. Assessment and
migration outside Node remain separate work.
[Implementation record](../node-behaviour-migration.md) ·
[Migration of the remaining Node source tests](../node-behaviour-migration.md#migration-of-the-remaining-31-source-tests)

## Context

A reviewer of a node rule needs to see who acted, which replica observed the
result, and when sync or a policy change took effect. In the original Rust
retraction test, seven authority decisions occupied 197 lines. A typed Rust
table reduced that to 130 lines. Reviewers preferred the Gherkin form because
they could read the policy directly and change an example without editing
its Rust implementation. [Experiment and counting method](../test-legibility-review.md)

The stronger evidence came from extending the examples. A second feature
introduced a different roster and exercised moderation between two
operators in 15 feature lines, with no changes to the steps or fixture.
A fifth scenario combined editing with retraction. Eight of its eleven
step invocations used six existing definitions unchanged. Channel creation,
admission, posting, sync, moderation, and replica observations carried across
the operation boundary. [Operator feature](../../crates/node/tests/features/retraction/operators.feature) ·
[Edit and moderation feature](../../crates/node/tests/features/edits/moderation.feature)

## Decision

Write human-readable feature text in ASD-STE100 Simplified Technical English.
Use the project guide for fixtures, shared steps, example tables, and review.
[BDD best practices](../bdd-best-practices.md)

Adopt behaviour-driven development (BDD) for node behaviour tests. State
new and migrated examples in executable Gherkin under
`crates/node/tests/features/`, grouped by the behaviour they specify.
Start an example with the rule a participant or replica can observe. Use
the project's terms for actors, actions, and outcomes. A feature can combine
several node operations in one scenario.

The node owns the step definitions and test fixtures. Reuse a step across
features when it performs the same operation or checks the same observation.
Steps call the normal node methods through the seeded simulator. Name the
replica, sync boundary, clock advance, partition, or restart in the scenario
when it determines the outcome. Keep exact message identities, error kinds,
and body-retention checks in the assertions. For example, the edit scenario
checks that the remote reader sees the corrected text before moderation and
that a later edit fails specifically because the message was retracted.

Migrate one behaviour family at a time:

1. Consolidate the edit and retraction pilot into the node suite. Remove
   parallel Rust examples once the Gherkin cases cover their assertions.
2. Extend the shared vocabulary through membership, helper admission, and
   history access, then thread watching and Activity. Review the remaining
   node test targets by the rule each test establishes, including owner
   history, migration, and transport-backed behaviour.
3. Preserve specialised Rust tests for generated properties, permutation
   and convergence checks, exact bytes and historical fixtures, and
   benchmarks. A mixed test can contribute an acceptance scenario while
   retaining a Rust check for its underlying invariant. For example, keep
   the generated lease histories that check fencing across arrival orders.
   [Node testing guide](../../crates/node/AGENTS.md) ·
   [Lease resolver properties](../../crates/node/src/contract.rs)

After the node migration, assess the other workspace crates **and the
integration suites**. Start with a representative family at its real
boundary, such as CLI thread watching through daemon processes, MCP task
exchange over stdio, or desktop notifications through headless frames.
Assess the remaining crates against their existing properties, fixtures,
snapshots, and direct assertions. Record for each family whether to migrate,
retain its current form, or split its acceptance and lower-level checks.
A shared scenario vocabulary can describe the same action at several
boundaries. Each integration test must still drive and observe the boundary
it claims to cover, including CLI exit status or MCP request identity where
applicable. [Workspace suite inventory](../test-legibility-review.md#test-ownership-across-crates)

## Consequences

The four-case comparison took 60 feature lines versus 84 lines of native
examples and setup. Including bindings, runner, and the common fixture,
the totals were 364 and 273 lines respectively. Gherkin trades 91 additional
maintained lines at that scope for reviewable examples and a vocabulary
that another feature can use. A misspelled step or participant name becomes
a test failure at execution time. Undefined steps and empty selections must
fail the run. Native Rust retains its compile-time checks.

The pilot demonstrates reuse in two adjacent node operation families. It
does not measure human authoring time, clean-build cost, or savings across
the workspace. For later assessments, count feature text, bindings, runner,
and shared fixtures separately. Compare against factored Rust, try adding
a second example, and inspect a deliberately wrong expectation. Record
locality of failure, ability to run a single case, and execution cost on
matched workloads alongside source size.

## Verification

The five-scenario pilot passed the complete node simulator target at its
worktree revision, with 129 tests passing and three ignored benchmarks.
The cross-operation scenario also passed individually with eleven steps.
A deliberately wrong moderation outcome in the operator feature identified
the feature line, the two participants, and the exact result. The previous
four-case timing experiment recorded medians of 1.181 s for native Rust and
1.291 s for Gherkin over eight alternating pairs. [Measurements and limits](../test-legibility-review.md#consolidated-steps-and-a-second-feature)

Run the complete simulator or select the cross-operation example:

```sh
cargo test --locked -p airc-node --test sim
AIRC_NODE_SCENARIO=edit_then_retract cargo test --locked -p airc-node --test sim behaviour::gherkin::scenarios -- --exact
```

For each migrated family, map existing assertions to a scenario or a retained
Rust test. Run the owning target through Cargo and check that the relevant
case can be selected individually. The migration is complete when every
node test family has been reviewed, its behaviour examples have been
migrated, and the checks requiring specialised Rust coverage still run.
The follow-up assessment records its findings separately for each crate and
integration boundary. [Roadmap](../roadmap.md#node-behaviour-tests)
