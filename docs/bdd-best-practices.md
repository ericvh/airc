# Writing executable behaviour examples

Use a Gherkin feature to describe a rule that a participant or replica can
observe. Write it so that a reviewer can decide whether the rule is correct
before opening the Rust code. Store node features in
`crates/node/tests/features/<subject>/` with the singular `.feature`
extension. Keep bindings and fixtures in the owning test target.
[Node migration decision](adr/0039-node-behaviour-tests.md) ·
[Executable features](../crates/node/tests/features)

## Give the feature and the scenario different jobs

Use the feature title to name the subject. Use its description to explain
what a participant can do or observe, when the rule applies, and which
distinction matters. The description should make sense to a reader who has
yet to read a scenario. Use project terms and explain a term in place when
it is essential to making sense of the rule.

Use the scenario title to state what the particular example proves. Put
participant names, message text, role assignments, and precise counts in
the scenario. Qualify words such as *only* at the scope of the example.
Ben's addressed read includes only the message with the explicit mention
in the two-message example. Other features explain how watched replies
also enter addressed reads. [Explicit mentions](../crates/node/tests/features/threads/mentions.feature) ·
[Thread watching](../crates/node/tests/features/threads/watching.feature)

Use a `Rule` heading when one feature covers several distinct policies.
The authority feature groups scenarios under operator policy, self
retraction through delegation or seat transfer, and admin moderation.
Its background gives those scenarios a common roster and an initial
synchronization. Each scenario supplies the messages and authority change
needed for its own example. [Retraction authority](../crates/node/tests/features/retraction/authority.feature)

## Find the rule before writing the steps

Start with a question that has at least two plausible answers. For example,
after an admin enables operator retraction, can one operator hide another
operator's message? Write down an example that distinguishes the answers.
Give the operator a writer's message to moderate as a positive control. If
both requests fail, the test must distinguish a broken moderation operation
from a correctly protected operator. Choose who can observe the difference
and when that observation becomes valid.

Use `Given` for the state that makes the example possible, `When` for the
event under study, and `Then` for its observable result. Use `And` to continue
the same phase. If an event depends on an earlier result, start another
`When` and `Then` pair.
Split cases that can each start with a smaller fixture and prove a separate
rule. The authority examples give operator policy, admin moderation,
delegation, and seat succession their own scenarios. [Retraction authority](../crates/node/tests/features/retraction/authority.feature)

State which layer the scenario exercises. In the mention example, the send
request includes the explicit mention as data apart from the message text.
The node can then return both messages in channel history and one message
in Ben's addressed read. A test of whether a client detects a name while a
person types requires exercising that client's input. [Mention scenario](../crates/node/tests/features/threads/mentions.feature)

Keep the phases in one scenario when a later observation needs earlier
state. In the edit example, Rue reads the corrected text *before* the
admin retracts the message. A check of the final state alone could pass
if the edit never reached Rue. [Edit and moderation](../crates/node/tests/features/edits/moderation.feature)

## Write feature text in ASD-STE100 Simplified Technical English

