# ADR 0042: Migrate key storage behaviour tests to executable Gherkin

## Status

Proposed. The [key features](../../crates/keys/tests/features) run in the
[crate test module](../../crates/keys/src/tests/behaviour.rs). Only the
concurrent upgrade remains a native test.

## Context

`airc-keys` owns key files, passphrase protection, system credential
storage, and the upgrade of their representations.
[Keys at rest](../daemon.md#keys-at-rest) ·
[Key tests](../../crates/keys/src/lib.rs)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained storage migration, backup identity, key protection, and byte
retention checks because on-disk contents are their observations. Under
the [decision rule](../crate-behaviour-migration.md#decision-rule) a step
can compare file bytes, check a backup, and open keys with given
credentials, so those are not reasons to retain Rust. This ADR replaces
that disposition.

The baseline had 11 tests. Laid out as Examples rows, they show these gaps:

- The post-quantum suite is tested only with passphrase protection, not
  with the credential store, rotation, or the version 2 upgrade.
- No test rotates keys stored in clear.
- The clear-backup cases have no row for a version 2 clear backup moved
  to the credential store.
- Malformed documents are tested through `upgrade` only, not through
  `load` or `public`.
- No test reuses an identical private backup left by an interrupted
  upgrade.

## Decision

Migrate the key tests into features under
`crates/keys/tests/features/<subject>/`. Use temporary key files,
generated test identities, and in-memory credential stores, including
one that refuses a write. `CredentialStore` is `pub(super)`, and the
cheap Argon2 cost that keeps tests fast is set through the private
`Keys::write`. The bindings and runner therefore run in the crate's own
test module.

Secret bytes and passphrases stay in fixtures and out of feature text
and failure output. Cucumber requires the scenario state to implement
`Debug` and can print it for a failed step. The keys scenario state
implements `Debug` by hand and prints only the file version, the sealed
flag and the error discriminant.

| Test | Disposition |
|---|---|
| `historical_keys_open_without_writes_and_upgrade_with_one_backup` | Split. Reading without writes, the upgrade, the private original backup, and a second opening that changes nothing become a scenario in `upgrade/legacy.feature`. Two threads that upgrade at once through a `Barrier` inside `std::thread::scope` stay in Rust: non-linear control. |
| `bad_versions_and_corrupt_legacy_keys_are_left_in_place` | Outline in `upgrade/legacy.feature`: document and error variant. Add `load` and `public` columns. |
| `version_2_keys_in_clear_gain_a_peer_authentication_key_on_upgrade` | Row of the version 2 outline in `upgrade/version-2.feature`, by protection. |
| `version_2_sealed_keys_upgrade_when_opened_with_their_passphrase` | Row of the version 2 outline, with the refused upgrade without a passphrase. |
| `version_2_keys_in_the_credential_store_upgrade_into_a_new_entry` | Row of the version 2 outline. |
| `protection_removes_upgrade_backups_that_hold_secrets_in_clear` | Outline in `protection/clear-backups.feature`; its four cases are rows. |
| `protecting_legacy_keys_seals_the_current_file_and_removes_the_clear_original` | Row of the clear-backup outline; it duplicates one existing case. |
| `protected_keys_open_only_with_their_passphrase` | Scenarios in `protection/passphrase.feature`. |
| `post_quantum_keys_can_be_protected_and_reopened` | Suite column of the protection outline. |
| `moving_secrets_changes_storage_only_after_credential_write` | Scenarios in `credential-store/move.feature`. |
| `rotation_replaces_only_the_peer_authentication_key` | Outline by protection in `rotation/peer-authentication.feature`. Add clear keys. |

Start with `credential-store/move.feature`: the refused credential
write, the unchanged file, and the successful retry. Add opening the
moved identity from the same steps. Upgrade and backup steps share
wording with ADRs 0041 and 0044. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show which operation can fail before the file changes,
which keys prove continuity after reopening, and which protection and
suite combinations are covered. The in-memory credential store
exercises the crate's boundary without an unlocked system credential
service.

One Rust test remains, for the concurrent upgrade. The crate gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching is checked at run time.

## Verification

The macOS baseline on `dbc25d8a` passed 40 scenarios (389 steps) and
the two-writer test. The three production suites now exercise
version 2 upgrades in clear, sealed and credential storage, rotation
through all three modes, and retries of a credential move. A move of a
current file must preserve the original peer authentication key too.
After credential replacement the previous entry is removed only after
directory sync. The in-memory store checks both references. The non-Unix
fallback that keeps the old entry still needs a platform run.

The original 11 tests passed before migration.
The disposition table maps each to its observations. The credential
rollback cases include a conflicting backup and deletion of the new
entry. The upgrade cases also reuse a matching private backup.
`cargo xtask scenario keys move` and `cargo xtask scenario keys protection`
both passed. A deliberately incorrect expectation on the sealed legacy
file reported `sealed` versus `clear` at `clear-backups.feature:29` in
the completion run. With Cucumber verbosity 3 the failure printed the
redacted scenario state. The log contained neither fixture passphrases
nor legacy secret strings.

### Recovery after credential replacement

The [recovery feature](../../crates/keys/tests/features/credential-store/recovery.feature)
covers upgrade and rotation for each suite with two publication outcomes.
When directory sync is unavailable, the operation succeeds. When it fails
after the rename, the caller receives the write error. Both files must
remain usable. The fixture writes real files with a private in-memory
credential store, then supplies the outcome. It restores only the prior
file and opens it again. Version 2 retains the original identity and adds
a peer key. After rotation the prior file must recover its original peer
key and the new file must open a different one.

Before the fix, the injected error left the published file pointing to
a missing credential (`CredentialStore(NoEntry)`). A failed replacement
now checks the visible reference under the key update lock. It removes
the new entry if the file is absent or references something else. If
the file cannot be inspected, it keeps the entry for recovery. This can
leave an unused credential. No file format or public API changed.

On 2026-12-12, `cargo xtask scenario keys recovery` passed 12 scenarios
and 96 steps on macOS. `cargo test --locked -p airc-keys` passed all 52
scenarios (485 steps) and the concurrent upgrade test. The four
[mutation patches](../../crates/keys/tests/mutations) detected incorrect
cleanup before publication, deletion of the published entry on failure,
inversion of the sync condition and premature retirement of the prior
entry. The latter failed all six unavailable-sync cases on rollback.
The Windows GNU test target passed `cargo check`.

The [migration record](../crate-behaviour-migration.md#keys) describes
the fixture limits. On Windows, run the full crate tests so the ordinary
upgrade and rotation scenarios also exercise the native retention path.
A cross-target check cannot establish native filesystem behavior.

For future changes, map each assertion to a scenario observation or the retained test.
Select the credential migration scenario and the protection outline by
tag, then run all key tests. A wrong storage-mode observation must fail
at the feature line and report the mode. Search the failure output, with
Cucumber's most verbose output, for the fixture's secret bytes and
passphrase; neither may appear. Review each binding against its step
text.
