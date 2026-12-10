# ADR 0044: Migrate state-directory behaviour tests to executable Gherkin

## Status

Proposed. State-directory feature migration is pending.

## Context

`airc-state` owns state paths, file replacement, upgrades and backups,
and daemon settings.
[State crate contract](../../crates/state/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained historical versions, atomic replacement, path and settings
parsing, and backup identity because fixture versions and on-disk
contents are their observations. Under the
[decision rule](../crate-behaviour-migration.md#decision-rule) a step can
write a settings document, compare bytes, and check a backup, so those
are not reasons to retain Rust. This ADR replaces that disposition.

The crate has 16 tests. Laid out as Examples rows, they show these gaps:

- The conflicting-backup test checks only that the upgrade fails, not
  the error.
- No caller-level test refuses a backup that is identical but readable
  by others, or a symbolic link; only the `private_file` predicate is
  tested.
- The settings refusal table has no row for a version 1 file that
  carries the version 2 key `advertise_name`.
- The relay flag table has no row for `relay` without `relay_only`, or
  for `no_relay` with `relay_only`.
- The save round trip varies only `relays`.
- The relay URL table has no row for an uppercase scheme, an IPv6 host,
  user information, or surrounding whitespace.
- Relocation has no test for the non-Unix `daemon.lock` path.

## Decision

Migrate the state tests into features under
`crates/state/tests/features/<subject>/`. Use the normal upgrade,
settings, and relocation code with temporary directories.

`upgrade::replace_upgraded`, `files::private_file`, the settings types,
and the `SettingsFile` trait are public, so their bindings run in an
integration target. `relocate` is private to the private `paths` module,
so relocation bindings run in the crate's own test module, with a runner
there. A relocation that depends on a running daemon uses a real
listener on the state directory's socket and is tagged `@unix`.

| Test | Disposition |
|---|---|
| `a_conflicting_backup_blocks_the_upgrade` | Row of the backup outline in `upgrade/backups.feature`. Add the error. |
| `an_interrupted_upgrade_reuses_the_original_backup` | Row of the backup outline. |
| `private_file_needs_a_regular_file_of_mode_0600` | Split. Backups that others can read, a symbolic link, and a directory become rows of the backup outline, refused through `replace_upgraded`. `sync_parent` on a relative path stays in Rust: an internal calculation with no caller action and no variants. |
| `a_state_directory_moves_only_to_a_vacant_place` | Outline in `directory/relocation.feature`: source, destination, and result. |
| `a_state_directory_stays_while_its_daemon_runs` | Scenario tagged `@unix` in `directory/relocation.feature`. |
| `the_unix_bases_name_the_platform_state_base` | Rust. It compares a constant table with the `etcetera` library's strategy on the host and branches on `cfg!` and the environment; no caller action, and a scenario would restate it. |
| `a_missing_file_gives_the_defaults` | Scenario in `settings/daemon-reading.feature`. |
| `reads_each_form_of_each_key` | Outline in `settings/daemon-reading.feature`: key, written form, and value. |
| `refuses_other_versions_keys_and_combinations` | Outline in `settings/daemon-reading.feature`: document and reason. Add the version 1 row with `advertise_name`. |
| `a_relay_an_earlier_build_started_with_is_reported_not_refused` | Scenario in `settings/daemon-reading.feature`. |
| `saved_settings_read_back` | Outline in `settings/daemon-saving.feature`. Add rows for `direct`, `discover_lan`, and `share_known_peers`. |
| `advertise_name_reads_back_and_survives_direct_only` | Scenario in `settings/daemon-saving.feature`. |
| `current_daemon_yaml_stays_intact_and_newer_settings_cannot_be_replaced` | Scenario for the kept bytes in `settings/daemon-saving.feature`, and an outline over `load`, `open`, and `save` for version 3 in `settings/daemon-upgrade.feature`. |
| `version_1_upgrades_to_version_2_without_advertising_the_name` | Scenario in `settings/daemon-upgrade.feature`. |
| `relay_flags_take_the_place_of_settings` | Outline in `settings/relay-flags.feature`. Add the missing flag combinations. |
| `relay_urls_are_http_or_https_with_a_host` | Outline in `settings/relay-flags.feature`. Add the missing URL forms. |

Start with `upgrade/backups.feature`: the interrupted upgrade that
reuses the original backup and the conflicting backup that blocks it.
Upgrade and backup steps share wording with ADRs 0041 and 0042. Apply
the [BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show which files and settings survive a failed or repeated
operation, and the settings tables show which forms are accepted and
refused. A missing form or combination appears as an absent row.

Two Rust tests remain, for `sync_parent` and the platform state base.
The crate gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching is checked at run time.

## Verification

`cargo test --locked -p airc-state` runs the native baseline: 16 passed.
Map each assertion of the [upgrade](../../crates/state/src/upgrade.rs),
[relocation](../../crates/state/src/paths.rs),
[files](../../crates/state/src/files.rs), and
[settings](../../crates/state/src/settings/daemon.rs) tests to a scenario
observation or a retained test. Select the interrupted upgrade by tag
and check that an incorrect backup expectation fails at the feature
line. Run all state tests. Review each binding against its step text.
