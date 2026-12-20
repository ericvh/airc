---
name: refactor-airc
description: Find, rank and pay down technical debt in AiRC production code through behaviour-preserving refactors. Use for requests to address tech debt, refactor a module or crate, split oversized files, remove duplicated rules or needless indirection, or clean up after a feature lands. Test-suite consolidation belongs to consolidate-bdd and performance work to optimise-airc.
---

# Refactor AiRC

Work on one target at a time: a rule, a module or a crate boundary. Implement the refactor unless the user asked for a survey only. Preserve observable behaviour throughout. A change that alters behaviour, a format or a public name is a separate change and needs the user's agreement first.

Read the [refactoring guidance](../../../docs/rust-development.md#refactoring-and-file-size), the [responsibilities section](../../../docs/rust-development.md#responsibilities-dependencies-and-control-flow), the [architecture](../../../docs/architecture.md) and the owning crate's `AGENTS.md`. Check `git status` and recent commits first: other sessions may edit this checkout concurrently. Leave unrelated changes alone.

## Survey

Skip the survey when the user names the target. Otherwise collect candidates from these sources, excluding `vendor/` and `fuzz/` unless asked.

```sh
# Hand-written Rust files over the 1,500-line planning threshold.
git ls-files 'crates/*.rs' | xargs wc -l | sort -rn | awk 'NR>1 && $1>1500'
# Suppressed lints and markers left for later.
git grep -nE 'allow\((dead_code|clippy::too_many_lines|clippy::too_many_arguments)|TODO|FIXME|XXX' -- crates
# Files changed most often recently: churn concentrates debt.
git log --since=3.months --name-only --pretty=format: -- crates | grep '\.rs$' | sort | uniq -c | sort -rn | head -20
```

Then read for the debt the commands cannot find:

- **A rule with several owners.** The same check, limit, conversion or state transition written in more than one place, especially across the node, daemon, CLI and MCP layers. Search for its constants, error variants and the field it reads.
- **Indirection without variation.** A trait with one implementation, a wrapper that only forwards, a builder for a value with no optional fields, a module that only re-exports.
- **Hidden control flow.** Commit points, retries or error paths buried in helpers, flags that select behaviour deep inside a function, boolean parameters at call sites.
- **Weak types.** Raw integers, strings or byte vectors for IDs, units or validated values that a newtype or enum in the owning crate already represents, or should.
- **Hand-written standard code.** Helpers that duplicate the standard library or an existing workspace helper, per the [lookup order](../../../docs/rust-development.md#standard-library-first).
- **Dead paths.** Items reachable only from tests, compatibility branches for versions the upgrade chain no longer produces, superseded API operations still wired through every layer.

Rank candidates by maintenance saved per risk: how many places a likely change touches today against how many after, weighted by churn. Prefer debt on paths that are changing. Present the ranked list with file and line references and the proposed change for each. When the user asked for a survey, stop there.

## Plan one refactor

1. Trace the target vertically: entry point, validation, state change, persistence and outward effects. Name the layer that owns each decision.
2. State the end state: which module owns the rule, its interface, which call sites move and which paths are removed. Place the abstraction in the crate that owns the rule and keep the [dependency direction](../../../docs/architecture.md).
3. List what must not change: canonical bytes, persisted formats, public API output, error variants and diagnostics, ordering, idempotency, deterministic replay, transaction boundaries and cleanup. Name the tests and scenarios that observe each one. Where nothing observes a property the refactor touches, add the observation first, as a Gherkin scenario by default.
4. Split large refactors into steps that each build and pass tests. A file split moves code first and edits it in a later step, so the diff of each step can be reviewed on its own.

## Refactor

- Move every caller onto the new owner and delete the old path in the same change. A refactor that leaves both paths adds debt.
- Keep independent rules separate when they can evolve apart. Two similar functions that answer different questions stay two functions.
- Split oversized files around invariants, lifecycle or behaviour, not alphabetically or by size alone. A split of a file over 2,000 lines is required when the refactor touches its responsibilities.
- A new public name uses a term from [docs/vocabulary.md](../../../docs/vocabulary.md), or adds it there. A removed or added dependency updates [docs/dependencies.md](../../../docs/dependencies.md). A change of ownership or dependency direction updates [docs/architecture.md](../../../docs/architecture.md).
- Do not change a format, protocol or public API output as part of a refactor. If the cleanup needs one, stop and propose it with its upgrade step under [ADR 0017](../../../docs/adr/0017-versioned-upgrades.md).
- Reject changes that only move code or compress it: renames without a clearer domain term, helpers with one caller, generic code for a single type, macros that hide control flow.

## Verify and report

Run the owning crate's tests and scenarios after each step, then `cargo xtask check` once at the end. Run `cargo xtask mutate-changed <package> <base>` for packages with mutation patches, in a disposable checkout when other jobs share this one. Where the refactor moved a rule, apply a mutation to the new owner by hand and confirm a test fails, then reverse it.

Report, for each refactor: the debt removed with file references, lines and items before and after for the touched files, call sites moved, paths deleted, and which tests observe the preserved behaviour. Name anything left for a later pass and any check that was skipped. Commit only when asked.
