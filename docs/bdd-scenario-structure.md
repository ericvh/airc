# Scenario structure, fixtures, shared steps, and tables

This document gives the mechanics of a feature: the jobs of the titles,
the choice of cases and keywords, fixtures, shared steps, and tables.
What the feature text states, and how a scenario is reviewed, is in the
[BDD guide](bdd-best-practices.md). Where the two differ, the guide
applies.

## Give the feature and the scenario different jobs

Use the feature title to name the subject. Use its description to explain
what a participant can do or observe, when the rule applies, and which
distinction matters. The description should make sense to a reader who has
yet to read a scenario. Use project terms and explain a term in place when
it is essential to making sense of the rule.

Use the scenario title to state what the particular example proves. Put
participant names, message text, and role assignments in the scenario.
Qualify words such as *only* at the scope of the example.
Ben's addressed read includes only the message with the explicit mention
in the two-message example. Other features explain how watched replies
also enter addressed reads. [Explicit mentions](../crates/node/tests/features/sim/threads/mentions.feature) ·
[Thread watching](../crates/node/tests/features/sim/threads/watching.feature)

Group scenarios into features by the rule that they show. The original
Rust test and shared setup do not decide the grouping. Use a `Rule`
heading when one feature covers several obligations. Put setup that all
scenarios of a feature share in its background. When only some scenarios
share it, put them under a `Rule` with its own background. Keep retry
assertions out of a background.
[Retraction authority](../crates/node/tests/features/sim/retraction/authority.feature) ·
[Permanent observers](../crates/node/tests/features/sim/membership/observer.feature)

## Choose the cases and the keywords

Keep the smallest history that can distinguish the expected behaviour
from a failure. In the history example, one message comes before admission
and one comes after. The same member reads history before and after the
full history grant. Those two reads show the change in access.
[History example](../crates/node/tests/features/sim/membership/history.feature)

When an absence can have more than one cause, add the case that
separates the causes. When the rule discards a body and keeps the
header, require `Header only` for the same message and replica: an
absent body also occurs when the full entry is missing. For selective
delivery, include an otherwise eligible reader outside the selection.
[Recovered history](../crates/node/tests/features/sim/recovery/history.feature) ·
[Sub-channel mentions](../crates/node/tests/features/sim/subchannels/subscriptions.feature)

Choose the keyword by the purpose of the step in the example. Use
`Given Ben joins as a reader` if the example tests what Ben reads after
Alice posts. Use `When Ben joins as a reader` if the example tests which
earlier messages Ben can read after joining. Register the same Rust
binding for both keywords when the operation is identical. Use `And` to
continue the same phase. If an event depends on an earlier result, start
another `When` and `Then` pair.

Give independent behaviour its own scenario. Keep invariants such as
replica entry counts in a focused Rust test when they serve a different
purpose.

State which layer the scenario exercises. In the mention example, the send
request includes the explicit mention as data apart from the message text.
Put a visible `@Name` in the message text when the send includes a mention.
For a text-only comparison, leave `@Name` in the message and set the
mention field to `No mention`. A test of whether a client detects a name
while a person types requires exercising that client's input.
[Mention scenario](../crates/node/tests/features/sim/threads/mentions.feature)

## Build the smallest fixture that proves the rule

1. Give every scenario its own Cucumber world. For node tests, create a
   fresh seeded simulator and real nodes. Keep clocks, retry keys, message
   IDs, and the delivery queue in Rust. Scenario names such as Pat resolve
   to the peer and identity actually used by the operation.
2. Establish the preconditions through the normal operations. Grant and
   join the channel, send the message, or sign the delegation. A fixture
   that writes the expected membership directly into a replica would skip
   part of the behaviour. Keep the observer separate when local success
   and remote visibility are distinct outcomes.
3. Use `Background` for setup that the feature shares, such as the channel
   roster and initial synchronization. Put a delegation, seat transfer,
   partition, or restart in the scenario when it is part of the rule
   under review. The two-operator feature needs four participants. It can reuse
   admission and sync without creating the delegated agent and rotated
   seat used elsewhere.
4. Synchronize when the next action or observation needs entries from
   another replica. Name the write and the participant that needs to
   receive it. Group writes before one synchronization if they can run
   independently. A check of a local change can follow the action directly.
   Keep delivery visible when its timing matters. Use the simulated
   time for the action and for delivery. The helper sends at 61 minutes,
   after the issuer checks expiry at 60 minutes. Use bounded waits on an
   observable result for real process tests. If a partition matters, try
   delivery while it is active. Check that the same action fails when
   synchronization reaches the connected replica. For a threshold,
   observe both sides. For a rate, observe an intermediate interval.
   [Helper renewal](../crates/node/tests/features/sim/membership/helper-expiry.feature) ·
   [Offline revocation](../crates/node/tests/features/sim/membership/revocation.feature) ·
   [Delivery quota](../crates/node/tests/features/sim/membership/delivery-quota.feature)
5. Give references a stable meaning. In the node fixture, the original text
   names the message. All later steps use the ID the node returned when it
   sent that text. An edit changes the visible text and keeps the original
   label. Use distinct texts within a scenario. Introduce separate labels
   if an example needs two identical message bodies. Use a numbered thread
   reference when several actions use the same root. Define the number next
   to the root message in the setup. Keep the text in the read assertions.
   [Channel fixture](../crates/node/tests/sim/behaviour/mod.rs)

## Share steps by meaning

