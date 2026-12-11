# ADR 0041: Migrate store behaviour tests to executable Gherkin

## Status

Accepted on 2026-12-10. Implemented in
[`crates/store/tests/features`](../../crates/store/tests/features) with
bindings in [`src/tests/gherkin`](../../crates/store/src/tests/gherkin.rs).
The [amendments](#amendments) record where the implementation differs
from the decision as proposed.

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
| `records_are_kept_in_order_across_openings` | Scenarios in `journal/records.feature`: a new log is empty, order across openings, and an outline for an empty record and an empty list. The file mode is a scenario tagged `@unix` in `journal/privacy-and-erasure.feature`, which adds the write-ahead log. |
| `checkpoint_replaces_the_tail_and_survives_a_restart` | Scenario in `journal/checkpoints.feature`. |
| `the_checkpoint_value_is_stored_compressed_and_read_back_exactly` | Outline in `journal/checkpoints.feature`: an empty value, a value of one byte, a value that does not compress, and a value that repeats a short sequence read back exactly. A scenario checks that a repetitive value is stored in fewer bytes than the value. |
| `rows_change_only_where_a_checkpoint_names_them` | Two scenarios in `journal/checkpoints.feature`: the rows a checkpoint names, and key order. |
| `a_transaction_left_open_stores_nothing` | Scenario in `journal/records.feature`. |
| `a_checkpoint_that_does_not_decompress_is_refused` | Scenario in `journal/checkpoints.feature`. |
| `a_reader_can_delay_compaction_without_losing_the_checkpoint` | Split. A rule in `journal/compaction.feature` with two scenarios: compaction fails while a live reader prevents the truncation of the write-ahead log, and it succeeds after the reader stops. A second rule shows that a compaction that succeeds or fails keeps the checkpoint, the rows, and the records. The order of the reader and the checkpoint does not change the result, so the scenarios do not set it. That compaction does not wait for the busy timeout, and restores it, stays in Rust as `compaction_does_not_wait_for_the_busy_timeout_and_restores_it`: the busy timeout is a setting of the private connection that no caller can set. |
| `a_replaced_row_leaves_the_file_after_a_checkpoint_and_compaction` | Split by what holds the body, in `journal/privacy-and-erasure.feature`: a scenario for a record that a checkpoint removes, and an outline for a row that a checkpoint replaces or deletes. The steps look for each part of the body, not for the whole body: a replacement that overwrites part of the body hid the rest from a search for all of it, so the native test passed with `secure_delete` off. |
| `compact_reclaims_pages_after_history_is_discarded` | Scenario in `journal/compaction.feature`. Only the row holds the large value, so the freed pages are those of the deleted row. |
| `a_checkpoint_writes_only_the_rows_it_names` | Rust. Its observation is SQLite's `total_changes()` counter on the private connection: an internal calculation with no caller action, and a scenario would restate it. |
| `an_older_database_is_upgraded_once_and_a_copy_is_kept` | Scenarios in `upgrade/supported-versions.feature`: refused by `open`, the caller's upgrade given the stored contents and its result kept, and no second run. The copy is a scenario in `upgrade/backups.feature`, read without a change to it. |
| `databases_with_rows_are_read_as_they_were` | Two outlines in `upgrade/supported-versions.feature` over versions 18–29, one for reading without a change and one for the upgrade, and an outline in `upgrade/backups.feature` for the copy of each version. Add version 19. |
| `a_stamp_in_an_empty_database_is_respected` | Row of the refusal outline in `upgrade/refused-versions.feature`, for a database without tables. |
| `versions_outside_the_upgrade_range_are_refused` | Rows of the refusal outline. |
| `other_versions_and_other_files_are_refused` | Rows of the refusal outline. |
| `a_failed_upgrade_leaves_the_database_as_it_was` | A scenario in `upgrade/supported-versions.feature` compares the bytes of the database after the failed step. The retry is a scenario in `upgrade/backups.feature`, which continues with the copy that the failed upgrade left. |
| `an_unrelated_backup_cannot_authorize_overwriting_the_original` | Row of the backup outline in `upgrade/backups.feature`. |
| `a_hard_link_is_not_a_journal_backup` | Row of the backup outline. Add rows for an identical private copy, a copy others can read, and a symbolic link. |
| `a_backup_uses_the_exact_unix_path` | Scenario tagged `@linux` in `upgrade/backups.feature`. |

Start with `journal/compaction.feature` and the reader that delays
compaction. Add the checkpoint-reopen case from the same steps. Upgrade
and backup steps share wording with ADRs 0042 and 0044: a file at a
version, the existing file at the backup path, reading without
upgrading, the original left unchanged, and refusal with the found and
supported versions. Apply the [BDD guide](../bdd-best-practices.md) and
the [crate-local migration procedure](../crate-behaviour-migration.md).

## Amendments

Recorded on 2026-12-10, when the migration landed.

- **One runner, in the crate's test module.** A runner reads one feature
  directory, and `journal/` holds scenarios with steps on the private
  connection beside scenarios on the public interface. An integration
  target that read the same directory would find the private steps
  undefined. All bindings therefore run in `src/tests/gherkin.rs`, with
  the runner `tests::gherkin::scenarios`. The bindings that the decision
  assigned to an integration target call only `Log`, `inspect`,
  `read_state_and_tail`, and `copy`; the private connection appears only
  in the steps that name it.
- **Compressed size.** A file-size bound cannot show compression: the
  tables of a new database already take pages. The scenario compares the
  stored length of the checkpoint value with the value written, through
  the private connection, as the native test did.
- **No invented numbers.** The scenarios state no size, count, or
  duration that the rule does not define. Data is described by its role,
  and observations are compared with named earlier ones. The page
  scenario compares the database with its size before the row, and its
  row is larger than that size; a compressed value is smaller than the
  value. The bindings choose the bytes. The refused versions are 16 and
  31, next to the supported range; the native test's 99 is gone.
- **Public vocabulary.** The scenarios use only the terms of the store's
  public documentation and of `docs/vocabulary.md`: the caller, the log,
  records, the tail, the checkpoint, rows, the database at a path, its
  write-ahead log, a live reader, the caller's upgrade, the copy, a
  matching or conflicting copy, readable by the user only. Where a
  scenario needed a term the contract lacked, the rustdoc of `Log::open`
  and `Log::open_upgrading` now states it: who the user is, that the
  write-ahead log of a new database is readable by the user only, and
  what a matching copy is. A test directory, its files, SQLite's
  shared-memory file, and page sizes left the scenarios. The busy
  timeout, which no caller can set, moved to the retained Rust test.
- **Platform tags.** The `@linux` scenario and the `@unix` backup rows
  need the runner to leave out scenarios for other hosts. `airc-testing`
  now does so for `@linux`, `@macos`, `@unix`, and `@windows` on a
  feature, rule, scenario, or examples table; see
  [ADR 0047](0047-shared-behaviour-test-crate.md#amendments).
- **Features by rule.** The features are grouped by the rule they show:
  `journal/records.feature`, `checkpoints.feature`, `compaction.feature`,
  and `privacy-and-erasure.feature`, beside the three upgrade features. A feature
  background or a rule background holds the setup its scenarios share.
  The table above names the final files.
- **Version reads before version 21.** The supported-version outline
  also shows that `read_state_and_tail` refuses versions 18 to 20, a
  case the native test did not run.

## Consequences

The features show when a reader prevents compaction, which rows a
checkpoint changes, and which versions and backups an upgrade accepts.
A missing version or backup kind appears as an absent row.

The busy timeout restoration and the row write count stay in Rust. A
Rust test also observes the v31 migration transaction directly. It checks
that the private table exists inside the step and that rolling back the
step removes it. Opening the upgraded log creates missing tables, so a
check after opening would miss this guarantee. The crate gains
`airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

`cargo test --locked -p airc-store` runs the native baseline: 18 passed
on macOS, with the Linux-only path test excluded. Map each assertion of
the [store tests](../../crates/store/src/tests.rs) to a scenario
observation or a retained test before removing it. Run the compaction
scenario by tag, then all store tests. A deliberately wrong checkpoint
row must fail at the reopened state observation with its exact expected
and actual value. Review each binding against its step text.

Checked when the migration landed, on macOS:

- `cargo test --locked -p airc-store` passes 3 tests: the runner, with
  97 scenarios and 471 steps in 7 features, and the two retained tests
  `compaction_does_not_wait_for_the_busy_timeout_and_restores_it` and
  `a_checkpoint_writes_only_the_rows_it_names`.
- `AIRC_STORE_SCENARIO=compaction cargo test --locked -p airc-store --lib tests::gherkin::scenarios -- --exact`
  runs 1 scenario and 4 steps. `AIRC_STORE_SCENARIO=unix` runs the
  two privacy scenarios, the two `@unix` backup rows, and the copy of a database that others can read. `AIRC_STORE_SCENARIO=linux` fails with
  `no scenario matches`, because the host leaves the `@linux` scenario
  out. That scenario has not run on Linux.
- The expected checkpoint "stale" after a failed compaction failed at
  `tests/features/journal/compaction.feature:34:7` with
  `left: Some("state")` and `right: Some("stale")`.
- Each scenario fails when the behaviour it names is taken out of the
  store. 38 changes, one behaviour each, are listed in
  [the migration record](../crate-behaviour-migration.md#store). The
  check found one test that could not fail: a hard link at the copy path
  was refused for the mode of the fixture, not because it is the database
  itself. The fixtures now write the database with mode 0600. Compression
  cannot be taken out without breaking the reading of the value, so the
  compressed-value scenario has no such check.
- Each assertion of the native tests maps to a scenario observation or
  to a retained test; the map is in
  [the migration record](../crate-behaviour-migration.md#store).
