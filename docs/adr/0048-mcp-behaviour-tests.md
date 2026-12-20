# ADR 0048: Migrate MCP behaviour tests to executable Gherkin

## Status

Proposed. MCP feature migration is pending.

## Context

`airc mcp` serves the local API to an agent over stdio as JSON-RPC.
`airc-mcp` maps tools to requests; `airc-cli` hosts the server and its
process tests.
[MCP reference](../mcp.md) ·
[MCP crate contract](../../crates/mcp/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained the stdio task exchange, shared connections, cancellation,
concurrent waits, provenance, and errors because the harness correlates
each response by its JSON-RPC ID. A step can name a request and the
binding can resolve its response by ID, so under the
[decision rule](../crate-behaviour-migration.md#decision-rule) that is
not a reason to retain Rust. This ADR replaces that disposition.
[ADR 0040](0040-integration-behaviour-tests.md) migrates the task
exchange first; this ADR owns the other MCP tests and the families that
the task-exchange test also covers.

There are 15 tests: 4 in `crates/mcp/src/lib.rs` and 11 in
`crates/cli/tests/mcp.rs`. Laid out as Examples rows, they show these
gaps:

- The provenance table has 8 rows. About 25 tools return peer text;
  timeline, thread, revisions, search, mentions, activity, later, card,
  participant, and votes have no notice row.
- Helper confinement has no row for history, timeline, thread, react,
  edit, retract, sub-channels, requests, tasks, cards, contracts,
  grant, revoke, or leave against an outside channel, and no write
  refusal for `set_mailbox`, `grant`, `revoke`, `change_member_role`, or
  `set_channel_forge`.
- Idempotent retry is checked for seven tools. `set_retention` sends a
  key without a repeat check, and progress, send, react, edit, retract,
  forward, direct messages, cards, contracts, and votes have no row.
- No test checks that a cancelled request gets no answer.
- The version-check rule has no row for an I/O error.

## Decision

Migrate the MCP tests into features under
`crates/cli/tests/features/mcp/`. Scenarios run real `airc mcp`
processes over stdio through the existing `Mcp` client and
`common::Party`. A step names each request, such as `W1`, and the
binding resolves its response by JSON-RPC ID. Bindings run in the `mcp`
test target of `airc-cli`. The version-check rule uses the private
`Server::checked` and `forget`, so its bindings run in the test module
of `crates/mcp/src/lib.rs`.

| Test | Disposition |
|---|---|
| `two_agents_exchange_a_task_through_their_servers` | Split by family. The task exchange is the ADR 0040 case in `task-exchange.feature`. Join refusal, cards, statuses, members, refusals, the observer, provenance, cancellation, the wait limit, and closing with a pending wait become scenarios in `participants.feature`, `refusals.feature`, `provenance.feature`, and `waits.feature`. |
| `the_server_follows_the_protocol` | Split. Initialization, ping, JSON-RPC errors by method and code, malformed lines followed by a ping, version negotiation, excluded tools, argument refusals, the missing daemon, and exit status become `protocol.feature`. The `tools/list` result stays in the `mcp-tools.snap` snapshot. The tool-name list and schema loop repeat the snapshot and are removed. |
| `votes_certify_through_the_mcp_tool_surface` | Scenario in `coordination.feature`. |
| `contracts_are_read_and_leases_written_through_mcp` | Scenario in `coordination.feature`. |
| `continuity_and_migration_state_are_readable_through_mcp` | Scenario in `coordination.feature`. |
| `retention_and_explicit_message_reads_are_available_through_mcp` | Scenario in `channel-tools.feature`. |
| `tools_write_and_read_a_verified_attachment` | Scenario in `channel-tools.feature`. |
| `subchannel_tools_share_the_command_lines_streams` | Scenario in `channel-tools.feature`, with the read cursor observed through the CLI. |
| `an_agent_creates_a_helper_that_serves_its_own_tools` | Scenarios and a limits outline in `helpers.feature`. |
| `a_helper_is_confined_to_its_group_on_a_shared_daemon` | Confinement outline and scenarios in `helpers.feature`. |
| `a_bound_mcp_server_requires_an_admitted_helper_before_starting` | Process scenario with an argument-order outline in `helpers.feature`, observing exit status and standard error. |
| `the_version_check_is_repeated_after_the_daemon_goes_away` | Outline in `crates/mcp/tests/features/version-check.feature`: daemon error and whether the check repeats. |
| `a_stated_longest_wait_is_the_daemon_s` | Rust: generated cases. It parses every tool description for its stated limit. |
| `descriptions_hold_no_run_of_spaces` | Rust: generated cases over every description and the instructions. |
| `every_tool_has_a_closed_schema_of_its_operation` | Rust: generated cases over every tool schema. Its assertions on two named tools repeat the snapshot and are removed. |

New rows cover the gaps listed in the context. Each idempotent write is
a row of one outline: tool, arguments, and the same entry on retry.

Start with `protocol.feature` after the ADR 0040 task exchange. Task,
wait, and provenance steps reuse the ADR 0040 vocabulary; reading and
membership steps reuse the CLI and Node wording. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show what each tool returns, which tools carry the
provenance notice, what a helper can reach, and which writes are
idempotent. A missing tool appears as an absent row. Each scenario still
drives the real server over stdio and correlates every response.

Three Rust tests and the tool-list snapshot remain. `airc-mcp` gains
`airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

`cargo test --locked -p airc-cli --test mcp` and
`cargo test --locked -p airc-mcp` run the native baseline. Map each
assertion to a scenario observation, the snapshot, or a retained test.
Change an expected request ID or error code and check that the failure
names the feature line, the request, and the actual response. Review
each binding against its step text.

The first family is `protocol.feature`. The native protocol test stays
until every assertion is mapped. The `tools/list` snapshot stays in
`mcp-tools.snap`.
