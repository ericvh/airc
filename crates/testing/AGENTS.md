# airc-testing

Decision: [ADR 0047](../../docs/adr/0047-shared-behaviour-test-crate.md). Procedure: [docs/crate-behaviour-migration.md](../../docs/crate-behaviour-migration.md#common-test-helpers).

- A crate that runs features takes this crate as a development dependency named `cucumber`, never as a normal dependency, and takes no direct `cucumber` or executor dependency:
  `cucumber = { package = "airc-testing", path = "../testing" }`.
  The root re-exports `cucumber`, so the paths `#[derive(World)]` and the step attributes generate resolve here. The consumer's crate rules state that `cucumber` names this crate.
- `Features` is the runner contract: one scenario at a time without retries, one tag selected through the environment variable the caller names (one word, without `@`), platform tags (`linux`, `macos`, `unix`, `windows` on a feature, rule, scenario, or examples table) that leave out scenarios for other hosts, `skip_directory` to leave out features under a named directory, and a panic, naming the features directory and the counts, on a failed, undefined, or skipped step, a failed hook, a feature that does not parse, a malformed tag, or a selection with no step. `run` is for a test inside Tokio; `run_blocking` for a synchronous test.
- Declare `step_usage_test!` beside a feature runner with the same world
  and feature path. It is an ignored test for `cargo xtask step-usage`.
  The inventory resolves outlines and phases through Cucumber without
  constructing a world or executing hooks or steps. The ordinary
  scenario runner always executes its selected cases.
- `arguments` holds step-argument parsing that more than one test target uses. A helper used by one test target stays in it.
- No step definition, scenario state, fixture, or domain assertion, and no dependency on another workspace crate.
- Tests: `tests/runner.rs` binds `cucumber` with `extern crate`, because Cargo does not rename a package's dependency on itself. It runs `tests/features/runner/` through both entry points, and starts itself as a child process to check selection by feature, rule, and scenario tag, each failure the contract names, and the `passed` value given to `after`. `cargo test -p airc-testing`.
