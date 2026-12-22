# xtask

Development tasks of the workspace, run as `cargo xtask <task>` through the alias in `.cargo/config.toml`. No release contains this crate, and no other crate depends on it. Decision: [ADR 0055](../../docs/adr/0055-cargo-aliases-and-xtask.md).

- `check`: the format check, clippy with warnings as errors, the build of all targets, and all tests, up to the first that fails.
- `scenario <target> [tag]`: the executable features of `store`, `keys`, `crypto`, `api`, `proto`, `node`, `net`, `relay`, `cli`, `mcp`, `mailbox`, or one of the State, Runtime, or Daemon runners listed by `cargo xtask`. Supply a tag to select only its scenarios. Register each new runner with its package, selector, and test arguments in `FEATURES` in `src/main.rs`.
- `step-usage [target]`: list compiled step definitions and distinct authored
  uses as TSV. Without a target it includes all registered runners. Use
  `testing` to include the runner's own fixtures. The ignored discovery
  tests report missing, ambiguous, and unavailable matches.
- `mutate <package> <patch>...`: for each unified diff, applies it with `git apply`, runs the package's tests, prints the failed steps and tests, and reverses the applied diff. The task fails when the tests pass under a patch, Cargo exits without a test result, or Git cannot apply or reverse the diff. After a signal interrupts the task with a patch applied, reverse it with `git apply -R`. See [ADR 0054](../../docs/adr/0054-mutation-testing.md) and the [gate](../../docs/bdd-best-practices.md#gate-for-each-scenario).
- `mutate-changed <package> <base>` checks that the package's patches apply, selects affected rules from Git changes since the base including untracked inputs, and requires a passing baseline before mutating. Use a disposable checkout when other jobs use the source tree. See [the trigger policy](../../docs/adr/0054-mutation-testing.md#when-to-run).
- The tasks clear inherited scenario selectors. Only `scenario <target> <tag>` sets a selector, and `scenario` requires one test runner to execute.
- Tasks use the AiRC workspace Cargo finds from the invocation directory, including when checkouts share a build cache.
- The standard library only: no dependency. A task that one cargo command with fixed arguments does is an alias, not a task here.
