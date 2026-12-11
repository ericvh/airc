# Store step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Create, open, and inspect databases

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the caller opens a new log` | [Store](../../src/tests/gherkin/journal.rs#L73) |
| Given, When | `the caller opens the log again` | [Store](../../src/tests/gherkin/journal.rs#L82) |
| Given | `^a database of version 17(?: at "([^"]+)")? with (no checkpoint\|the checkpoint "[^"]*") and (no records\|the records? .+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L152) |
| Given | `^a database of version (\d+)(?: at "([^"]+)")? with the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L164) |
| Given | `^a database of version (\d+) without tables(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L191) |
| Given | `^a database of version (\d+) with the layout of version (17\|30\|31\|32)(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L198) |
| Given | `^a file that is not a database(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L214) |
| Given | `^an empty file(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L225) |
| Given | `^(?:no file at "([^"]+)"\|a path without a file)$` | [Store](../../src/tests/gherkin/upgrade.rs#L232) |
| Given | `^a directory at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L239) |
| When | `^the caller opens the log(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L333) |
| When | `^a reader reads the version(?: of "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L344) |
| When | `^a reader reads the checkpoint state and records(?: of "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L349) |
| Then | `^the reader gets the checkpoint "([^"]*)" and (the records? .+?)(?: in order)?$` | [Store](../../src/tests/gherkin/upgrade.rs#L355) |
| Then | `^the database(?: at "([^"]+)")? has version (\d+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L373) |
| Then | `^the database of version 17 at "([^"]+)" has the checkpoint "([^"]*)" and (the records? .+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L380) |
| Then | `^the store refuses version (\d+) and gives the current version (\d+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L448) |
| Then | `the store refuses the file because it is not a database` | [Store](../../src/tests/gherkin/upgrade.rs#L463) |
| Then | `the store finds no version` | [Store](../../src/tests/gherkin/upgrade.rs#L473) |

## Append records and private state atomically

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^the caller appends (no records\|the records? "[^"]*"(?:, "[^"]*")*)$` | [Store](../../src/tests/gherkin/journal.rs#L88) |
| Given, When | `the caller appends a record` | [Store](../../src/tests/gherkin/journal.rs#L98) |
| Given | `^the private state holds "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs#L104) |
| Given | `the database refuses updates to private state` | [Store](../../src/tests/gherkin/journal.rs#L111) |
| When | `^the caller successfully appends "([^"]+)" with private state "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs#L123) |
| When | `^the caller unsuccessfully appends "([^"]+)" with private state "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs#L136) |
| Then | `^the log gives the private state "([^"]+)"$` | [Store](../../src/tests/gherkin/journal.rs#L153) |
| Then | `the log gives the join progress` | [Store](../../src/tests/gherkin/journal.rs#L161) |
| Then | `the log gives no join progress` | [Store](../../src/tests/gherkin/journal.rs#L169) |
| When | `^the process stops before the end of an append that wrote (the records? .+)$` | [Store](../../src/tests/gherkin/journal.rs#L331) |

## Write and read checkpoints, rows, and records

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a record of the log holds a body` | [Store](../../src/tests/gherkin/journal.rs#L186) |
| Given | `a row of the log holds a body` | [Store](../../src/tests/gherkin/journal.rs#L193) |
| When | `the caller writes a checkpoint` | [Store](../../src/tests/gherkin/journal.rs#L203) |
| When | `^the caller writes a checkpoint that (deletes\|replaces the value of) the row$` | [Store](../../src/tests/gherkin/journal.rs#L208) |
| Given, When | `^the caller writes the checkpoint "([^"]*)"$` | [Store](../../src/tests/gherkin/journal.rs#L217) |
| Given, When | `^the caller writes (?:a checkpoint\|the checkpoint "([^"]*)") with these row changes:$` | [Store](../../src/tests/gherkin/journal.rs#L224) |
| When | `^the caller writes (an empty checkpoint value\|a checkpoint value of one byte\|a checkpoint value that does not compress\|a long checkpoint value that repeats a short sequence)$` | [Store](../../src/tests/gherkin/journal.rs#L246) |
| Given | `a row of the log holds a value of several pages` | [Store](../../src/tests/gherkin/journal.rs#L255) |
| Given | `the stored checkpoint value of the log does not decompress` | [Store](../../src/tests/gherkin/journal.rs#L345) |
| Then | `the store refuses to open the log because it is damaged` | [Store](../../src/tests/gherkin/journal.rs#L357) |
| Then | `the log has no checkpoint, no rows, and no records` | [Store](../../src/tests/gherkin/journal.rs#L367) |
| Then | `^the log gives the checkpoint "([^"]*)"$` | [Store](../../src/tests/gherkin/journal.rs#L372) |
| Then | `the log gives the checkpoint value that the caller wrote` | [Store](../../src/tests/gherkin/journal.rs#L382) |
| Then | `^the log gives (no records\|the records? .+?)(?: in order)?$` | [Store](../../src/tests/gherkin/journal.rs#L394) |
| Then | `the log gives these rows:` | [Store](../../src/tests/gherkin/journal.rs#L406) |
| Then | `the database stores the checkpoint value in fewer bytes than the value` | [Store](../../src/tests/gherkin/journal.rs#L420) |

## Compact the database and verify physical effects

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the caller compacts the log` | [Store](../../src/tests/gherkin/journal.rs#L275) |
| Given, When | `the caller tries to compact the log` | [Store](../../src/tests/gherkin/journal.rs#L281) |
| Given | `a reader is reading the log` | [Store](../../src/tests/gherkin/journal.rs#L289) |
| When | `the reader stops reading the log` | [Store](../../src/tests/gherkin/journal.rs#L301) |
| Then | `the compaction succeeds` | [Store](../../src/tests/gherkin/journal.rs#L307) |
| Given, Then | `the store refuses compaction because a live reader prevents the truncation of the write-ahead log` | [Store](../../src/tests/gherkin/journal.rs#L313) |
| Then | `no part of the body is in the database or in its write-ahead log` | [Store](../../src/tests/gherkin/journal.rs#L456) |
| Then | `the database is not larger than the compacted database was without the row` | [Store](../../src/tests/gherkin/journal.rs#L471) |
| Then | `the write-ahead log of the database is empty` | [Store](../../src/tests/gherkin/journal.rs#L481) |

## Prepare, reuse, and reject upgrade backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a copy of another database of version 17 is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L244) |
| Given | `^a copy of "([^"]+)" with another version is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L253) |
| Given | `^a hard link to "([^"]+)" is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L262) |
| Given | `^a matching copy of "([^"]+)" is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L269) |
| Given | `^a copy of "([^"]+)" that others can read is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L277) |
| Given | `^a symbolic link to a matching copy of "([^"]+)" is at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L287) |
| Given | `^an interrupted upgrade of "([^"]+)" left its copy at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L314) |
| Then | `^the store refuses the upgrade from version (\d+) because "([^"]+)" is a conflicting copy$` | [Store](../../src/tests/gherkin/upgrade.rs#L492) |
| Then | `the store makes no copy` | [Store](../../src/tests/gherkin/upgrade.rs#L530) |

## Run upgrades and check their inputs or outcomes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the caller's upgrade returns the checkpoint "([^"]*)", the row "([^"]*)" with the value "([^"]*)", and (the records .+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L296) |
| Given | `^the caller's upgrade fails with "([^"]*)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L307) |
| Given, When | `^the caller upgrades the log(?: at "([^"]+)")?$` | [Store](../../src/tests/gherkin/upgrade.rs#L338) |
| Then | `^(?:the (?:file\|database)(?: at "([^"]+)")? is unchanged\|the store makes no file)$` | [Store](../../src/tests/gherkin/upgrade.rs#L415) |
| Then | `^the directory at "([^"]+)" is empty$` | [Store](../../src/tests/gherkin/upgrade.rs#L438) |
| Then | `^the store refuses the upgrade from version (\d+) with "([^"]*)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L482) |
| Then | `^the caller's upgrade ran for version (\d+) only$` | [Store](../../src/tests/gherkin/upgrade.rs#L503) |
| Then | `the caller's upgrade did not run` | [Store](../../src/tests/gherkin/upgrade.rs#L509) |
| Then | `^the caller's upgrade got the checkpoint "([^"]*)" and (the records? .+)$` | [Store](../../src/tests/gherkin/upgrade.rs#L518) |

## Check file access and permissions

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the database at "([^"]+)" is readable by the user only$` | [Store](../../src/tests/gherkin/journal.rs#L500) |
| Then | `the database is readable by the user only` | [Store](../../src/tests/gherkin/journal.rs#L505) |
| Then | `the write-ahead log of the database is readable by the user only` | [Store](../../src/tests/gherkin/journal.rs#L510) |
| Given | `a database that others can read` | [Store](../../src/tests/gherkin/journal.rs#L520) |
| Then | `others can read the database` | [Store](../../src/tests/gherkin/journal.rs#L531) |
| Given | `^others can read the database at "([^"]+)"$` | [Store](../../src/tests/gherkin/upgrade.rs#L541) |
