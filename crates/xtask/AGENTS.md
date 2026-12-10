# xtask

Development tasks of the workspace, run as `cargo xtask <task>` through the alias in `.cargo/config.toml`. No release contains this crate, and no other crate depends on it. Decision: [ADR 0055](../../docs/adr/0055-cargo-aliases-and-xtask.md).

- `check`: the format check, clippy with warnings as errors, the build of all targets, and all tests, up to the first that fails.
- `scenario <target> [tag]`: the executable features of `store`, `proto`, `node`, `relay`, or `cli`, or the scenarios of one tag. The table `FEATURES` in `src/main.rs` holds the scenario selector and the test arguments of each target; a crate that gains features adds a row.
- `mutate <package> <patch>...`: for each unified diff, applies it with `git apply`, runs the package's tests, prints the failed steps and tests, and reverses the applied diff. The task fails when the tests pass under a patch, Cargo exits without a test result, or Git cannot apply or reverse the diff. After a signal interrupts the task with a patch applied, reverse it with `git apply -R`. See [ADR 0054](../../docs/adr/0054-mutation-testing.md) and the [gate](../../docs/bdd-best-practices.md#gate-for-each-scenario).
- The tasks clear inherited scenario selectors. Only `scenario <target> <tag>` sets a selector, and `scenario` requires one test runner to execute.
- Tasks use the AiRC workspace Cargo finds from the invocation directory, including when checkouts share a build cache.
- The standard library only: no dependency. A task that one cargo command with fixed arguments does is an alias, not a task here.
