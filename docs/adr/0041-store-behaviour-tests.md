# ADR 0041: Migrate store behaviour tests to executable Gherkin

## Status

Proposed. Store feature migration is pending.

## Context

`airc-store` owns an opaque checkpoint, keyed rows, and an append-only
tail in SQLite. Its native tests exercise the order of reads, writes,
upgrades, and compaction against real database files.
[Store contract](../../crates/store/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained the store tests because fixture versions and on-disk contents
are their observations. Under the
[decision rule](../crate-behaviour-migration.md#decision-rule) a step can
stage a database at a given version, compare bytes, and search the
database and WAL files, so those are not reasons to retain Rust. This
ADR replaces that disposition.

The crate has 19 tests. Laid out as Examples rows, they show these gaps:

- The supported-version matrix omits version 19, which `open_upgrading`
  accepts.
- No test reuses an identical private backup left by an interrupted
  upgrade, although `backup.rs` has that branch.
- No test refuses an identical backup that other users can read or that
  is a symbolic link.
- The failed-upgrade test covers version 17 only and does not check
  whether `journal.db.v17` exists after the failure.

## Decision

Migrate the store tests into features under
`crates/store/tests/features/<subject>/`. Use real temporary SQLite
databases. A reader that delays compaction holds a real SQLite snapshot.
Keep records opaque and name the writer, reader, checkpoint, and records
where they determine the result.

Scenarios that stop a writer between insert and commit, corrupt a stored
checkpoint, or set the busy timeout use the private `Log::connection`.
Their bindings run in the crate's own test module, with a runner there.
The other bindings use the public `Log`, `inspect`, and
`read_state_and_tail` and run in an integration target. Version fixtures
need only `rusqlite` and `zstd` on the file.

| Test | Disposition |
|---|---|
| `records_are_kept_in_order_across_openings` | Scenario in `journal/append-and-reopen.feature`. |
| `checkpoint_replaces_the_tail_and_survives_a_restart` | Scenario in `journal/append-and-reopen.feature`. |
| `the_checkpoint_value_is_stored_compressed_and_read_back_exactly` | Outline in `journal/append-and-reopen.feature`: empty, one-byte, random, and repetitive values read back exactly. A repetitive value leaves the database file smaller than a tenth of its size. |
| `rows_change_only_where_a_checkpoint_names_them` | Scenario with row tables in `journal/rows.feature`. |
| `a_transaction_left_open_stores_nothing` | Scenario in `journal/interruption.feature`. |
| `a_checkpoint_that_does_not_decompress_is_refused` | Scenario in `journal/interruption.feature`. |
| `a_reader_can_delay_compaction_without_losing_the_checkpoint` | Split. The reader, the busy refusal before half the busy timeout, the release, the retry, and the reopened state become a scenario in `journal/interruption.feature`. The restored `busy_timeout` pragma stays in Rust: an internal connection setting with no caller action and no variants. |
| `a_replaced_row_leaves_the_file_after_a_checkpoint_and_compaction` | Scenario in `journal/erasure.feature`. |
| `compact_reclaims_pages_after_history_is_discarded` | Scenario in `journal/erasure.feature`. |
| `a_checkpoint_writes_only_the_rows_it_names` | Rust. Its observation is SQLite's `total_changes()` counter on the private connection: an internal calculation with no caller action, and a scenario would restate it. |
| `an_older_database_is_upgraded_once_and_a_copy_is_kept` | Scenarios in `upgrade/supported-versions.feature`: refused by `open`, upgraded once, and the backup is the private original. |
| `databases_with_rows_are_read_as_they_were` | Outline in `upgrade/supported-versions.feature` over versions 18–29, with a column for read-only reading. Add version 19. |
| `a_stamp_in_an_empty_database_is_respected` | Row of the refusal outline in `upgrade/refused-versions.feature`. |
| `versions_outside_the_upgrade_range_are_refused` | Rows of the refusal outline. |
| `other_versions_and_other_files_are_refused` | Rows of the refusal outline. |
| `a_failed_upgrade_leaves_the_database_as_it_was` | Scenario in `upgrade/backups.feature`. Add the backup observation. |
| `an_unrelated_backup_cannot_authorize_overwriting_the_original` | Row of the backup outline in `upgrade/backups.feature`. |
| `a_hard_link_is_not_a_journal_backup` | Row of the backup outline. Add rows for an identical private copy, a copy others can read, and a symbolic link. |
| `a_backup_uses_the_exact_unix_path` | Scenario tagged `@linux` in `upgrade/backups.feature`. |

Start with `journal/interruption.feature` and the reader that delays
compaction. Add the checkpoint-reopen case from the same steps. Upgrade
and backup steps share wording with ADRs 0042 and 0044: a file at a
version, the existing file at the backup path, reading without
upgrading, the original left unchanged, and refusal with the found and
supported versions. Apply the [BDD guide](../bdd-best-practices.md) and
the [crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show when a reader prevents compaction, which rows a
checkpoint changes, and which versions and backups an upgrade accepts.
A missing version or backup kind appears as an absent row.

Two Rust tests remain, for the busy timeout restoration and the row
write count. The crate gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching is checked at run time.

## Verification

`cargo test --locked -p airc-store` runs the native baseline: 18 passed
on macOS, with the Linux-only path test excluded. Map each assertion of
the [store tests](../../crates/store/src/tests.rs) to a scenario
observation or a retained test before removing it. Run the compaction
scenario by tag, then all store tests. A deliberately wrong checkpoint
row must fail at the reopened state observation with its exact expected
and actual value. Review each binding against its step text.
