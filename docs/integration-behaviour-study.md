# Integration behaviour test study

Study for [proposed ADR 0040](adr/0040-integration-behaviour-tests.md).
The existing native tests provide the baseline. The Gherkin scenarios
are not yet built.

## Prerequisites

The MCP migration has no crate-local prerequisite. Start the desktop migration
after [ADR 0046](adr/0046-gui-behaviour-tests.md) completes its
notification eligibility and lifecycle families, or records that they
keep their Rust tests. Record that revision and its passing target.
Rerun the native baselines on the revision each migration starts from.
Use the ADR 0046 assertion map to locate retained checks and identify
the observations that need the daemon boundary.
[Crate-local migration](crate-behaviour-migration.md)

## Purpose

Executable Gherkin is the default under the
[decision rule](crate-behaviour-migration.md#decision-rule). The study
classifies each native test in the two families, migrates the first
case of each, and checks that the scenarios drive and observe the real
boundary with exact observations and useful failure output.

## Candidate cases

| Boundary | First case | Second case for reuse |
|---|---|---|
| MCP stdio | A worker starts a wait. The server responds to a ping while the wait is pending. A targeted request completes the correct wait. The requester reads the worker's result for the original task. | After the worker acknowledges the delivered request, a new wait returns an empty result. The observation uses the same wait and task vocabulary. |
| Desktop headless application | Another client marks a mention read. The desktop withdraws the notification for that event. | A hidden window raises a notification without painting a frame. Clicking that notification selects the originating stream. |

### MCP assertion map

Use the running `airc mcp` processes in the existing test fixture.
Setup can use the existing CLI and daemon helpers for delegation and
admission. The worker and requester perform the task actions through
their MCP servers.

- Preserve the pending wait's request ID across the ping, the exact task
  ID, the channel, author and owner, and the provenance notice in the
  result.
- Preserve the worker's result ID, its reference to the original task,
  repeat-write identity, and the client's acknowledgement position.
- Admission errors, framing, activity unrelated to the task, and
  cancellation are separate families. Classify them by the decision
  rule. Tool schema snapshots stay in their snapshot tests.

The native source combines this journey with other tools. Map each of
its assertions to the task-exchange scenario, to another family's
scenario, or to a retained test with its reason.
[MCP source case: `two_agents_exchange_a_task_through_their_servers`](../crates/cli/tests/mcp.rs)

### Desktop assertion map

Use the existing isolated loopback daemons, headless screen, and recording
notification backend. A second client reads the same identity's Activity
event through the daemon. The desktop observation uses the recorded
notification sink and the app's selected stream.

- Before the second client reads the event, observe the notification's
  exact ID and text. After the read, observe withdrawal of that ID.
- In the hidden case, advance application logic without painting.
  Observe the hidden mention at the notification sink. Feed back its
  click and verify selection of the exact stream, including its
  sub-channel field.
- Focus, mute, Do Not Disturb, and settings persistence belong to the
  crate-local families of ADR 0046 and use its classification. The
  headless fixture observes the application's interaction with the
  notification sink.
[Headless source case: `mentions_notify_unless_held_back_and_a_click_opens_them`](../crates/gui/src/app/tests/notify.rs) ·
[Notification policy cases](../crates/gui/src/notify/tests.rs)

## Method

1. Map each native assertion to a shared fixture operation, a scenario
   observation, or a retained test with its reason from the decision
   rule. Run the scenarios against the same daemons, inputs, waits, and
   cleanup as the native test.
2. Add the second case from existing steps. Record any new binding the
   second case needs as a gap in the vocabulary.
3. Select each case on its own. Change the expected task or notification
   to a different known ID. Record the feature line, actor, expected
   outcome, and actual result reported by the failure. Restore the
   expectation and rerun the owning target.
4. Review each binding against its step text.
5. Record feature, binding, runner, and fixture line counts, and the
   native and scenario run times, to detect an extreme ratio.

## Native baseline commands

```sh
cargo test --locked -p airc-cli --test mcp two_agents_exchange_a_task_through_their_servers -- --exact
cargo test --locked -p airc-gui --lib app::tests::notify::mentions_notify_unless_held_back_and_a_click_opens_them -- --exact
```

Both native cases passed on macOS at `2063a5d`. The full MCP case took
8.13 s and the full desktop case took 1.05 s in one run each, excluding
compilation. These are the pre-migration baselines. Later run times
are recorded at the revision each migration starts from.
