# Store step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Store journal steps

[Journal bindings](../../src/tests/gherkin/journal.rs) exercise a real log.
[Private state](journal/private-state.feature) and
[compaction](journal/compaction.feature) combine the following steps.

| Example | Phase | Effect |
|---|---|---|
| `the caller appends the record "grant"` | Given, When | Append a named record and require success. Use `the records "one", "two"` for a batch or `no records` for an empty append. |
| `the caller appends "grant" with join progress and private state "redeemed"` | When | Append the record and put join progress followed by private state in one transaction. Save the result. |
| `the append succeeds` | Then | Check the saved private append result before reopening. |
| `the append is refused by the second private update` | Then | Check the SQLite error for this log and the trigger's refusal reason. |
| `the caller tries to compact the log` | Given, When | Save the result. Follow with `the compaction succeeds` or `the compaction is blocked by a live reader`. |
| `the caller opens the log again` | Given, When | Close and reopen the same database. Check records, private state and join progress separately. |

For rollback, seed the old value before `the database refuses updates to
private state`. The trigger fires on update once the first put is visible.
The reopened log must contain only the earlier record and old private
value, with no join progress.

Use `the caller writes the checkpoint "state" with these row changes:`
with a table headed `Change`, `Key`, `Value`. Use `put` to insert or
replace a row. Use `delete` with a blank value to remove it. The
[erasure examples](journal/privacy-and-erasure.feature) use both operations
on the same key. The [compaction examples](journal/compaction.feature)
use the same deletion to check the database size.

## Create, open, and inspect databases

For version 17, give the checkpoint and records. For later versions,
include a row between them. To test a backup from a different source,
create a second named database and put its matching copy at the first
database's backup path. See [upgrade backups](upgrade/backups.feature).

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a database of version (\d+)(?: at "([^"]+)")? with the checkpoint "([^"]*)"(?:, the row "([^"]+)" with the value "([^"]*)",)? and (the records? .+)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^a database of version (\d+) (?:without tables\|with the layout of version (17\|30\|31\|32))$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^(a path without a file\|an empty file\|a file that is not a database)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^a directory at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given, When | `^the caller (opens\|upgrades) (a new log\|the log(?: again)?)(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| When | `^a reader reads the (version\|checkpoint state and records)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^(the reader gets\|the caller's upgrade got) the checkpoint "([^"]*)" and (the records? .+?)(?: in order)?$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the database(?: at "([^"]+)")? has version (\d+)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the database of version 17 at "([^"]+)" has the checkpoint "([^"]*)" and (the records? .+)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the store refuses version (\d+) and gives the current version (\d+)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `the store refuses the file because it is not a database` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `the store finds no version` | [Store](../../src/tests/gherkin/upgrade.rs) |

## Append records and private state atomically

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^the caller appends (no records\|the records? "[^"]*"(?:, "[^"]*")*)$` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the caller writes "([^"]+)" expecting (?:no private state\|private state "([^"]+)")$` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `the caller saves private keys of different widths out of order` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `two private keys fit the first page and one remains on the next` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `the caller records a block` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the caller attempts a guarded (insert\|update\|retry)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the conditional write (succeeds\|is stale)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `^the private state holds "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `the database refuses updates to private state` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the caller appends "([^"]+)" with join progress and private state "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the caller appends the record "([^"]+)" with these row changes:$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the append (succeeds\|is refused by the second private update)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the log gives (?:(the private state\|join progress) "([^"]+)"\|no join progress)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^a read of the closed journal gives (?:(the private state\|join progress) "([^"]+)"\|no join progress)$` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the process stops before the end of an append that wrote (the records? .+)$` | [Store](../../src/tests/gherkin/journal.rs) |

## Write and read checkpoints, rows, and records

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a (record\|row) of the log holds a body$` | [Store](../../src/tests/gherkin/journal.rs) |
| Given, When | `^the caller writes the checkpoint ("[^"]*"\|with (?:incompressible\|repeating\|slightly repeating) data)(?: of the compression threshold( - 1)? bytes)?( with these row changes:)?$` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `the caller has a row reader of the log` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `^the row reader reads the row "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the row reader gives (no row\|"[^"]*")$` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `a row of the log holds a value of several pages` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `the stored checkpoint value of the log does not decompress` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `the stored checkpoint value of the log has an encoding the store does not know` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the store refuses to open the log because it is damaged` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the log has no checkpoint, no rows, and no records` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the log gives the checkpoint ("[^"]*"\|value that the caller wrote)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `^the log gives (no records\|the records? .+?)(?: in order)?$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the log gives these rows:` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the database stores the checkpoint value in fewer bytes than the value` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the database stores the checkpoint value as it is` | [Store](../../src/tests/gherkin/journal.rs) |

## Compact the database and verify physical effects

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the caller tries to compact the log` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `a reader is reading the log` | [Store](../../src/tests/gherkin/journal.rs) |
| When | `the reader stops reading the log` | [Store](../../src/tests/gherkin/journal.rs) |
| Given, Then | `^the compaction (succeeds\|is blocked by a live reader)$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `no part of the body is in the database or in its write-ahead log` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the database is not larger than the compacted database was without the row` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `the write-ahead log of the database is empty` | [Store](../../src/tests/gherkin/journal.rs) |

## Prepare, reuse, and reject upgrade backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the database at "([^"]+)" has private state "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^a (matching copy of\|hard link to\|copy with another version of\|publicly readable copy of\|symbolic link to a matching copy of) "([^"]+)" is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^an interrupted upgrade of "([^"]+)" left its copy at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `the store makes no copy` | [Store](../../src/tests/gherkin/upgrade.rs) |

## Run upgrades and check their inputs or outcomes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the caller's upgrade returns the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Given | `^the caller's upgrade fails with "([^"]*)"$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^(?:the (?:file\|database)(?: at "([^"]+)")? is unchanged\|the store makes no file)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the directory at "([^"]+)" is empty$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the store refuses the upgrade from version (\d+) (?:with "([^"]+)"\|because "([^"]+)" is a conflicting copy)$` | [Store](../../src/tests/gherkin/upgrade.rs) |
| Then | `^the caller's upgrade (?:ran for version (\d+) only\|did not run)$` | [Store](../../src/tests/gherkin/upgrade.rs) |

## Check file access and permissions

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the (write-ahead log of the )?database(?: at "([^"]+)")? is readable by the user only$` | [Store](../../src/tests/gherkin/journal.rs) |
| Then | `others can read the database` | [Store](../../src/tests/gherkin/journal.rs) |
| Given | `^others can read the database(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs) |