The crate-local step catalogs group registered steps by their purpose
and link each matcher to its binding.
[CLI](../crates/cli/tests/features/step_catalog.md) ·
[Daemon](../crates/daemon/tests/features/step_catalog.md) ·
[Node](../crates/node/tests/features/step_catalog.md) ·
[Protocol](../crates/proto/tests/features/step_catalog.md) ·
[Store](../crates/store/tests/features/step_catalog.md) ·
[Feature runner](../crates/testing/tests/features/step_catalog.md)

Look for an existing feature that performs the same operation at the same
boundary. Reuse its wording if the preconditions, side effects, and observation
match. Extract the underlying operation into a typed Rust fixture method when
two bindings need the same implementation. A step should call that method
directly. Calling another step by its English text couples behaviour to
wording and makes the failing action harder to locate.

Generalise from a second concrete example. When two operators replaced the
original seven-person roster, the varying parts were names and roles.
Parameterising admission let the new feature specify its own roster.
Editing subsequently reused channel creation, admission, posting,
synchronization, retraction, and body checks. The reader's exact text
needed a new observation. Reusing a check for the presence of *some*
message would have weakened the test. [Pilot evidence](test-legibility-review.md#reuse-between-node-operations)

Keep matchers narrow. A role parameter can accept the roles implemented by
the node. A catch-all step such as “perform operation X with value Y” makes
the reader learn a second command language. Keep observable effects in
separate bindings when the distinction matters: the visible text in a
reader's timeline and the presence of an exported message body are separate
claims. CLI, MCP, and GUI fixtures must still drive their own interfaces.

Name the action under test so readers can see when state changes. A cutover example
names when the node applies the certificate and when replicas learn the
result. Certificate assembly and signing can stay in the fixture. A
restart example observes the state before and after the restart when the
rule is that the state survives.
[Channel cutover](../crates/node/tests/features/sim/recovery/cutover.feature) ·
[Forwarded placeholder](../crates/node/tests/features/sim/retraction/forwarding.feature)

For separate action and result steps, save the actual result in `When`. Read it in `Then` and
compare the exact expected variant or error. Include the participant,
target, and actual result in a failed comparison.
[Node bindings](../crates/node/tests/sim/behaviour/gherkin.rs)

## Choose a scenario, an outline, or a data table

Use a single scenario for a sequence with shared history. Use a
`Scenario Outline` with an `Examples` table when each row describes an
independent execution of the same rule. Each row gets a fresh world.
Name columns in domain terms and include the expected result explicitly.
A failing row should identify the case without reading its position in
the table. [Gherkin reference](https://cucumber.io/docs/gherkin/reference/)

```gherkin
Feature: Operator retraction

  The channel policy can let operators moderate messages from readers and writers.
  An operator cannot use this policy to moderate another operator.

  Scenario Outline: The role of the message author controls retraction
    Given Noor creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Pat         | operator |
      | Blair       | operator |
      | Ren         | writer   |
    And the replicas synchronize
    And Blair sends "Evening report"
    And Ren sends "Work report"
    When Noor enables operator retraction
    And the replicas synchronize
    And Pat asks the node to hide "<message>"
    Then the node <result>

    Examples:
      | message        | result                         |
      | Evening report | rejects the retraction request |
      | Work report    | reports moderation             |
```

A **data table attached to one step** groups inputs for the same action or
values in one observation. List participants and their roles in a roster
when several participants join in the same setup. The roster gives each
participant full history. State limited history explicitly when it affects
the rule. Use a row for each message when several messages appear in the
same read. Put each property in a named column when it varies between
inputs. The mention example uses `Message`
and `Mention` to make the presence or absence of a mention visible. Its
history assertion uses one column. The single addressed result fits on
one line. When the sender and thread are the same, use one step and put
the varying messages and mentions in the table.
[Inputs and expected messages](../crates/node/tests/features/sim/threads/mentions.feature) ·
[Replies to one thread](../crates/node/tests/features/sim/threads/watching.feature)

Specify order in the step when order is part of the assertion. A test for
which messages a reader can see can compare the full collection without
relying on arrival order. Use the same history step for a named channel
or sub-channel. Name that scope before the message list. A test of paging
or addressed-read order needs the sequence. Give Activity content and chronology separate scenarios.
For arrival order, make the send order differ from the arrival order.
Assert the exact sequence the reader sees, including the order that a
composite sort key produces.
[Activity arrival order](../crates/node/tests/features/sim/activity/arrival-order.feature) ·
[Sub-channel history](../crates/node/tests/features/sim/subchannels/subscriptions.feature)
Validate table headers and required cells in Rust. Preserve
exact values, including punctuation in message text. Include the actual
values in the failure. [History examples](../crates/node/tests/features/sim/membership/history.feature) ·
[Addressed-read sequence](../crates/node/tests/features/sim/threads/watching.feature)

Give readers one message table when each reader expects the same result.
Use separate observations when access or order differs.
[Relay history](../crates/node/tests/features/relay/messaging.feature)

Keep related tables easy to compare. Reuse the same column names and order.
The authority feature uses `Participant | Message` for sends and begins
the request table with the same pair. Add `Request` and `Result` after
those columns. Give each observation a row for one replica and one
message. Separate rows for Alice and Dana make the assertion on each
replica visible and let failures name the replica directly.
[Authority tables](../crates/node/tests/features/sim/retraction/authority.feature)

Put comparable requests and their exact results in the same row when
they run under the same conditions. Use a `When` step that says it makes
those requests. Each row in the authority feature makes one request and
checks its result. Keep changes to time, policy, or synchronization
outside that table. In the admin example, the first synchronization lets
Alice receive Opal's and Dana's messages. The request table includes
Alice's successful attempt to hide Opal's message. The second
synchronization lets Dana receive the retraction before the body check.
[Stateful retraction examples](../crates/node/tests/features/sim/retraction/authority.feature)

