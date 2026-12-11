# ADR 0076: Build a composable vocabulary for behaviour tests

## Status

Proposed. The catalog baseline is measured. Consolidation and its
verification are pending.

## Context

At `02baa8c2c0b709b03cab08ec1cc27d31bf945477` (`codex/adr-roadmap`),
six crates declare **659 step registrations with 624 distinct matcher
strings**. The inventory includes the runner's self-tests. It counts each
`#[given]`, `#[when]`, and `#[then]` attribute in committed Rust source as a
registration and each distinct matcher body once, regardless of keyword or
owner. Multiline attributes count once. Literal strings, regular expressions,
and Cucumber expressions contribute their registered source text.

| Crate | Registrations | Distinct matcher strings within the crate |
|---|---:|---:|
| CLI | 91 | 87 |
| Daemon | 273 | 267 |
| Node | 194 | 181 |
| Protocol | 9 | 9 |
| Store | 88 | 78 |
| Testing | 4 | 3 |
| Workspace at the baseline revision | **659** | **624** |

CLI and Node share one matcher string for going offline, so the sum of the
crate columns is 625. A shared string can drive different boundaries. A
single Rust binding can also legitimately register for `Given` and `When`.
These counts measure catalog size. A full inventory of feature use is pending.
[Baseline tree](https://github.com/hugoferreira/airc/tree/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates)

Some matcher families encode the example that introduced them. The CLI's
thread-watch fixture and compact-invitation fixture each register a normal
restart, and both stop and start the same type of `Party`. The compact
matcher also encodes participant names and a suite established in setup.
The same feature has an interrupted pin-cleanup restart that restores saved
state between stop and start. Its extra action is a precondition for the
rule under test. [Thread-watch binding](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/cli/tests/cli/behaviour/gherkin.rs#L109-L112) ·
[CLI fixture](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/cli/tests/cli/behaviour.rs#L113-L117) ·
[Compact-invitation bindings](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/cli/tests/cli/behaviour/gherkin/compact.rs)

The Node pilot showed what reuse can deliver. An operator feature used a
different roster with no binding changes. An example that combined editing
and retraction reused six definitions across eight step invocations.
New examples of known rules should normally change feature text and data
alone.
[ADR 0039](0039-node-behaviour-tests.md#context)

## Decision

Use Gherkin as a domain-specific language for composing behaviour examples.
Give a recurring setup, action, or observation one phrase within each
runner. Reduce the number of registered phrases and the Rust implementations
needed to support them. The contract still decides what a scenario states,
and every changed scenario follows the existing review gate and Simplified
Technical English rules. [BDD guide](../bdd-best-practices.md) ·
[Scenario structure](../bdd-scenario-structure.md#share-steps-by-meaning)

- **Reuse a phrase when its meaning is the same.** Compare the
  preconditions, side effects, boundary, and exact observation. Use `Given`
  for setup, `When` for the event under test, and `Then` for its required
  result. Register a shared Rust binding under two keywords when its
  behaviour is identical in both phases. Use an outline for independent
  cases of one rule and a data table for inputs or results of one step.
- **Make variation data.** Use bounded domain inputs such as participant,
  channel, role, message, or a named contract condition. Resolve labels to
  actual identities in the scenario world, validate inputs at the binding,
  and include them in failures. Read each expanded sentence as English.
  Keep the operation and observation visible in the phrase. Each matcher
  describes one setup, action, or observation. Use alternatives for values
  of that operation. Exclude generic command dispatch and fixture-mode
  switches named after scenarios. Remove old wording when its callers migrate.
- **Compose operations through typed Rust.** Keep bindings thin. Put
  repeated operations and probes on the smallest fixture that owns the state
  they use. Use the same method from setup, bindings, and native checks
  where they share the contract. A binding calls Rust directly. Store the
  actual request result with its actor and target when a later step checks
  it. Preserve the exact error variant, identity, cardinality, or order
  required by the rule. Keep the relevant sync, retry, restart, and read
  boundaries visible in the feature.
- **Keep fixture and interface ownership.** A second concrete use pays for
  a shared operation. Generalise a fixture around a domain operation with
  stable inputs and outputs. Introduce a narrow adapter only when concrete
  callers need it. Node simulation, real relay, CLI processes, and daemon
  sockets each exercise their own boundary. Shared wording across runners
  can have separate bindings. `airc-testing` owns the common runner and
  argument helpers. Domain fixtures and assertions stay in their owning
  crate. [ADR 0047](0047-shared-behaviour-test-crate.md)

Keep a specialised step when it expresses a distinct obligation or causal
event. When adding a matcher, identify the closest existing phrase in review
and state what contract distinction requires the new one. State which typed
operation it uses or why a new operation is needed.

### First consolidation

1. Start with the CLI restart. Give thread watching and compact invitations
   the same `When Bob restarts the daemon` wording. Both fixtures already
   hold named `Party` instances. Their matchers have one and seven authored
   uses respectively. Check whether the runner can use one
   participant lookup and one stop/start operation on `Party`, with suite
   choice established in setup. Preserve the before-and-after watch and
   admission observations. Keep interruption of pin cleanup explicit.
   [Thread watching](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/cli/tests/features/threads/watching.feature#L27-L38) ·
   [Compact invitations](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/cli/tests/features/compact/key-sharing.feature#L12-L33)
2. Pilot the same method on a Store action and result. The two journal
   append bindings have one authored use each. Both call `append_with_private`
   with the same pair of private updates. Use one typed append operation and
   a `When` that records its result. Reuse a result observation wherever its
   contract matches. Preserve the specific second-update refusal, the prior
   records and private state, and the absence of join progress after reopening.
   [Store bindings](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/store/src/tests/gherkin/journal.rs#L122-L170) ·
   [Private-state feature](https://github.com/hugoferreira/airc/blob/02baa8c2c0b709b03cab08ec1cc27d31bf945477/crates/store/tests/features/journal/private-state.feature)
3. Rank the remaining families by measured single use and repeated Rust
   operations. Start with the Daemon and Node, which account for 467 of the
   659 declarations. Migrate one family at a time and update its crate
   catalog in the same change. Apply the same review to new behaviour
   migrations as they land.

## Consequences

The vocabulary becomes easier to discover and compose as families converge.
A shared step gains callers, so a fixture change must check all its callers.
Some families gain simpler Rust while retaining distinct outcome phrases.
Some contract-specific steps will continue to have one caller. The catalog
and coverage evidence determine where the next consolidation pays off.

## Verification

- **Compare like for like.** Inventory the pinned revision and each candidate
  by crate and runner, listing keyword, matcher, binding and source location.
  Count registrations and distinct matcher strings with the baseline method.
  Check the bindings against the runner's own feature inputs with Cucumber
  matcher semantics and phase resolution. Expand outlines to resolve the
  matcher, then count each authored step location once per matcher. Count
  a shared background once. Report zero-use and single-use counts and the
  number of features using each matcher. Include platform-specific cases
  in the inventory, and identify deliberate runner self-test failures.
- **Show a reduction and reuse.** Keep a before-and-after record for each
  family of matcher strings, registrations, and Rust operations consolidated.
  The first pass must lower both workspace totals on the baseline feature
  scope. Report additions from newly migrated suites separately. Keep
  at least one contract example that combines steps from two features with
  no new matcher or new binding. Confirm that an unfamiliar reviewer can
  locate and use the phrases from the crate catalog. Use the pilot results
  to set a numerical reduction target for the remaining families.
- **Preserve evidence.** Map the original assertions to the revised
  feature and its bindings. Run the affected tags and owning targets with
  `cargo xtask scenario` and `cargo test --locked -p <package>`. Check
  matcher ambiguity and undefined steps through each affected runner.
  Run relevant mutation patches and verify that the intended observation
  fails. Keep platform guards, the real interface exercised, and the
  fixture's teardown and failure behaviour.
  [Migration checks](../bdd-best-practices.md#verify-a-migration) ·
  [Mutation testing](0054-mutation-testing.md)
