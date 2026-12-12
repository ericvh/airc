# ADR 0076: Build a composable vocabulary for behaviour tests

## Status

Accepted on 2026-12-11. The CLI, Store, Daemon, and Node changes
met the reduction target on the original feature scope. The inventory
and catalogs record actual matcher use.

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
These counts measure catalog size. The verification evidence below also
measures how the features use each step.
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

## First-pass evidence

The inventory runs each owning runner's ignored discovery test. It uses
Cucumber to expand Examples, resolve phases, and match each step.
In the resulting report an authored location counts once per binding.
Discovery leaves the world and hooks untouched and uses the matchers
compiled on the reporting host. A case outside that host's platform
that has no compiled matcher appears as unavailable. The macOS run
compiled every registration in the baseline scope and resolved its
platform-tagged examples too.

```sh
cargo xtask step-usage > step-usage.tsv
python3 scripts/step-inventory.py --exclude-crate state step-usage.tsv
```

Pass `--revision <rev>` to match a saved TSV against the Rust source
at that revision. The first baseline was captured before changing the
CLI, Store, Daemon, or Node features. Their runner source and feature
inputs matched `02baa8c`. The State migration added 52 registrations and 51 distinct strings
after that revision and is measured separately. The only undefined
step recorded by the inventory is the Testing runner's intentional
undefined case. Its failing count and retry-once cases deliberately
fail during execution and still resolve to their bindings.
[Inventory script](../../scripts/step-inventory.py) ·
[Runner fixtures](../../crates/testing/tests/features)

| Scope | Registrations before → after | Strings before → after | Zero uses before → after | One use before → after |
|---|---:|---:|---:|---:|
| CLI | 91 → 90 | 87 → 86 | 0 → 0 | 43 → 42 |
| Daemon | 273 → 271 | 267 → 265 | 0 → 0 | 167 → 164 |
| Node | 194 → 192 | 181 → 181 | 2 → 0 | 93 → 93 |
| Store | 88 → 85 | 78 → 77 | 2 → 0 | 50 → 45 |
| Original six-crate scope | **659 → 651** | **624 → 620** | **4 → 0** | **355 → 346** |

The CLI uses one restart phrase at eight authored locations in two
features. The binding stops and starts the selected `Party` in the
same directory. It retains the identity and suite established by the
fixture. The old-pin interruption and the restart after a failed
append remain explicit. The watch scenario still compares the explicit
choice and addressed replies before and after restart. Compact
invitation scenarios still check admission, expiry, saved routes,
and cancellation across restart.
[CLI catalog](../../crates/cli/tests/features/step_catalog.md) ·
[Thread watching](../../crates/cli/tests/features/threads/watching.feature) ·
[Compact invitations](../../crates/cli/tests/features/compact/key-sharing.feature)

The Store has one action to append a record and two private values.
The refusal trigger checks that the record and progress were staged
in the same transaction before refusing the second private update.
Reopening verifies the previous record and value and the absence of
progress. A third case reads back the grant before using the existing
checkpoint steps. After reopening it observes the checkpoint, empty
tail, retained invitation state, and retained progress. That case
combines the private-state and checkpoint vocabulary without adding
a matcher or binding. The unused `Given` registrations for reopening
and compaction were removed.
[Store catalog](../../crates/store/tests/features/step_catalog.md) ·
[Private-state examples](../../crates/store/tests/features/journal/private-state.feature)

The Daemon saved-state cases share one backup setup for matching or
different bytes, and one assertion that both files retain their bytes.
The retry retains the upgraded file and its backup. The refusal retains
the original file and conflicting backup. The case for reusing a private
copy still checks its modification time. The Node catalog drops the
unused `When` registrations for publishing a guide and creating a
sub-channel. Their authored setup steps remain registered.
[Daemon saved-state feature](../../crates/daemon/tests/features/saved-state/upgrade.feature) ·
[Node catalog](../../crates/node/tests/features/step_catalog.md)

The focused verification uses the owning runner and its feature tag.

```sh
cargo xtask scenario cli watch_restart
cargo xtask scenario cli compact
cargo xtask scenario store private_state
cargo xtask scenario daemon-saved-state saved_state_upgrade
```

The CLI's native legacy-startup test reads the current saved-file
version before installing the old fixture. An old hard-coded value
of 6 had been left behind when the format moved to 7.

