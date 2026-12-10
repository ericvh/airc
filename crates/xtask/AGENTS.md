# xtask

Development tasks of the workspace, run as `cargo xtask <task>` through the alias in `.cargo/config.toml`. No release contains this crate, and no other crate depends on it. Decision: [ADR 0055](../../docs/adr/0055-cargo-aliases-and-xtask.md).

- `check`: the format check, clippy with warnings as errors, the build of all targets, and all tests, up to the first that fails.
- `scenario <target> [tag]`: the executable features of `store`, `proto`, `node`, `relay`, or `cli`, or the scenarios of one tag. The table `FEATURES` in `src/main.rs` holds the scenario selector and the test arguments of each target; a crate that gains features adds a row.
- `mutate <package> <patch>...`: for each unified diff, applies it with `git apply`, runs the tests of the package, prints the failed steps and tests, and writes the files back as they were. It exits with a failure when the tests pass under a patch. A run that is stopped with a signal leaves the patch applied: `git apply -R` the patch. See [ADR 0054](../../docs/adr/0054-mutation-testing.md) and the [gate](../../docs/bdd-best-practices.md#gate-for-each-scenario).
- The standard library only: no dependency. A task that one cargo command with fixed arguments does is an alias, not a task here.
