# ADR 0045: Migrate runtime behaviour tests to executable Gherkin

## Status

Proposed. The outbox, recording, journal upgrades and rehearsal run through
[Runtime features](../../crates/runtime/tests/features). The overlapping
rehearsal, benchmarks and subsequent lifecycle tests remain in Rust.

## Context

`airc-runtime` owns the outbox, event recording, and journal shared by
the daemon and mailbox. It can exercise send admission, recording,
checkpoint recovery, and journal upgrades through its own interfaces.
[Runtime contract](../../crates/runtime/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained old-journal replay, checkpoint and crash-consistency cases,
and benchmarks because they use exact records and staged replay. Under
the [decision rule](../crate-behaviour-migration.md#decision-rule) a
step can stage a journal, read records, and search files, so those are
not reasons to retain Rust. This ADR replaces that disposition.

The original baseline had 12 tests, including two ignored benchmarks.
The [outbox scenarios](#outbox-evidence) now cover the send timeout,
`PeerOutbox::clear` and a zero limit. Other gaps in the baseline included
branches of `record` through the function itself, the `held / 16` term of
the checkpoint interval, background compaction and retry, and `rehearse`
with no journal or a current one. The upgrade tests covered versions
20–29 but omitted 17, 18 as an upgrade, 19 and the then-current version.

## Decision

Migrate the runtime tests into features under
`crates/runtime/tests/features/<subject>/`. The bindings use the public
API and run in an integration target. The target takes `airc-runtime` as
a development dependency with the `test-utils` feature, as `airc-node`
does, because `fixtures` is compiled only under `cfg(test)` or that
feature. Bindings replace private access as follows: legacy checkpoints
and raw appends through the public `airc_store::Log`, the rehearsal lock
held with `File::try_lock`, and send completion counted in the send
closure.

Recording scenarios drive `driver::record` instead of calling `append`,
`checkpoint_if_due`, and `checkpoint` by hand, so each branch of `record`
is exercised through the function the daemon and mailbox call.

| Test | Disposition |
|---|---|
| `datagrams_over_the_limit_wait_and_are_sent_in_order` | Scenario in `outbox/admission.feature`. |
| `journal_checkpoints_restore_the_node_that_wrote_them` | Scenario in `recording/restart.feature`, driven through `record`. File-size and WAL bounds are observations. |
| `a_retracted_body_leaves_the_journal_at_the_next_checkpoint` | Scenario in `recording/removal.feature`. |
| `queued_moderation_reasons_are_sealed_in_the_journal_its_checkpoints_and_copies` | Scenario in `recording/removal.feature`. Byte searches of the database, WAL, checkpoint, and copy are observations. |
| `previous_migration_journals_keep_checkpoints_and_tail` | Two outlines in `upgrade/history.feature`: history kept for versions 22–29, and a locked migration vote that survives for versions 23–29. The loop is over a fixed list of eight cases. |
| `envelope_17_channel_history_survives_the_version_21_journal_upgrade` | A row of the history outline with an envelope-version observation. |
| `the_previous_journal_keeps_history_and_can_store_a_recovered_contact` | A row of the history outline and an owner-contact scenario. |
| `journal_keeps_what_is_appended_and_refuses_what_it_cannot_read` | Two outlines in `upgrade/refusal.feature` and `recording/record.feature`: record kinds that round-trip, and refused input with its error variant. |
| `stale_rehearsal_directories_are_removed_and_running_ones_kept` | Outline in `upgrade/rehearsal.feature` with rows for an unlocked directory, a directory without a lock file, and a held lock. |
| `overlapping_rehearsals_leave_the_previous_journal_unchanged` | Split. A sequential rehearsal that reports the backup, leaves the journal unchanged, and is followed by an upgrading open becomes a scenario. Two rehearsals released together by a `Barrier` inside `std::thread::scope` stay in Rust: non-linear control. |
| `benchmark_journal_growth` | Rust: measurement. |
| `benchmark_compaction_on_caller_thread` | Rust: measurement. |

New scenarios cover the untested behaviour listed in the context: the
send timeout under a paused Tokio clock, `clear`, a limit of zero, each
branch of `record` including a retention change, both terms of the
checkpoint interval, `rehearse` with no journal and with a current one,
and the missing upgrade rows. Background compaction and its retry need
a reader that blocks compaction; classify those cases when they are
written.

Start with `outbox/admission.feature`. Add a case that completes one
send at a time and checks which datagram starts next, using only the
first scenario's steps. Then migrate recording, upgrade, and rehearsal.
Recording steps reuse the Node vocabulary for creating a channel,
sending, retracting, and setting retention. The Node phrase "restarts
from the journal" restores from stored entries; the runtime binding
restores from a real `Journal`, and the step text says so. Upgrade and
backup steps share wording with ADRs 0041 and 0044. Daemon shutdown and
remote delivery use their owning integration tests. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show the outbox queue while sends are blocked, which
events cause a checkpoint, and which journal versions upgrade. A missing
version or branch appears as an absent row. Crash, disk, and delivery
claims are limited to the observations each fixture makes.

The crate gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires, and the Tokio `test-util` feature for the
paused clock. Step matching is checked at run time.

## Verification

The original `cargo test --locked -p airc-runtime` baseline had 10
passing tests and 2 ignored benchmarks. Map each assertion of the
[outbox](../../crates/runtime/src/driver.rs) and
[journal](../../crates/runtime/src/journal.rs) tests to a scenario
observation or to the retained overlap test. An out-of-order expected
datagram must fail at the queue observation. Run each feature by tag,
then the runtime crate tests. Review each binding against its step text.


## Journal evidence

The [journal runner](../../crates/runtime/tests/behaviour/journal.rs)
drives `record` for ordinary appends, empty events, a retraction and a
retention change. It compares restored state and reads in three rounds.
Two more [recording scenarios](../../crates/runtime/tests/features/journal/recording/record.feature)
exercise mixed batches. SQLite aborts the second insert after an earlier
event committed. The driver reports that fault and reopening recovers
only the earlier renewal. A retention change between chats checkpoints
the entire event. The cutoff and both messages in order survive with an
empty tail. These checks cover statement failure and ordinary reopening.
Power loss during a write needs separate verification.
The interval cases observe the tail immediately before and after the
minimum and proportional boundaries. A SQLite reader pins the WAL during
background compaction. A failed synchronous attempt joins the worker.
After release the recorded evidence is truncation by a background retry.

[History](../../crates/runtime/tests/features/journal/upgrade/history.feature)
uses synthetic checkpoint layouts and a later message for journal versions
17–36. Version 17 uses an inline checkpoint without a row table. Versions
before 32 omit private state. The earlier rows exercise reading older
checkpoint formats with a tail encoded by this build. They are not files
captured from historical binaries. The version 20 case checks owner
recovery and the version 21 case checks envelope versions. Vote locks
round-trip from 23 onward. Separate cases check rejection, backup naming,
unmodified rehearsals, lock handling, moderation notices and retraction.

[Introduction scenarios](0078-private-references-and-introductions.md#verification)
exercise coordinator and recipient rows through conditional updates,
restart, compaction and contact handoff. Both roles can rediscover
their rows after losing their local handles. A copied ciphertext
under another key authenticates for neither role. Select `introduction` for both
roles or `recipient` for the recipient and contact exchange cases.

Run `cargo xtask scenario runtime-journal` or select `record`, `restart`,
`removal`, `history`, `refusal` or `rehearsal`. An incorrect prediction
failed at `rehearsal.feature:10` with the actual `journal.db.v18` name.

## Outbox evidence

The scenarios exercise `PeerOutbox`, the outbox that the daemon and the
mailbox use. They exercised `driver::Outbox` until 2026-12-19, when that
type was found to have no production caller; it was removed and the
scenarios were moved to `PeerOutbox`
([#89](https://github.com/hugoferreira/airc/issues/89)). `SendQueues`
ordering, byte bounds and expiry stay covered by the node's unit tests.

The outbox feature runs eight scenarios and 92 steps on a paused Tokio
clock. Each datagram goes to a peer of its own unless a step names one
peer for all of them, so admission order is queue order. The two-slot
case observes the first two admissions, then the next two and the last
one. Each transport send acknowledges actual completion, and the driver
observes it through `PeerOutbox::completions`, once per ended send. The
one-slot refill case completes the second send first.

The fixture records admission when the driver invokes the transport
factory. This tests dispatch order independently of Tokio's task polling
order. The transport separately signals its first poll and actual
completion. The clear case establishes that the first send is active
before clearing and verifies that it still completes. The deadline
cases observe the active send one clock tick before the deadline and its
cancellation at the deadline. A datagram queued halfway to that deadline
is then admitted, and one queued with the stalled send expires and
counts as dropped. Two cases queue two datagrams to one peer, each of the
bytes a peer may have in flight: the second waits until the first send
finishes, or until it times out. The zero-limit case proves that one
send is admitted and the other waits.

The Runtime catalog groups the 11 registrations by purpose.
`cargo xtask step-usage runtime-outbox` resolves all 92 authored steps.
[Outbox feature](../../crates/runtime/tests/features/outbox/admission.feature) ·
[Runtime step catalog](../../crates/runtime/tests/features/step_catalog.md)

Each outbox mutation failed at the expected feature observation:

| Patch | First failing observation |
|---|---|
| A zero limit without the fallback | First admission of the zero-limit case |
| Aborting active sends during a clear | Completion of the send in flight |
| Doubling the send timeout | Cancellation at the deadline |
| Expiry at twice the send timeout | Admission after the deadline in the expiry case |
| Dropping a timed-out send's byte report | Admission of the peer's second datagram |
| No wake-up when a send ends | Every completion and cancellation observation |

[Outbox mutation patches](../../crates/runtime/tests/mutations)
