# ADR 0077: Reuse canonical journal fixtures across tests and desktop sessions

## Status

Proposed on 2026-12-12. The catalogue, generator, cache and commands below
are unimplemented.

## Context

The [desktop fixture](../../crates/gui/src/app/tests/fixture.rs) and
[CLI fixtures](../../crates/cli/tests/common) create private directories,
start loopback daemons and build conversations. Inspecting the same case
in a window requires another setup. A screenshot cannot reproduce a jump
to the first unread message. A copy of `journal.db` alone lacks the
identity keys and the saved cursor that determines where the jump lands.
[State directory](../daemon.md#state-directory) ·
[Desktop navigation test](../../crates/gui/src/app/tests/navigation.rs)

Three earlier setups illustrate the reuse needed.

| Work | Ad hoc setup | What needs to be repeatable |
|---|---|---|
| Phase 7 desktop preview | A temporary script started an owner, a delegated agent and an observer. Later builds needed the running demo's directory to show the same conversations and image preview. | Reopen a known session from another build, or reset to the original conversation. |
| [macOS menu checks](0024-native-macos-commands.md#verification) | A second loopback daemon supplied a sender. Watch Thread was disabled on a fresh unwatched message. | Select the state before the first reply and drive the menu action in the client. |
| [Release screenshots](../setup.md#7-talk) | The 0.3.0 run copied the temporary 0.2.5 generator and substituted the version in the conversation. The script set a countdown 45 minutes ahead. | Supply release data once and distinguish durable history from a running timer. |

## Decision

Maintain one versioned catalogue of **journal fixtures** in the repository.
Each scenario describes how to reach a named state, which participants
can observe it and what to check after reopening it. Generate complete
daemon state directories locally. Reuse a prepared snapshot for each
selection. Keep generated databases, keys and attachment data out of Git.
Before writing a one-off setup, tests and agents should look up the case
in this catalogue. Add missing reusable cases there.

### Using the catalogue

The proposed development commands share the same selection rules as tests.

```sh
cargo xtask journal list --json
cargo xtask journal prepare
cargo xtask journal gui
cargo xtask journal gui --only first-unread --as reader
cargo xtask journal gui --without attachments --without long-history
cargo xtask journal serve --only threads --with mentions --as bob --json
cargo xtask journal gui --only threads --as bob --live
cargo xtask journal gui --only release --with countdown --as maya --live
```

- `list` reports stable names, descriptions, participants, prerequisites,
  exclusions, inclusion in the default, and the rules each scenario covers.
  `prepare` warms the cache without leaving a daemon running.
- `gui` prepares on demand, starts the selected participant's daemon,
  waits for readiness and opens the workspace build of `airc-gui` with
  that explicit `--state-dir`. With no flags it opens the full inspection
  fixture at its default participant. `serve` runs in the foreground
  without a window for CLI, MCP and agent inspection. Keep a private
  session manifest at a reported path until shutdown. A second client
  can use the [existing launch command](../gui.md#run-from-source) with
  that directory to see changes made in this session. A new `gui` run
  starts from the original state.
- Start with the catalogue's full set of compatible inspection scenarios.
  One or more `--only` flags replace that set with the named scenarios.
  Add `--with`, subtract `--without`, then include prerequisites once
  in stable order.
  Fail before writing for unknown names, contradictory requests, excluded
  prerequisites, incompatible cases, an empty selection or an unavailable
  participant. Name the conflict and the dependency chain.
- `--json` returns the catalogue for `list` and a versioned manifest for
  other commands. Include the resolved selection and inputs, cache result,
  participant names and public IDs, channel and message references by
  label, and a command to repeat the run. For running sessions include the
  active paths and print the manifest as soon as the daemon identity and
  API version match. Reject stale or mismatched sessions. Keep diagnostics
  on stderr and secrets out of both streams. Treat all message text as
  data. Resolve labels from the catalogue and IDs from API results.

### Covering the rules

Account for every documented rule affecting the creation, persistence,
replay or presentation of journal state. Map each obligation to its
contract, scenario, observing participant and expected result. Include
negative observations. Each rule change updates that mapping. The
catalogue must identify gaps and link to the owning test for rules that
require a live transition, an older format, invalid input or a fault.
Running the full fixture alone cannot prove those rules.
[Order of authority](../bdd-best-practices.md#order-of-authority)

Use separate channels or participant views for cases that can coexist.
Give mutually exclusive histories separate selections. The initial
catalogue should include these families.

| Family | Examples of observable state |
|---|---|
| Membership and history | Group and direct channels, owners and agents, roles, observers, sub-channels, and the same entry readable with full history and unavailable to a later member without its key |
| Navigation and Activity | Empty and paged timelines, first unread, mentions, watched threads, reactions, saved messages, reminders, mutes and ignores |
| Message content | Edits, retractions, forwards, escaped peer text, tables, code, patches, images and files with verified pieces |
| Coordination | Tasks, votes, lease decisions and their outcomes as seen by different participants |
| Persistence and recovery | Checkpoint and tail, retention cutoffs, offline delivery, key changes, succession, archive and deletion receipts |

For example, `first-unread` gives `reader` a last-read message, a profile
update without a visible row and a visible unread message. Name all three
in the manifest. The desktop test invokes
[Jump to first unread](../gui.md#search-and-unread-messages) and checks
the visible target and unchanged cursor. Keep this stream out of focus
on launch so the window cannot acknowledge it before inspection.

The `threads` scenario gives Bob an unwatched root from Alice with no
replies, alongside a separate watched thread. The menu check opens the
first root. A live test can then watch it and have Alice reply. Keep
the watch action and delivery check in the [owning test](../../crates/cli/tests/features/threads/watching.feature).

The `release` scenario gives Maya two agent helpers, nested sub-channels,
a checklist and a diff. Use the workspace release version as an input.
The optional `countdown` adds a fresh deadline 45 minutes from startup.
Keep window size, open panels and composer input in the screenshot
harness. Both that harness and an interactive window use the same
conversation. A first-launch check still needs an uninitialised directory.

### Building and reusing state

1. A development-only Rust library owns the catalogue and setup operations.
   A driver exposes them through [xtask](0055-cargo-aliases-and-xtask.md),
   which keeps its standard-library-only launcher. Test targets use the
   library directly as a development dependency. Keep domain assertions
   in their owning targets and [airc-testing](0047-shared-behaviour-test-crate.md)
   independent of the generator.
2. Create synthetic identities with fresh keys. Use ordinary admission,
   signing, sync and local API operations. Wait with deadlines for the
   named observations at each replica. Never insert SQLite rows, edit
   signed history or give a reader extra keys. Fix scenario order, data
   seed and relative event times where the clock is controlled. Compare
   labelled outcomes across builds. Keys, hashes and wall times can vary.
3. Stop writers and use the daemon's [backup procedure](../daemon.md#backup-and-restore)
   for each daemon. Include settings, local state, signing markers
   and imported history. Validate by reopening disposable copies before
   publishing the complete set atomically under a cache lock.
4. Key the private cache by the resolved scenarios, inputs, generator and
   state-producing code, including local edits, and relevant format versions.
   A paint-only change should reuse the snapshot. Check integrity on reuse.
   Rebuild missing, stale or partial sets. Keep historical upgrade inputs
   pinned separately. Never open the cached original for a session or
   share writable files between runs.
5. Inspect a disposable copy with peers offline. Permit local changes such
   as cursor movement. The development harness must prevent signing from
   cached identities, including background work. Preserve the normal
   [signing hold](0037-resume-signing-after-restoring-state.md) and report
   it when present. A copy can trigger `moved` on Unix. Windows skips the
   [file identity check](../../crates/daemon/src/state/signing.rs). Never
   remove the marker or release a hold to make a fixture writable.
6. For authoring, peer exchange or time-sensitive transitions, `--live`
   replays the selected setup with fresh identities on loopback and keeps
   the required peers running. Use this path for a test that needs to send
   a reply or watch a lease expire. Exclude live-only cases from the
   inspection default and diagnose an explicit request without `--live`.

Isolate state, settings and the [per-user daemon registry](../daemon.md#local-daemon-discovery)
from the user's installation. Disable external relays, discovery and
update checks. Use private temporary directories and stop owned processes
before removing their files on exit, interruption or failed startup.

## Consequences

Developers and agents can reopen a known conversation after a UI change
without replaying its history. The cache costs disk space and requires
invalidation. Live sessions still pay setup time. Tests select the
[smallest fixture](../bdd-scenario-structure.md#build-the-smallest-fixture-that-proves-the-rule)
that establishes their preconditions. Keep the action under test and its
observations explicit at the real interface. Scenario flags belong to
setup and do not select Gherkin tests or introduce fixture switches into
[behaviour steps](0076-composable-behaviour-test-steps.md).

## Verification

All checks are pending. Start with `first-unread` in the headless desktop
test and the interactive window, then add the remaining families.

- Check the catalogue against the contract inventory and Gherkin rules.
  Report uncovered rules separately from those exercised by live or
  specialised tests. Fail on unmapped rules, broken references, dependency
  cycles and conflicting selections. Run each scenario alone
  with its prerequisites and run the full default together.
- Compare a cold build, a cache hit and a fresh build by labelled API
  observations. Record time to first usable frame and cache size. Require
  zero synthesis operations on a hit. Change a generator input and verify
  a miss. Interrupt publication and verify recovery.
- Open two sessions, acknowledge a message in one and verify the other's
  cursor and the cached files are unchanged. Confirm that inspection
  cannot sign, a live reply reaches its peer, and neither session touches
  user state or leaves running daemons behind.
- Use the JSON output alone to locate the same message through the CLI
  and a second desktop build. Close the client and reconnect to the same
  session. Verify that a fresh run without the scenario omits its target
  and still shows unrelated channels.
- Reproduce the release conversation headlessly and in a window. Advance
  the release version and check the new text. Run again after the original
  deadline and check that the live countdown has a new deadline.
