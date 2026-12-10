# ADR 0047: Run executable behaviour tests through a shared airc-testing crate

## Status

Accepted on 2026-12-10. Implemented in
[`crates/testing`](../../crates/testing/AGENTS.md); the Node simulator,
Node relay, and CLI thread-watch targets run on it. It precedes the
migrations in ADRs 0040–0046 and 0048–0053.

## Context

`airc-node` and `airc-cli` each depend on `cucumber` 0.23 and each have
their own runner. Both runners read a scenario selector from an
environment variable, fail an undefined step or an empty selection, and filter by feature, rule, or scenario tags. The Node
simulator and relay targets also share participant-list parsing and
table validation. ADRs 0041–0046 add executable features to six more
crates. Without a shared crate, each would add `cucumber` and, for the
synchronous crates, an executor, and would repeat the runner.
The runners and table helpers were in
`crates/node/tests/sim/behaviour/gherkin.rs`, `crates/node/tests/iroh.rs`,
`crates/cli/tests/cli/thread_watch/gherkin.rs`, and
`crates/node/tests/common/gherkin.rs`.

The `World` derive and the step attributes of `cucumber-codegen` 0.23
generate absolute `::cucumber::` paths. A crate that depends only on a
crate re-exporting `cucumber` under another name does not compile.

## Decision

Add `crates/testing`, package `airc-testing`. Crates that run executable
features depend on it as a development dependency only, never as a
normal dependency, and do not depend on `cucumber` directly.

`airc-testing` owns:

- the `cucumber` dependency and its version, re-exported at its root
  with `pub use cucumber::*`;
- the runner contract: the selector variable a caller names, tag
  validation, failure on an undefined or skipped step and on an empty
  selection, and tag filtering;
- a blocking entry point for synchronous crates, with the executor it
  needs, and an entry point for callers inside Tokio;
- table validation and participant-list parsing shared by more than one
  test target.

The selector names one tag, without `@` or spaces; any other value fails
the run. The earlier runners accepted such a value and failed later with
an empty selection.

A consumer declares the dependency under the name `cucumber`:

```toml
[dev-dependencies]
cucumber = { package = "airc-testing", path = "../testing" }
```

The generated `::cucumber::` paths then resolve to `airc-testing`.
Bindings keep the `cucumber` names for `World`, `given`, `when`, and
`then`. A note in each consumer's crate rules states that `cucumber` in
that crate names `airc-testing`.

Cargo does not apply a rename to a package's development dependency on
itself, so `airc-testing`'s own test target binds the name with
`extern crate airc_testing as cucumber;` at its root. The generated paths
resolve the same way as in a consumer.

Step definitions, scenario state, fixtures, boundary observations, and
domain assertions stay in their owning crates. `airc-testing` holds no
domain fixture and depends on no other workspace crate.

`airc-node` and `airc-cli` move to `airc-testing` in the change that adds
it. Their runners are replaced by the shared runner, and their direct
`cucumber` and `futures-lite` development dependencies are removed. The
`cucumber` and `futures-lite` rows in
[dependencies.md](../dependencies.md) then name `airc-testing` only.

## Amendments

**Platform tags, 2026-12-10.** The store migration
([ADR 0041](0041-store-behaviour-tests.md)) has a scenario that runs only
on Linux and examples that run only on Unix. The runner contract now
leaves out a scenario whose feature, rule, scenario, or examples table
carries `@linux`, `@macos`, `@unix`, or `@windows` when the host is not
that platform. A selection that names only scenarios left out fails as
an empty selection. `crates/testing/tests/runner.rs` runs a feature with
a scenario for each of Unix and Windows and an examples table for each
of Linux and macOS, and checks that only the host's run.

## Consequences

One crate pins the `cucumber` version and owns the runner contract, so a
change to selection or failure rules applies to every test target. Adding
features to a crate adds one development dependency.

`airc-testing` centralises `cucumber`; it does not abstract it. Bindings
still use the `cucumber` API, and an incompatible `cucumber` release
still changes bindings in every consumer. The renamed dependency means
`cucumber::` in a consumer resolves to `airc-testing`; a reader learns
this from the crate's `Cargo.toml` and crate rules. If a later
`cucumber-codegen` release generates paths that the root re-export does
not cover, consumers fail to compile, and the crate's own test detects
it first.

## Verification

A scratch workspace confirmed the mechanism with `cucumber` 0.23.0 and
Rust edition 2024. A crate re-exported `cucumber::*` at its root. A
consumer depended only on it under the name `cucumber` and used
`#[derive(World)]`, `#[given]`, `#[when]`, and `#[then]` with cucumber
expressions. An outline with two rows passed through a blocking entry
point. A wrong expected value failed at its step and the test process
exited with status 101. `cargo tree -e dev` listed `airc-testing` as the
consumer's only development dependency.

Checked when the crate landed:

- `crates/testing/tests/runner.rs` runs its own feature through
  `Features::run_blocking` and, inside `#[tokio::test]`, `Features::run`,
  so a `cucumber` upgrade that breaks the re-export fails there. The
  features have an outline with two rows, a tagged rule, and a tagged
  feature.
- The same target starts itself as a child process. A tag no scenario
  carries, a malformed tag, an undefined step, a failing step, and a
  missing feature directory each end the test with status 101 and a
  message that names the cause and its count. A failed scenario gives
  `after` the value `false`. A scenario tag, a rule tag, and a feature
  tag each select their scenarios.
- Scenario counts before and after the move are equal: Node simulator 80
  scenarios and 902 steps, Node relay 2 scenarios and 22 steps, CLI
  thread watch 2 scenarios and 32 steps.
  `AIRC_NODE_SCENARIO=operators` still runs one scenario on its own.
- `cargo tree -e normal,dev -i cucumber` lists `airc-testing` as the only
  crate that depends on `cucumber`.
