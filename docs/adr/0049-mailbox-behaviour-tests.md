# ADR 0049: Migrate mailbox behaviour tests to executable Gherkin

## Status

Proposed. All families in the [decision](#decision) are written, and the
10 tests that it lists are removed from Rust. Later mailbox tests are
[outside this migration](#tests-outside-this-migration).

## Context

The mailbox stores ciphertext for offline members without holding
channel keys. `airc-mailbox` owns its credentials, storage ceiling, and
status file; `airc-cli` hosts the `airc mailbox` process tests.
[Mailbox reference](../mailbox.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained storage credentials, restart, retention, and compaction checks,
and the absence of a key file, a persisted endpoint, and journal
contents. A step can restart the process, check that a file is absent,
and search the journal, so under the
[decision rule](../crate-behaviour-migration.md#decision-rule) those are
not reasons to retain Rust. This ADR replaces that disposition.

The migration started with 10 tests: 4 in `airc-mailbox` and 6 in
`crates/cli/tests/cli/mailbox.rs`. Laid out as Examples rows, they showed
these gaps:

- The ceiling stalls at its maximum and resumes below nine tenths. No
  row checks exactly nine tenths, which stays stalled, or one byte below
  the maximum, which does not stall.
- The status file is refused only for version 2, not for malformed JSON
  or version 0. Key files have no row for an endpoint key of another
  version or an empty authentication key.
- While stalled, retraction and grant entries are stored; revoke, role
  change, and mailbox authorization, which are also control entries,
  have no row.
- The retraction test does not check that the header is kept, which the
  Node feature does.

## Decision

Migrate the mailbox tests into features under
`crates/cli/tests/features/mailbox/` and
`crates/mailbox/tests/features/`. Process scenarios run the real
`airc mailbox` process and reuse the `Mailbox` helper in the `cli`
target of `airc-cli`. Participant steps reuse the Node offline-delivery
wording. The ceiling rule uses the `pub(crate)` `Ceiling`, so its
bindings run in the test module `crates/mailbox/src/storage/behaviour.rs`.

A binding for "the mailbox holds" checks the header and the body, as
the Node step does. The native helper checks only that an entry exists.

| Test | Disposition |
|---|---|
| `mailbox_delivers_across_restarts_with_the_members_offline_in_turn` | Scenario in `offline-delivery.feature`, with the restart keeping the endpoint and no `keys.json`. |
| `mailbox_delivers_to_members_that_require_peer_authentication` | Scenario for members that require peer authentication in `offline-delivery.feature`, and status output modes in `status.feature`. |
| `a_mailbox_at_its_storage_ceiling_serves_held_entries_and_resumes_with_a_higher_one` | Scenario and a control-entry outline in `storage-ceiling.feature`. |
| `mailbox_reports_busy_compaction_and_keeps_its_checkpoint` | Scenario tagged `@unix` in `compaction.feature`. |
| `a_mailbox_discards_the_body_of_a_retracted_message` | Scenario in `retraction.feature`, with the kept header added. |
| `retention_uses_the_grant_epoch_and_fetch_does_not_retain_old_content` | Scenario in `crates/cli/tests/features/channels/retention.feature`; it involves no mailbox. |
| `keys_are_created_once_and_read_back` | Rows of `status.feature` through `airc mailbox status`. |
| `a_key_file_of_another_version_or_length_is_refused` | Outline in `status.feature`: planted file, bytes, and refusal. |
| `a_status_file_of_another_version_is_refused` | Outline in `status.feature`. |
| `the_ceiling_stalls_at_the_maximum_and_resumes_below_nine_tenths` | Outline in `crates/mailbox/tests/features/ceiling.feature`: journal bytes, time, stalled, and recorded time. |

None of these tests stays in Rust. New rows cover the gaps listed in the
context.

### Tests outside this migration

These tests landed after the inventory, or need an external fixture. They
stay in Rust until this ADR classifies them:

- the metrics exporter test in `crates/mailbox/src/metrics.rs`
- the sponsored mailbox tests and the cross-channel revocation test
- the ignored tests that need a relay, an earlier build, or a benchmark run

Start with `offline-delivery.feature`, reusing the Node steps for
authorizing the mailbox, going offline, coming online, and reading
messages. Apply the [BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show what the mailbox holds across restarts, which entries
it stores at its ceiling, and which files it refuses. The process
scenarios add the real process, transport, and files to the participant
journeys that Node features already cover.

`airc-mailbox` gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

`cargo test --locked -p airc-mailbox` and
`cargo test --locked -p airc-cli --test cli mailbox` run the native
baseline. Map each assertion to a scenario observation. Change an
expected held entry and check that the failure names the feature line
and the actual entry. Review each binding against its step text.

The families, their assertion map, and their limits are in the
[mailbox migration record](../crate-behaviour-migration.md#mailbox).
