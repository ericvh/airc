# Writing executable behaviour examples

A Gherkin feature is the behavioural specification of one interface. The
feature text states what a correct implementation does. The bindings
state how a test shows it. Use the singular `.feature` extension.
Store simulator features in `crates/node/tests/features/sim/<subject>/`,
real relay features in `crates/node/tests/features/relay/`, and CLI
features in `crates/cli/tests/features/<subject>/`. Other crates use
`crates/<crate>/tests/features/<subject>/`. Keep bindings and fixtures
in the owning test target: an integration target when the public
interface is sufficient, or the crate's own test module when the rule
needs crate-internal access. A runner in the crate's test module reads
the same feature directory.
[Crate-local test location](crate-behaviour-migration.md#test-location-and-dependencies)
[Node migration decision](adr/0039-node-behaviour-tests.md) ·
[Executable features](../crates/node/tests/features)

The [store features](../crates/store/tests/features) apply the
[order of authority](#order-of-authority) and the
[gate](#gate-for-each-scenario) below. The features of the other crates
follow an earlier form of this guide, in which each step stated what its
binding checks. Apply this form when a feature changes.

## Order of authority

1. The contract of the interface: its public rustdoc, the protocol
   documents, and [the vocabulary](vocabulary.md).
2. The feature text.
3. The bindings and the code under test.

A lower level does not change a higher level.

- When a binding cannot show a claim in full, the claim stays as the
  contract states it. The migration record of the crate states the limit
  as a proposition: "The erasure step cannot find a part of a body
  shorter than 16 bytes."
- When the code does something that the contract does not state, the
  behaviour is no requirement. Add it to the contract with the agreement
  of the owner, or leave it out of the feature.
- An existing Rust test shows what was checked. It is no source of
  requirements, and its sequence of calls is no model for the steps.

## Procedure

1. **List the obligations.** Read the contract and write one sentence
   for each obligation, with a link to its source. Do this before
   opening the existing tests. An obligation that has no source is an
   open question: report it and write no scenario for it.
2. **Write each obligation as a `Rule`.** The title states who is bound,
   what must hold, for which items, and when. The text below the title
   states what the rule excludes.
3. **Write the scenarios of the rule.** Each scenario is one case that
   the rule distinguishes: each kind of item the rule names, each side
   of a boundary, and the case where the rule does not apply.
4. **Write the bindings.** A binding builds the state its step names and
   chooses every value that the step leaves open.
5. **Apply the [gate](#gate-for-each-scenario)** to each scenario.
6. **For a migration,** trace the assertions of the old tests as
   [Verify a migration](#verify-a-migration) describes.

Titles, keywords, fixtures, shared steps, and tables are in
[Scenario structure](bdd-scenario-structure.md).

## What each level states

| Level | States | Leaves to the level below |
|---|---|---|
| Feature description | The actors, the terms, the layer under test | — |
| `Rule` | The obligation at the strength of the contract, with its scope and the time at which it holds | The cases |
| `Given` | The state that the case needs | How the fixture builds the state |
| `When` | The event whose effect the rule defines | The call sequence |
| `Then` | The required result, in the terms of the contract | Where and how the binding looks |
| Binding | Construction, values that the rule does not define, the probe, the check that the probe can find its target, waits | — |

- **Values.** A value appears in the text when the rule defines it or
  when the observer reads it: a format version, a file mode, a boundary,
  a message text. Describe other data by its role, such as *a body* or
  *a value larger than one page*. The binding chooses the bytes, the
  keys, and the paths.
- **Limits.** A scenario names a limit and its binding takes the value
  from the code: *1 more than the most bytes*, not *32 769 bytes*. Many limits
  are arbitrary, and a test that repeats one states no rule. A scenario
  states a limit at its boundary (the limit is accepted and the next
  value is refused), or as a relation that the contract needs (a piece
  of the piece size goes in one entry). Do not write a scenario for a
  limit that the test cannot control, such as elapsed time or free disk
  space.
- **Cases as data.** When many cases differ in one field of a value,
  write one step that sets a field to a value (`And its <field> is
  <value>`) and define the forms of a value once, in the binding
  module's documentation. Give a different kind of statement its own
  step: a count is `And it has <count> <items>`, not a field named
  *number of items*. Read each generated sentence: a step that says
  *its number of mentions is the largest number of mentions* shows
  that the wrong step holds the case. The feature then holds each case. Do not bind
  one sentence for each case: the cases move into string matches in the
  binding, and the reviewer of the text cannot see them.
- **Controls.** A control stays in the text when it is a behaviour of
  the rule. For operator moderation, an operator who hides a writer's
  message shows that the refusal for another operator comes from the
  author's role. A control that shows only that the probe can find its
  target belongs in the binding of the `Given`.
  [Operator moderation](../crates/node/tests/features/sim/retraction/operators.feature)
- **Events.** A rule about a state has no `When`. A rule about a history
  keeps each event that a later observation needs. In the edit example,
  Rue reads the corrected text before the admin retracts the message. A
  check of the final state alone passes when the edit never reaches Rue.
  [Edit and moderation](../crates/node/tests/features/sim/edits/moderation.feature)
- **Harness rationale.** Why a probe has its form is a comment in the
  binding. The feature text does not mention steps, searches, or
  fixtures.

## Gate for each scenario

Write the answer to each question. "None found" is an answer.

1. **A correct implementation that fails.** Describe an implementation
   that meets the contract and fails the scenario. If one exists, the
   scenario has a constraint that the contract lacks: remove it.
2. **An incorrect implementation that passes.** Describe an
   implementation that breaks the rule and passes the scenario. If one
   exists, add the case that catches it, or record the limit.
3. **The same check, run.** Take the behaviour out of the code under
   test, or change its value, and run the scenario. It must fail at the
   `Then` that states the rule. Remove one behaviour at a time. Keep
   each change as a patch in `tests/mutations/` of the crate, and run
   the patches with `cargo xtask mutate <package> <patch>...`.
   [Store mutations](../crates/store/tests/mutations)
4. **Each clause, removed.** For each step and each value, name the
   obligation that is lost without it. Delete a clause that loses none.

Two reviewers apply the gate. The first has the feature text and the
contract only, with no access to the code, the bindings, or the old
tests, and answers questions 1, 2, and 4. That reviewer also lists each
term and precondition that the text leaves undefined. The second reads
the bindings: each binding shows what its step states, or the record
has the limit. A check that passes without effect on one platform is a
defect: tag the scenario with the platform.

## Worked pairs

The pairs come from the store feature
[Privacy and erasure](../crates/store/tests/features/journal/privacy-and-erasure.feature).
The contract sentence is in the rustdoc of `airc-store`: a body that a
checkpoint replaces leaves the file once the checkpoint and the
following compaction are written.

**Evidence in place of the property.** Before:

```gherkin
Given the caller appends the retracted body as a record
Then the database or its write-ahead log contains "hunter2"
When the caller writes the checkpoint "state"
And the caller compacts the log
Then neither the database nor its write-ahead log contains "hunter2"
```

The rule text explained the word: "The steps search for the word, so
that they also find a part of the body that stays." The first `Then`
tests the probe. The second states one search. An implementation that
leaves any other part of the body passes. After:

```gherkin
Given a record of the log holds a body
When the caller writes a checkpoint
And the caller compacts the log
Then no part of the body is in the database or in its write-ahead log
```

The binding of the `Given` fails when the files hold no part of the
body. The binding of the `Then` looks for each sequence of 16 bytes of
the body. The record states that limit.

**Construction in place of state.** Before:

```gherkin
Given the caller writes the checkpoint "state" that puts "header:" followed by the retracted body in the row "entry"
When the caller writes the checkpoint "state" with these row changes:
  | Change | Key   | Value   |
  | put    | entry | header: |
```

The checkpoint value, the key, and the prefix are choices of the
fixture. An implementation that erases correctly fails only if the
bindings change. After:

```gherkin
Given a row of the log holds a body
When the caller writes a checkpoint that replaces the value of the row
```

The binding keeps a prefix of the old value in the new value, so that
the replacement overwrites only a part of the old row. That choice makes
the scenario fail without overwriting, and it is a comment in the
binding.

**A value that the rule does not define.** Before:

```gherkin
When the caller opens a new log at "journal.db"
Then the database at "journal.db" is readable by the user only
```

The rule holds for a database at any path. After:

```gherkin
When the caller opens a new log
Then the database is readable by the user only
```

The backup feature keeps `"journal.db.v17"`, because the contract
defines the path of the copy from the path of the database.
[Backups](../crates/store/tests/features/upgrade/backups.feature)

## Rules for the text

- **Use the public vocabulary of the boundary.** A scenario speaks in
  the terms of the contract. When a scenario needs a term that the
  contract lacks, add the term to the contract first, or leave the claim
  out. A test directory, an engine's private files, and an internal page
  size are fixture or implementation terms.
- **Define each actor and term in the feature description.** Say who
  the caller, the reader, or the user is, and at which layer the feature
  works.
- **State the scope and the boundary.** Say whether the rule holds at
  creation or at all times. When a rule covers a set of files, records,
  or participants, list all of them.
- **Keep each observation inside the title.** An observation that shows
  another rule moves to its own scenario.
- **Make the action under test a `When` with a `Then` that states its
  result.** A `Given` assumes that its setup succeeds.
- **Keep one name for one concept.** Use the grammatical number of the
  data: *the record "one"* for one record.
- **Write no number that the rule does not define.** Replace a size, a
  count, or a duration with a relation to a named earlier observation.

Two rules bind the bindings. A step that reads state the fixture saved
earlier fails if a later action made that state stale. A fixture has the
state that the code under test produces: a database of mode 0644 hid a
hard-link check, because the store refused the file for its mode.
[Store migration record](crate-behaviour-migration.md#store)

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

## Verify a migration

Trace each original assertion to a feature observation, a check in a
binding, or a retained Rust test. Preserve exact refusal reasons,
identities, retry behaviour, arrival order, and the boundary exercised.
Keep generated properties, byte-level fixtures, and benchmarks where
their oracles are clearest. Run the feature with its tag, then the full
owning target. Change one expected outcome and confirm that the failure
identifies the rule and the inputs. Restore it and rerun. An undefined
step or an empty selection must fail.

```sh
AIRC_NODE_SCENARIO=operators cargo test --locked -p airc-node --test sim behaviour::gherkin::scenarios -- --exact
cargo test --locked -p airc-node --test sim
```

To ask for feedback on a scenario, add `@manual_review` and put the point
to review in a short comment above the tags. Set
`AIRC_NODE_SCENARIO=manual_review` to run the marked scenarios together.

Record in the migration record of the crate the obligations and their
sources, the answers of the [gate](#gate-for-each-scenario) that changed
a scenario, each limit of a binding, and each open question.
[Migration records](crate-behaviour-migration.md#migration-records)

Before removing a duplicate native example, have the first reviewer of
the gate explain the general rule from the description, the example's
inputs, and the difference between its observations. In the mention
review, both messages were readable in channel history. Only one was
addressed to Ben. Naming both reads made clear that the test concerns
addressing and leaves message delivery intact. The replica's entry count
and membership agreement belong in their own Rust test. Preserve those
assertions when separating them from the feature.
[Explicit mentions](../crates/node/tests/features/sim/threads/mentions.feature) ·
[Native replica agreement](../crates/node/tests/sim.rs)
