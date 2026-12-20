# ADR 0050: Migrate command-line behaviour tests to executable Gherkin

## Status

Proposed. The CLI runner covers [thread watching](../../crates/cli/tests/features/threads/watching.feature),
[chat ignores](../../crates/cli/tests/features/ignores/private-chat.feature),
[compact key sharing](../../crates/cli/tests/features/compact/key-sharing.feature)
and [channel membership](../../crates/cli/tests/features/channels/membership.feature).
The remaining command tests are not yet migrated.

## Context

`airc-cli` builds the `airc` executable. Its process tests run the built
executable against real daemons and check exit status, the JSON success
flag, standard output, and standard error. Its unit tests cover time
parsing, output escaping, update detection, logging filters, and launchd
definitions. The thread-watch feature already runs this way.
[Command-line crate contract](../../crates/cli/AGENTS.md) ·
[Thread-watch feature](../../crates/cli/tests/features/threads/watching.feature)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained the conversation, membership, coordination, and command-contract
tests because they bind tokens, keys, votes, IDs, and error codes across
calls and observe exact streams, statuses, files, old clients, and
platform operations. A step can remember a value under a name and use it
in a later command, and a binding can check every stream and status, so
under the [decision rule](../crate-behaviour-migration.md#decision-rule)
those are not reasons to retain Rust. This ADR replaces those
dispositions. [ADR 0048](0048-mcp-behaviour-tests.md) owns the MCP tests
and [ADR 0049](0049-mailbox-behaviour-tests.md) the mailbox tests.

The initial assessment covered 126 tests: 64 conversation, membership, coordination,
identity, and recovery process tests; 45 command-contract and service
process tests; and 17 unit tests. Laid out as Examples rows, they show
these gaps and defects:

- The escaping properties `a_field_is_inert_and_reversible` and
  `printable_text_is_inert` use `any::<String>()`. In proptest 1.12 that
  strategy excludes control and format characters, so the properties
  never generate tab, newline, escape, or the directional and invisible
  characters that `airc_proto::text` lists. The fixed escaping rows
  contain no format character either. No test exercises those
  characters.
- Many error checks keep the error code and drop the exit status.
- Commands refused to a sub-identity differ between `--as` and the
  helper relay, and neither path has rows for the other's commands.
- Role refusals cover writers for five actions and operators for three;
  readers have no row.
- Quiet, text, and empty-list plain forms are checked for a few commands
  each. Idempotency keys have no row for quorum, task progress, result,
  cancel, cards, forge, grants, revokes, or saved messages, and no test
  reuses a key with different arguments.
- Limits are checked only on the refused side: no row checks the
  largest accepted name, status, avatar, history limit, radius, or part
  size.
- Usage errors disagree on standard output: `--plain --json` writes a
  JSON error, a missing argument writes nothing. Range errors appear as
  `invalid_argument` with status 1 or a usage error with status 2.
- Settings rows cover relays and direct connections only, and update
  rows cover only the `other` installation.

## Decision

Migrate the command-line tests into features under
`crates/cli/tests/features/<subject>/`. Process scenarios run the built
`airc` executable through the existing `Party` and process helpers.

Shared process steps check what the native tests check:

- "the command succeeds" checks exit status 0, `ok: true`, one JSON line,
  and empty standard error;
- "the command fails with `<code>` and exit status `<n>`" checks the
  code, the status, the message, and the `retryable` flag;
- a step remembers a result field under a name, and later commands use
  it;
- text, plain, and quiet forms are step variants;
- a bounded wait names its limit, as in "within 10 seconds".

Platform and build guards become tags: `@unix`, `@macos`, `@not_macos`,
`@test_build`, `@multicast`, `@previous_build`, and `@login_session`.
The CLI runner skips `@login_session` when no launchd login session is
present, through a scenario predicate that this migration adds to
`airc_testing::Features`; `airc-testing` holds no knowledge of the tag. Unit-level bindings run in the crate's own test
module, with a runner there.

Five tests drive the daemon's local API or a raw socket for their main
observation. Their scenarios run `airc` instead, or move to
[ADR 0043](0043-daemon-behaviour-tests.md) where `airc` has no
equivalent command.

| Source | Disposition |
|---|---|
| `tests/cli/activity.rs`, `conversations.rs`, `forward.rs`, `revisions.rs`, `later.rs`, `attachments.rs` | Scenarios in `activity/`, `messages/`, and `threads/watching.feature`. Where a Node feature states the same rule, the scenario reuses its wording and adds the command-line observations. |
| `tests/cli/channels.rs`, `peer_auth.rs`, `post_quantum.rs`, `profile.rs`, `rotation.rs`, `signing.rs` | Scenarios and outlines in `channels/`, `peers/authentication.feature`, `identities/suites.feature`, `profile/`, `identities/rotation.feature`, and `daemon/signing-hold.feature`. |
| `tests/cli/identities.rs`, `helper_connections.rs` | Scenarios in `identities/` and `helpers/relay.feature`, except one test below. |
| `helper_connections.rs`: `removal_ends_the_relay_even_when_the_helper_leaves_output_unread` | Rust: non-linear control. It runs `relay_helper` in a task with a one-byte unread output while a revoke runs, which the executable cannot reproduce through a pipe. |
| `tests/cli/coordination.rs`, `quorum.rs`, `recovery.rs` | Scenarios in `coordination/` and `recovery/`, one per phase of the long recovery tests. The two agent scripts that run together become one step. |
| `tests/cli/names.rs` | Scenarios in `peers/names.feature`, except one split. |
| `names.rs`: `a_name_frame_arriving_and_expiring_moves_the_change_counter` | Split. A name frame that names the peer and moves the change counter becomes a scenario. Expiry stays in Rust: non-linear control. The loop branches on whether the counter moved for this frame or another reason. |
| `tests/cli/batch.rs`, `output.rs` | Outlines in `batch/records.feature`, `messages/read-budget.feature`, `output/plain-fields.feature`, `output/text-continuation.feature`, and `output/usage.feature`. |
| `output.rs`: `the_schema_matches_its_fixture_and_names_every_operation` | Split. Plain `schema` printing the same document becomes a scenario. The snapshot and its check that every operation has a result type stay in Rust: a scenario would restate the snapshot. |
| `tests/cli/discovery.rs`, `versions.rs` | Scenarios in `peers/discovery.feature`, `peers/version-notices.feature`, and `compatibility/previous-builds.feature`. A wire peer is part of the scenario state. |
| `tests/cli/program.rs`, `runtime.rs`, `update.rs` | Scenarios and outlines in `daemon/`, `update/check.feature`, with background commands as explicit steps. |
| `tests/service.rs`, `settings.rs`, `skills.rs` | Scenarios and outlines in `service/`, `state/default-directory.feature`, `daemon/settings.feature`, and `skills/`, except one test below. |
| `skills.rs`: `concurrent_codex_installers_keep_the_skill_and_server_on_the_same_directory` | Rust: non-linear control. Two installers race in `std::thread::scope` and the test branches on which one won. |
| `src/output.rs`: `times_are_utc` | Outline in a unit-level `time-values.feature`. |
| `src/output.rs`: the three escaping properties | Split. Fixed escaping rows become outlines. The properties stay in Rust: generated cases. Their strategy changes to generate every `char`, including control and format characters. |
| `src/args.rs`, `src/commands/update.rs`, `src/commands/mod.rs` | Outlines in unit-level `time-values.feature`, `update-installation.feature`, and `log-filter.feature`. |
| `src/service/launchd.rs`, 5 tests | Outlines with document strings in `launchd-definition.feature`. |
| `src/service/launchd.rs`: `hashes_stably` | Rust: an internal hash with no reader and no variants. The stable label per state directory is a row of the service feature. |

New rows cover the gaps listed in the context.

Start with the shared process steps and `channels/membership.feature`.
Add a second scenario from the same steps. Reuse the Node wording for
channel, membership, moderation, coordination, and recovery actions and
the existing thread-watch steps. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show each command's forms, errors, and exit statuses next
to the participant journey. A missing form, role, limit, or error
appears as an absent row. Remembered values replace Rust variables that
carry tokens and IDs between commands.

Three Rust tests remain: two for non-linear control and one hash.
Five split checks remain beside their scenarios: name-frame expiry, the
schema snapshot check, and the three escaping properties. Step matching is checked at run time.

## Verification

`cargo test --locked -p airc-cli` runs the native baseline. Map each
assertion to a scenario observation or a retained test. Change an
expected error code and exit status and check that the failure names the
feature line, the command, and the actual reply. Check that every
process scenario observes exit status and standard error. Review each
binding against its step text.
