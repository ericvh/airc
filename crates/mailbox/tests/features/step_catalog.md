# Mailbox step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner. Scenarios of the
`airc mailbox` process are in the
[CLI step catalog](../../../cli/tests/features/step_catalog.md).

## Measure the journal against the storage ceiling

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a mailbox with a ceiling of {int} bytes` | [Mailbox](../../src/storage/behaviour.rs) |
| Given | `the mailbox stalled at {int} ms` | [Mailbox](../../src/storage/behaviour.rs) |
| When | `^the mailbox measures a journal of ([0-9]+) bytes(?: with a write-ahead log of ([0-9]+) bytes)? at ([0-9]+) ms$` | [Mailbox](../../src/storage/behaviour.rs) |
| Then | `^the mailbox (stores\|refuses) new entries$` | [Mailbox](../../src/storage/behaviour.rs) |
| Then | `^the status file records a ceiling of ([0-9]+) bytes and (?:no stall\|a stall since ([0-9]+) ms)$` | [Mailbox](../../src/storage/behaviour.rs) |
