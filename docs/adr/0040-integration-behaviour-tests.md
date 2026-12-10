# ADR 0040: Extend executable behaviour tests to selected integration suites

## Status

Proposed. The MCP migration has no crate-local prerequisite. The desktop
migration follows the notification families of ADR 0046.
[Integration behaviour study](../integration-behaviour-study.md)

## Context

[ADR 0039](0039-node-behaviour-tests.md) adopted executable Gherkin for
Node behaviour. The workspace assessment also adopted the CLI thread-watch
pilot after comparing it with factored Rust against real daemon processes.
That comparison measured shorter scenario text, added binding and runner
code, and overlapping execution times.
[Workspace assessment](../workspace-behaviour-assessment.md#cli-thread-watching)

The same assessment retained the actual MCP stdio task exchange, and
the recorded notification delivery, withdrawal, and activation in
headless frames, as native tests. It based those dispositions on the
current harness, which correlates each response by JSON-RPC ID and
observes the recorded notification sink. A correlated JSON-RPC ID and
a recorded notification are observations that a step can make. Under
the [decision rule](../crate-behaviour-migration.md#decision-rule)
they are not reasons to retain Rust. This proposal replaces both
dispositions.
[Assessment dispositions](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)

MCP task exchange and desktop notifications each involve several actors
and ordered observations. They exercise different interfaces. An MCP
case must use stdio and correlate JSON-RPC responses. A desktop case
must drive the application and observe notification delivery or navigation.

## Decision

Apply the crate-local [decision rule](../crate-behaviour-migration.md#decision-rule)
to integration families: executable Gherkin is the default, and a test
stays in Rust only for a reason that rule names. Migrate one
participant-visible family at a time, starting with MCP task exchange
over stdio and desktop notifications through headless frames. Record
the classification of each test in the study.
[ADR 0048](0048-mcp-behaviour-tests.md) owns the other MCP tests and
the other families that the task-exchange test covers.

The two families have different prerequisites:

- The MCP migration can start at once. No crate-local migration in ADRs
  0041–0046 supplies steps or fixtures that it uses.
- The desktop migration starts after
  [ADR 0046](0046-gui-behaviour-tests.md) completes its notification
  eligibility and lifecycle families, or records that they keep their
  Rust tests. Its assertion map then shows which observations need the
  daemon boundary.

Both migrations run through `airc-testing`, which
[ADR 0047](0047-shared-behaviour-test-crate.md) adds before them.
[Crate-local migration procedure](../crate-behaviour-migration.md)

Use the existing boundary fixtures and assertions. MCP checks preserve
request identity, returned entry IDs, provenance, and progress while a
wait is pending. Desktop checks preserve the notification event ID,
withdrawal, and navigation to the exact stream. The crate or test target
that drives the interface owns its bindings. Reuse the participant
vocabulary from ADR 0039 where actions have the same meaning.

Classify framing, cursor, persistence, and UI geometry checks by the
same rule. API and tool schema snapshots stay in their snapshot tests:
a scenario would restate the snapshot and add no variants. A mixed case
can move its journey into a feature and keep a lower-level check in
Rust when the rule names a reason for it. Remove the duplicate
native journey after the study maps its assertions to the feature or to
a retained check.

## Consequences

Feature text can show the order of the request, delivery, and observation
directly. Bindings and runners add source and build cost, and step
matching is checked at run time instead of compile time. Each target
keeps its fixture lifecycle and failure diagnostics. A step whose
binding checks less than its text states hides a weaker assertion than
the native test made; the assertion map and binding review guard against
it.

## Verification

For the desktop migration, record the ADR 0046 revision and passing target
for the notification families. Rerun the native integration baselines
at the revision each migration starts from. Map every native assertion to a
scenario observation or a retained test with its reason. Add a second
case from existing steps, and check the output for a deliberately wrong
expectation. Record source size and runtime to detect an extreme ratio,
and record case selection and review findings.
[Study design and baselines](../integration-behaviour-study.md)
