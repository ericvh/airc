---
name: consolidate-bdd
description: Refactor a component’s Gherkin features, Rust step bindings, fixtures and native tests together. Use for requests to reduce distinct Cucumber matchers and test code, increase step reuse, or execute AiRC ADR 0076. Ordinary feature additions need no consolidation pass.
---

# Consolidate BDD tests

Work one component at a time. If the user leaves the choice open, prefer a component where repeated setup, operations and assertions span several features. Implement the refactor unless the user requested analysis only. Keep decision records unchanged unless asked.

## Establish the comparison

Read the applicable repository and crate instructions, feature review guide and decision records. Inspect the working tree and preserve unrelated work. Record both the agreed reference revision and the state at the start of this pass, including pending edits.

Measure two goals independently. For AiRC ADR 0076 the default is a 30% reduction in **each** from `02baa8c2`, unless the user sets another target. The maximum passing count is the floor of 70% of the reference. Elsewhere use the agreed targets.

- Count distinct registered matcher bodies across phases and owners. Count identical strings once, including multiline attributes. Track registrations separately. Use actual Cucumber resolution to check reach, unused definitions, ambiguity and single-use phrases. A phase change alone earns no reuse credit.
- Count nonblank Rust lines excluding lines starting with `//` after trimming. Include bindings, runner state, fixtures, native tests, new helpers and test-only additions in production files. Keep the same scope across snapshots. Count moved work at its destination. Record feature changes separately.
- If scope grew, compare original features using resolved locations and report new coverage separately. Show whole-component totals too. Avoid summing per-runner distinct counts when strings overlap.

## Read vertically and refactor

Trace representative scenarios through their bindings, fixture methods, public operations and concrete assertions. Include native tests touching the same state. Group candidates by preconditions, side effects, interface and observation. Start with duplication that costs both matcher strings and Rust.

1. Compose existing steps in the feature. Replace a special setup for a conflicting backup with creation of a second named database and a matching copy of that database. Keep the refusal and both unchanged-file checks.
2. Turn examples into bounded data. Let checkpoint changes use the same ordered put/delete table for normal writes, compaction and erasure. Keep empty values distinct from absence. Use outlines for independent cases and tables for one operation’s inputs or expected output.
3. Extract typed operations on the smallest fixture with multiple real callers. Share a live reader with the native timeout test, for example. Keep historical database construction independent of the migration under test. Preserve direct native checks for effects the public interface cannot expose.
4. Retire superseded matchers and migrate every caller. Keep the causal sequence readable. Reject broad dispatch by sentence, scenario flags, regexes joining unrelated actions, hidden retries and moved or compressed code that only improves the count.
5. Preserve exact error variants, diagnostics, identities, ordering, cardinality, atomicity, timing, platform guards and cleanup as applicable. Keep distinct boundaries observable. Compare failure paths as well as success paths.

Refresh the catalog with exact matcher strings, phases and working links. Demonstrate reuse across features without a new binding. Re-measure and look for the next source of duplication if either metric lags. Keep distinct obligations intact even if the target remains unmet.

## Verify and report

Run the actual inventory, changed tags, owning test suite, formatter, strict lints and relevant mutations. Check that each mutation fails at the intended observation. Run mutations serially with respect to builds sharing the checkout, verify reversal, then rerun the clean suite. Account for outline expansions, host exclusions and deliberate runner errors. Report any skipped checks.

Show reference, pass start, final and percentage reductions for both metrics. Explain the most productive shared operation, any material fixture or example changes, and the remaining gap. Distinguish component results from workspace results. Follow the user's commit and push instructions.

## AiRC commands

Use the bundled `scripts/measure.py` from the repository root. Set `skill` to this skill directory. The example covers Store’s entire Rust test tree. Replace paths and target names for other crates. Add support files outside binding files explicitly. Use a fresh temporary directory for each pass.

```sh
out=$(mktemp -d)
measure_store() {
  python3 "$skill/scripts/measure.py" store --rust crates/store/src/tests.rs crates/store/src/tests "$@"
}
measure_store --revision 02baa8c2 > "$out/reference.json"
cargo xtask step-usage store > "$out/start.tsv"
measure_store --usage "$out/start.tsv" > "$out/start.json"
# Refactor here, then regenerate usage because source locations change.
cargo xtask step-usage store > "$out/final.tsv"
measure_store --usage "$out/final.tsv" --compare "$out/reference.json" "$out/start.json" > "$out/final.json"
cargo xtask scenario store compaction
cargo test --locked -p airc-store
cargo fmt -p airc-store -- --check
cargo clippy --locked -p airc-store --all-targets --all-features -- -D warnings
cargo xtask mutate airc-store crates/store/tests/mutations/*.patch
cargo test --locked -p airc-store
```

For a crate with multiple runners use the full `cargo xtask step-usage` report. The helper uses AiRC’s inventory parser and reports whole-crate totals. Inspect its file list and usage issues. Include additional inline test code manually when the automatic derive count misses it. For changed feature scope, use `scripts/step-inventory.py` and restrict binding locations to the agreed paths for the like-for-like comparison. In other repositories use the local runner and inventory conventions.
