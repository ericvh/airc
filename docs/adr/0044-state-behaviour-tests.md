# ADR 0044: Migrate state-directory behaviour tests to executable Gherkin

## Status

Accepted on 2026-12-11. The executable features cover state-file
creation, upgrade backups, directory relocation, daemon settings, and
relay options. Two internal checks remain in Rust.
[State features](../../crates/state/tests/features)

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

The native baseline had 18 tests. Laying out their cases as Examples
rows showed these gaps:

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
| `writes_complete_bytes_without_replacing_an_existing_file` | Creation and preservation scenarios in `files/creation.feature` check the binary bytes, the refusal, and the directory contents. |
| `refuses_to_save_through_a_dangling_symlink` | Unix scenario in `files/creation.feature` checks `AlreadyExists`, the link target, and its continued absence. |
| `a_conflicting_backup_blocks_the_upgrade` | Row of the refusal outline in `upgrade/backups.feature`. It checks `AlreadyExists` on the backup path and preserves both files. |
| `an_interrupted_upgrade_reuses_the_original_backup` | The interrupted-upgrade scenario checks that the backup keeps its contents, mode and modification time. |
| `private_file_needs_a_regular_file_of_mode_0600` | Split. Backups that others can read, a symbolic link, and a directory become rows of the backup outline, refused through `replace_upgraded`. `sync_parent` on a relative path stays in Rust: an internal calculation with no caller action and no variants. |
| `a_state_directory_moves_only_to_a_vacant_place` | Scenarios in `directory/relocation.feature` exercise vacant and occupied destinations, missing keys, same location, and a second request after moving. |
| `a_state_directory_stays_while_its_daemon_runs` | Scenario tagged `@unix` in `directory/relocation.feature`. |
| `the_unix_bases_name_the_platform_state_base` | Rust. It compares a constant table with the `etcetera` library's strategy on the host and branches on `cfg!` and the environment; no caller action, and a scenario would restate it. |
| `a_missing_file_gives_the_defaults` | Scenario in `settings/daemon-reading.feature`. |
| `reads_each_form_of_each_key` | Outline and combined documents in `settings/daemon-reading.feature`, including a block-style relay list with direct paths disabled. |
| `refuses_other_versions_keys_and_combinations` | Outline in `settings/daemon-reading.feature` checks each document and reason. Startup also refuses a version 1 document containing `advertise_name` and keeps its bytes without creating a backup. |
| `a_relay_an_earlier_build_started_with_is_reported_not_refused` | Scenario in `settings/daemon-reading.feature`. |
| `saved_settings_read_back` | Outline in `settings/daemon-saving.feature` varies the relays, `direct`, `discover_lan`, and `share_known_peers`. A separate save checks the version and list form of the written file. |
| `advertise_name_reads_back_and_survives_direct_only` | Scenario in `settings/daemon-saving.feature`. |
| `current_daemon_yaml_stays_intact_and_newer_settings_cannot_be_replaced` | Scenario for the kept bytes in `settings/daemon-saving.feature`, and an outline over `load`, `open`, and `save` for version 3 in `settings/daemon-upgrade.feature`. |
| `version_1_upgrades_to_version_2_without_advertising_the_name` | Scenario in `settings/daemon-upgrade.feature`. |
| `relay_flags_take_the_place_of_settings` | Outline in `settings/relay-flags.feature` observes what each input does to the saved options, including `relay` alone and `no_relay` with `relay_only`. |
| `relay_urls_are_http_or_https_with_a_host` | Outline in `settings/relay-flags.feature` includes uppercase scheme, IPv6, user information, surrounding whitespace, and invalid forms. |

The first family is the interrupted upgrade and the conflicting
backup. Upgrade and backup steps share terms with ADRs 0041 and 0042. Apply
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

The native baseline at `02baa8c` passed 18 tests on macOS.
`cargo test --locked -p airc-state` runs the executable features and
the retained checks. These commands select each runner.

```sh
cargo xtask scenario state-backups state_backup
cargo xtask scenario state-backups interrupted_upgrade
cargo xtask scenario state-file-creation state_file_creation
cargo xtask scenario state-relocation state_relocation
cargo xtask scenario state-settings state_settings_reading
cargo xtask scenario state-settings state_settings_saving
cargo xtask scenario state-settings state_settings_upgrade
cargo xtask scenario state-settings state_relay_flags
```

On macOS the relocation scenario exercised the real Unix socket.
The non-Unix fixture uses the daemon lock. The Windows GNU target
type-checks, and the scenario has yet to run on Windows. The migration record links the original observations and mutation
patches.
[State migration record](../crate-behaviour-migration.md#state)
