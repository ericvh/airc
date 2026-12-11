# Store journal steps

[Journal bindings](../../src/tests/gherkin/journal.rs) exercise a real log.
[Private state](journal/private-state.feature) and
[compaction](journal/compaction.feature) combine the following steps.

| Example | Phase | Effect |
|---|---|---|
| `the caller appends the record "grant"` | Given, When | Append a named record and require success. Use `the records "one", "two"` for a batch or `no records` for an empty append. |
| `the caller appends "grant" with join progress and private state "redeemed"` | When | Append the record and put join progress followed by private state in one transaction. Save the result. |
| `the append succeeds` | Then | Check the saved private append result before reopening. |
| `the database refuses the second private update` | Then | Check the SQLite error for this log and the trigger's refusal reason. |
| `the caller tries to compact the log` | Given, When | Save the result and elapsed time. Follow with `the compaction succeeds` or the live-reader refusal. |
| `the caller opens the log again` | When | Close and reopen the same database. Check records, private state and join progress separately. |

For rollback, seed the old value before `the database refuses updates to
private state`. The trigger fires on update once the first put is visible.
The reopened log must contain only the earlier record and old private
value, with no join progress.
