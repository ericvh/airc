# ADR 0047: Run executable behaviour tests through a shared airc-testing crate

## Status

Proposed. The crate is not yet built. It precedes the migrations in
ADRs 0040–0046.

## Context

`airc-node` and `airc-cli` each depend on `cucumber` 0.23 and each have
their own runner. Both runners read a scenario selector from an
environment variable, check its tag, fail an undefined step or an empty
selection, and filter by feature, rule, or scenario tags. The Node
simulator and relay targets also share participant-list parsing and
table validation. ADRs 0041–0046 add executable features to six more
crates. Without a shared crate, each would add `cucumber` and, for the
synchronous crates, an executor, and would repeat the runner.
[Node runner](../../crates/node/tests/sim/behaviour/gherkin.rs) ·
[CLI runner](../../crates/cli/tests/cli/thread_watch/gherkin.rs) ·
[Node table helpers](../../crates/node/tests/common/gherkin.rs)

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
  crate.

A consumer declares the dependency under the name `cucumber`:

```toml
[dev-dependencies]
cucumber = { package = "airc-testing", path = "../testing" }
```

The generated `::cucumber::` paths then resolve to `airc-testing`.
Bindings keep the `cucumber` names for `World`, `given`, `when`, and
`then`. A note in each consumer's crate rules states that `cucumber` in
that crate names `airc-testing`.

Step definitions, scenario state, fixtures, boundary observations, and
domain assertions stay in their owning crates. `airc-testing` holds no
domain fixture and depends on no other workspace crate.

`airc-node` and `airc-cli` move to `airc-testing` in the change that adds
it. Their runners are replaced by the shared runner, and their direct
`cucumber` and `futures-lite` development dependencies are removed. The
`cucumber` and `futures-lite` rows in
[dependencies.md](../dependencies.md) then name `airc-testing` only.

## Consequences

One crate pins the `cucumber` version and owns the runner contract, so a
change to selection or failure rules applies to every suite. Adding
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

When the crate lands:

- `airc-testing` has its own feature and binding that run through each
  entry point, so a `cucumber` upgrade that breaks the re-export fails
  there.
- `cargo test --locked -p airc-node` and `-p airc-cli` pass with the
  same scenario counts as before the move, and a selected scenario still
  runs on its own.
- An unknown tag, an undefined step, and an empty selection each fail
  the run.
- `cargo tree -e dev` shows no direct `cucumber` dependency outside
  `airc-testing`.
