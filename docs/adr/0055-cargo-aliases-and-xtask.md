# ADR 0055: Run workspace commands through Cargo aliases and an xtask crate

## Status

Proposed on 2026-12-10. Accepted on 2026-12-13. Four aliases in [Cargo configuration](../../.cargo/config.toml)
and four tasks in [`crates/xtask`](../../crates/xtask/AGENTS.md) are
implemented. No CI job calls them.

## Context

The workspace commands were written out in `AGENTS.md` files and
documents: `cargo clippy --workspace --all-targets --all-features`, and
for one tagged scenario
`AIRC_STORE_SCENARIO=compaction cargo test -p airc-store --lib tests::gherkin::scenarios -- --exact`.
Each use repeated the flags. Two copies differed: some used `--locked`
and some did not, and the clippy command left "no warnings" to the
reader. A check that a scenario can fail was a manual edit, a test run,
and a manual restore.

Lint levels and build profiles are already configuration, in
`Cargo.toml` and `clippy.toml`. The remaining repetition is in the
command lines and in tasks of several commands.

## Decision

1. **A command with fixed arguments is a Cargo alias** in
   `.cargo/config.toml`: `build-all`, `test-all`, `lint`, and `xtask`.
   `lint` makes a warning an error. Each alias passes `--locked`.
2. **A task of several commands, or one that sets an environment
   variable or restores files, is a task of `crates/xtask`**, run as
   `cargo xtask <task>`. `check` runs the format check, `lint`,
   `build-all`, and `test-all` up to the first failure. `scenario` holds
   the scenario selector and the test arguments of each feature target.
   `mutate` is the subject of [ADR 0054](0054-mutation-testing.md).
   `step-usage` reports compiled definitions and authored uses for
   [ADR 0076](0076-composable-behaviour-test-steps.md).
3. **`xtask` uses the standard library only** and is a workspace member,
   so the workspace lints and `unsafe_code = "forbid"` apply to it. No
   crate depends on it, and no release contains it.
4. **Documents name the alias or the task.** A crate that gains features
   adds a row to the `FEATURES` table of `xtask`.

Alternatives. A `Makefile` or a `justfile` adds a second language and,
for `just`, a tool that each contributor and each CI job installs.
`cargo-make` adds a tool and a configuration format. The Python scripts
in `scripts/` stay: they package and release, and they are not daily
commands.

## Consequences

One place states each flag set. A change of the flags changes the alias,
and each caller follows.

An alias cannot replace a built-in command: `cargo test` and
`cargo clippy` keep Cargo's defaults, and only the alias carries the
workspace flags. The first `cargo xtask` after a change to the crate
compiles it. `Cargo.lock` holds the `xtask` package.

Earlier documents and ADRs still show the long command lines. They stay
valid, and they are not updated by this decision.

Review this decision if a task needs a dependency, or if CI needs steps
that `check` does not hold.

## Verification

Recorded on 2026-12-10, on macOS:

- `cargo xtask check` passes on the workspace: the format check, clippy
  with warnings as errors, the build of all targets, and 54 test
  targets.
- `cargo xtask scenario store compaction` runs one scenario and four
  steps. `cargo xtask scenario nope` fails and names the targets.
- `cargo xtask` with no task prints the usage and fails.
- `mutate`: see [ADR 0054](0054-mutation-testing.md#verification).

ADR 0076 records subsequent selector checks for
[CLI](0076-composable-behaviour-test-steps.md#first-pass-evidence)
and [Node](0076-composable-behaviour-test-steps.md#second-pass-evidence).
The [relay baseline](../node-behaviour-migration.md) used the environment
selector directly. On 2026-12-12 at `9b622be`,
`cargo xtask scenario relay relay_messages` passed the relay scenario
and all 14 steps on macOS.