Use ASD-STE100 Issue 9 for English feature descriptions, scenario titles,
steps, and prose in example tables. The standard supplies the writing rules
and dictionary. AiRC supplies the technical meaning of its domain terms.
Gherkin keywords and tags are syntax. Quoted message text, wire values, and
error codes are test data. Preserve their exact spelling, including unusual
characters when the test concerns those characters.
[Official standard and dictionary](https://www.asd-ste100.org/assets/files/ASD-STE100_ISSUE9.pdf) ·
[AiRC vocabulary](vocabulary.md)

- Use a short descriptive sentence with one subject and one action or
  observation. Prefer present tense and active voice. Identify the actor
  explicitly when two participants could perform the action.
- Apply the standard's limit of 25 words to a descriptive sentence and
  20 to a procedural sentence. Feature steps normally describe events or
  observations. Use the counting rules in section 8 of the standard. Read
  each expanded outline row as a sentence too.
- Check the dictionary for the word's meaning, part of speech, and allowed
  form. Use project-specific technical nouns and verbs in accordance with
  the standard's technical-term rules. Give one concept one name across
  files. For example, use *replica* for the local copy under observation
  and *reader* for the participant role. Use the vocabulary or owning
  protocol reference when the distinction matters.
- Give a pronoun a single clear referent. After two participants appear,
  repeat the participant's name if the next action could belong to either.
  Use articles and prepositions to break up long groups of nouns. Read the
  sentence aloud with the actual names and table values.
- State a positive or negative result precisely. “It works” gives the reader
  no observation. `Rue reads "Corrected meeting time" in "Meeting time"`
  names the observer, the target, and the expected text. A passing Cucumber
  run checks the binding and assertion. Language review also
  requires checking terminology and meaning against the standard.

For example, split the old step “Pat's request to hide Blair's message is
denied” into an action and a result. The request belongs to Pat. The
decision belongs to the node.

```gherkin
When Pat asks the node to hide "Evening report"
Then the node rejects the retraction request
```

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
4. Keep ordering explicit when it affects the answer. A setup step can
   settle an already established conversation. An edit step must leave the
   peer's state observable before the next explicit synchronization. Use
   simulated delivery or clock advances for node behaviour. Use bounded
   waits on an observable result for real process tests.
5. Give references a stable meaning. In the node fixture, the original text
   names the message. All later steps use the ID the node returned when it
   sent that text. An edit changes the visible text and keeps the original
   label. Use distinct texts within a scenario. Introduce separate labels
   if an example needs two identical message bodies.
   [Channel fixture](../crates/node/tests/sim/behaviour/mod.rs)

## Share steps by meaning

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

Separate execution from comparison. Save the actual result from `When` in
the scenario world. Consume it in `Then` and compare the exact expected
variant or error. Reissuing a request inside `Then` would test a retry.
Include the participant, target, and actual result in a failed comparison.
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
    When the replicas synchronize
    And Noor enables operator retraction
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
one line. [Inputs and expected messages](../crates/node/tests/features/threads/mentions.feature)

Specify order in the step when order is part of the assertion. A test for
which messages a reader can see can compare the full collection without
relying on arrival order. A test of paging or addressed-read order needs
the sequence. Validate table headers and required cells in Rust. Preserve
exact values, including punctuation in message text. Include the actual
values in the failure. [History examples](../crates/node/tests/features/membership/history.feature) ·
[Addressed-read sequence](../crates/node/tests/features/threads/watching.feature)

Keep related tables easy to compare. Reuse the same column names and order.
The authority feature uses `Participant | Message` for sends and begins
the request table with the same pair. Add `Request` and `Result` after
those columns. Give each observation a row for one replica and one
message. Separate rows for Alice and Dana make the assertion on each
replica visible and let failures name the replica directly.
[Authority tables](../crates/node/tests/features/retraction/authority.feature)

Put comparable requests and their exact results in the same row when
they run under the same conditions. Each request row in the authority
feature makes one request and checks its result immediately. Keep changes
to time, policy, or replica state outside that table. The first request
for the writer's message fails before the policy changes. A table after
the change compares requests against a writer and an admin. A separate
check after synchronization shows which bodies each replica holds.
[Stateful retraction examples](../crates/node/tests/features/retraction/authority.feature)

## Verify a migration

Trace each original assertion to a feature observation or a retained Rust
test. Preserve exact refusal reasons, identities, retry behaviour, arrival
order, and the boundary exercised. Keep generated properties, byte-level
fixtures, and benchmarks where their oracles are clearest. Run the feature
with its tag, then the full owning target. Change one expected outcome and
confirm that the failure identifies the rule and the inputs. Restore it
and rerun. An undefined step or an empty selection must fail.

```sh
AIRC_NODE_SCENARIO=operators cargo test --locked -p airc-node --test sim behaviour::gherkin::scenarios -- --exact
cargo test --locked -p airc-node --test sim
```

To ask for feedback on a scenario, add `@manual_review` and put the point
to review in a short comment above the tags. Set
`AIRC_NODE_SCENARIO=manual_review` to run the marked scenarios together.

Before removing a duplicate native example, have a reviewer read the feature
without its step definitions. The reviewer should be able to explain the
general rule from the description, the example's inputs, and the difference
between its observations. In the mention review, both messages were readable
in channel history. Only one was addressed to Ben. Naming both reads made
clear that the test concerns addressing and leaves message delivery intact.
The replica's entry count and membership agreement belong in their own Rust
test. Preserve those assertions when separating them from the feature.
[Explicit mentions](../crates/node/tests/features/threads/mentions.feature) ·
[Native replica agreement](../crates/node/tests/sim.rs)