The owning CLI, Daemon, Node, Store, Testing, and xtask suites passed on
macOS with 448 runnable tests. Strict Clippy passed for those packages.
The Store mutations failed at the expected assertions when the refused
append still committed its first writes and when the private updates
ran in the wrong order. Skipping watch restoration at daemon startup
failed the message-wait assertion after the shared restart step.
Rewriting a matching Daemon backup failed the modification-time assertion.
[Store mutation patches](../../crates/store/tests/mutations) ·
[Watch mutation patch](../../crates/cli/tests/mutations/restart-drops-thread-watch-choices.patch) ·
[Backup mutation patch](../../crates/state/tests/mutations/backup-rewrite-identical-copy.patch)

### Ranked families for the second pass

Use single-use counts to select families for review. Within a family,
compare the actual operations and observations before combining steps.
The second-pass target was 12 registrations and six distinct matcher
strings on the original feature scope. The first pass removed eight
registrations and four strings, including four unused registrations.
The second pass measures reuse among steps that already had callers.

| Priority | Family | Single-use registrations at baseline | Repeated operation to examine |
|---|---|---:|---|
| 1 | Daemon owner contact history | 28 | The running and reopened watcher read the same committed owner history. Preserve the distinction between waiting for delivery and observing a reopened journal. |
| 2 | Daemon offline migration | 23 | Vote refusal steps inspect the same endorsement result. Preserve the exact reason and the original signed vote. |
| 3 | Daemon program replacement probes | 18 | Version and journal probes share fixture lifecycle operations. Preserve the separate process limits and cleanup observations. |
| 4 | Node real relay | 15 | Participant lookup and peer discovery repeat within the transport fixture. Keep the real socket and authentication boundaries. |
| 5 | Node membership | 12 | Membership and observer status reuse replica queries with different roles and result sets. |
| 6 | Node recovery | 10 | History observations reuse replica reads while differing in which saved keys or entries are visible. |

### Second-pass evidence

| Family | Registrations before → after | Strings before → after | One use before → after |
|---|---:|---:|---:|
| Daemon owner contact history | 39 → 34 | 37 → 32 | 28 → 20 |
| Daemon offline migration | 46 → 40 | 44 → 38 | 23 → 21 |
| Node membership | 20 → 19 | 20 → 19 | 12 → 11 |
| Node recovery | 19 → 18 | 19 → 18 | 10 → 9 |
| Original six-crate scope | **651 → 638** | **620 → 607** | **346 → 334** |

The owner-contact runner uses the same bindings for each outcome of
the offline settings check, ordered journal history, discovery response,
and observed sync. It uses the ordinary daemon stop step for both
parties in the original order. The assertions retain the settings path
and diagnostic, exact history record bytes and their order, endpoint
identity and address hints, and absence or presence of observed sync.
The watcher still waits for a recovery received over the network and
checks its journal immediately after startup with configured history.
[Owner contact history](../../crates/daemon/tests/features/owner-contacts/history.feature)

The migration runner uses the existing close and open operations at
each restart. The shared vote result step preserves the exact error
variants and policy diagnostics, including both refusals allowed for
replacement during a signing hold. A retry still compares the signed
vote byte for byte after reopening or compaction.
[Offline vote feature](../../crates/daemon/tests/features/migration/offline-vote.feature)

The membership step reads each named replica. It checks presence,
removal, or the permanent flag and reader role. The archive import
step checks missing parts and, for an incomplete import, whether
entries were added. The replay still proves that resending the first
part adds no entries and that the recovered device reads the source
message after completing the import.
[Permanent observer feature](../../crates/node/tests/features/sim/membership/observer.feature) ·
[History archive feature](../../crates/node/tests/features/sim/recovery/history.feature)

The second pass removed 13 registrations and 13 distinct strings,
exceeding both targets. Across both passes the original scope went
from 659 to 638 registrations and from 624 to 607 distinct strings.
The State runner's 52 registrations and 51 strings remain a separate
measurement. The refreshed inventory reported no uncompiled
registrations or unused steps on macOS. Its only undefined step is
the deliberate Testing fixture.

```sh
cargo xtask scenario daemon-contact-history owner_contact_history
cargo xtask scenario daemon-migration offline_migration_vote
cargo xtask scenario node observer
cargo xtask scenario node resume_history_archive
cargo test --locked -p airc-daemon -p airc-node
```

The four selected tags passed with 18 scenarios and 232 steps. The
owning crates passed their full test suites and strict Clippy. The
Daemon mutation runs failed at the exact retired-key and signing-hold
refusal steps. In the Node simulator, hiding the archive's missing
parts failed the first incomplete-import assertion. Clearing the
permanent-reader flag in the membership report failed the observation
on Alice's and Helen's replicas.
[Daemon mutation patches](../../crates/daemon/tests/mutations) ·
[Node mutation patches](../../crates/node/tests/mutations)
