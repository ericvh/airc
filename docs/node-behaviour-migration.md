# Node behaviour test migration

Implementation record for [ADR 0039](adr/0039-node-behaviour-tests.md).
The first migration batch is in the experiment worktree based on
`89f043c`. The shared runner uses the existing node simulator and Cargo's
normal test target. [Node scenarios](../crates/node/tests/features) ·
[Feature authoring guide](bdd-best-practices.md)

## Assertions carried over

| Replaced Rust example or pilot case | Scenario tag | Assertions exercised by the new scenario and its steps |
|---|---|---|
| Retraction authority matrix and four Rust pilot counterparts | `enable`, `disable`, `delegation`, `operators`, `edit_then_retract` | Exact authority and moderation outcomes, retained and discarded bodies, corrected remote text before retraction, and the exact reason the node refuses a later edit. |
| `a_new_member_gets_full_history_or_new_messages_only` | `history_access` | Exact texts and order before and after admission, difference in held entry counts, membership agreement, successful posting by the restricted member, and earlier history after the grant changes. |
| `an_observer_reads_everything_and_cannot_be_removed` | `observer` | Channel creation retains the old same-key and different-key checks. The observer retains readable history and its permanent reader role after revocation. The node refuses a send with the role error and accepts a send after a writer grant. |
| `a_writer_admits_a_sub_identity_that_reads_from_its_admission_on` | `helper_history` | Helper key and expiration returned by admission, role and history at both replicas, issuer, owner, participant kind, and exact channel history visible to each identity. |
| `an_operator_cannot_grant_its_helper_full_history_or_an_elevated_role` | `helper_grant` | Both grant attempts use the signed chain and return the role error, neither emits a stored record, and the helper still has no readable history. |
| `a_member_removes_its_own_sub_identity_and_leaving_removes_them_all` | `helper_removal` | The non-issuer receives the role error, the issuer can remove one helper, leaving removes the other helper, earlier history remains, and the replicas agree on the valid entry set. |
| `a_sub_identity_is_removed_when_its_sub_delegation_ends_unless_renewed` | `helper_expiry` | The renewal returns the new expiration and the same grant on retry. The non-issuer receives the sub-identity limit error. The unrenewed helper survives until its expiration. The renewed helper can write and survives until the backup admin acts after the grace period. |
| `replies_address_the_identities_that_watch_their_thread` | `thread_watch` | Exact addressed message IDs, equality of indexed and scanned addressed reads, root resolution from a nested reply, implicit and explicit watch states, mention after opting out, Activity flags, and resetting to the default. |
| `a_hidden_retraction_shows_a_placeholder_only_for_a_thread_head` | `thread_placeholder` | A standalone hidden message disappears, a hidden thread root has a placeholder without content, and the thread still has the same root ID and one reply. |
| `activity_groups_other_reactors_and_keeps_mentions_and_watched_replies` | `activity_reactions` | Empty initial Activity, descending order, exact reply and mention targets, one group for two reactions, and the remaining reactor and summary after removal. |
| `an_identity_s_own_entries_are_never_unread_to_it` | `unread` | The participant's own message leaves its baseline count unchanged, the other participant's message adds one, and acknowledging resets the count to zero. Both directions are checked against baselines. |
| `marking_a_message_unread_moves_the_cursor_back_to_just_before_it` | `read_cursor` | The cursor and method result identify the position before the target, the read suffix has the exact IDs in order, a later target keeps the cursor in place, and a message in a different channel causes no change. Acknowledging again clears the count. |
| `an_owner_counted_vote_finishes_without_more_input_after_the_deadline` | `quorum_deadline` | The vote is open after the single ballot. Processing the deadline over the same replica ticks and sync rounds decides against the vote on all four replicas, with the same declaration ID. |
| `administrators_alone_set_the_forge_of_a_channel_and_its_subchannels` | `forge_links` | An operator creates a sub-channel. Both link changes receive the role error from the operator. A remote participant reads the administrator's exact provider, address, and repository values, then sees both links removed. |

Run all node targets or select one scenario.

```sh
cargo test --locked -p airc-node
AIRC_NODE_SCENARIO=helper_expiry cargo test --locked -p airc-node --test sim behaviour::gherkin::scenarios -- --exact
```

The first batch before consolidation contained 18 scenarios across 13 features and 326 executed steps.
The 381 lines of feature text and 1,307 lines of shared Rust runner, steps,
and fixture replace 1,074 lines of Rust from the base checkout. Existing
test files gained another 14 lines for module wiring and access to shared
helpers. This is a net increase of 628 test source lines before manifest,
lockfile, and documentation changes. The feature text is the shorter
surface to read for the migrated rules.

The full node suite and warning-as-error Clippy for all node targets passed.
All 18 scenarios passed when selected by tag. An empty tag selection failed.
A deliberately incorrect moderation outcome failed at the feature line and
reported the actor and target.

## Remaining node families

| Existing coverage | Disposition for the next migration batches |
|---|---|
| Membership, key epochs, sub-channels | Migrate ordinary grant, revocation, rotation, and subscription examples. Preserve exact signed key recipients, malformed wraps, concurrent epoch merges, and delivery permutations in Rust. The history and helper fixtures now supply the named participants and exact message IDs. |
| Edits, notifications, Activity, and forwarding | Migrate remaining participant-visible edits, moderation notices, task Activity and forwarded-message access. Keep explicit author-time tie breaks, concurrent edit/retraction resolution, malformed entries, and catch-up batch checks in Rust. |
| Contracts and quorum | Migrate participant-visible assignment, expiry, renewal, and voting. Carry clock advances and the identity of the deciding node into the feature. Keep generated histories, fencing invariants, fork proofs, and electorate reconfiguration checks. |
| Owner history and owner migration | Expose owner recovery, successor access, and authorised history delivery as scenarios. Retain historical fixtures, canonical proofs, cutover boundaries after pruning or forks, and exact archive and envelope bytes. Existing `Enrollment` and migration fixtures can supply signed evidence. |
| Mailbox, checkpoints, restarts, and attachments | Migrate ordinary offline delivery and readable history across restart. Preserve physical storage, checkpoint and replay consistency, ciphertext, transfer limits, and old journal checks in Rust. |
| Node over iroh | The two relay cases own real network assertions. Any feature must use real loopback endpoints, relay-only configuration, bounded waits, and explicit shutdown. The simulator cannot cover those conditions. |
| Node unit tests and benchmarks | Keep generated properties, table-driven resolver checks, canonical encoding, and ignored performance benchmarks in Rust. |

## Initial workspace assessment

This assessment identifies candidate boundaries for the follow-up. Adoption
outside the node requires a measured comparison at the selected boundary.

| Crate or integration suite | Candidate and decision criterion |
|---|---|
| CLI and daemon process tests | Try thread watching through the existing `Party` fixture. Keep the tests that assert exact flags, stdout, stderr, and exit codes. For the watch scenario, require the returned root and optional choice, exact IDs from `message wait`, and persistence across a real daemon restart. The existing native process case passed using the `replies_wake` test filter. [CLI process case](../crates/cli/tests/cli/conversations.rs) |
| MCP stdio | Consider a task exchange with a reader, worker, and owner. Preserve request IDs, tool result content, cancellation, and concurrency in the stdio harness. Protocol and schema tests already express the exact wire contract. The native two-agent stdio exchange passed. [MCP process tests](../crates/cli/tests/mcp.rs) |
| Desktop | Try notification eligibility as an outline and keep frame geometry and focus transitions in the headless egui tests. Use the actual notification recording for withdrawal and activation. [Headless notification tests](../crates/gui/src/app/tests/notify.rs) |
| Mailbox | Offline delivery is a candidate at the CLI boundary. Keep the real mailbox restart, peer identity, missing local key file, journal, and compaction observations in that harness. [Mailbox process tests](../crates/cli/tests/cli/mailbox.rs) |
| Runtime, store, state, and keys | Keep replay order, on-disk versions, atomic replacement, byte-for-byte content, and partial-write failure in typed Rust fixtures. Consider a behaviour example only for a complete operation such as an upgrade across a real restart. |
| API, net, proto, and crypto | Keep framing limits, handshake mechanics, pinned encodings, canonical bytes, crypto vectors, properties, and fuzz targets. Assess a separate feature only when the behaviour crosses the transport or API boundary and has a reader-facing rule. |

The larger crate-by-crate inventory and the original matched experiment
remain in the [test legibility review](test-legibility-review.md).

## Step consolidation

At the consolidation checkpoint the runner had 71 step functions, down from
79. Rust runner,
step, and fixture source fell from 1,307 to 1,270 physical lines. The
14 feature files have 409 lines, up from 381, at that checkpoint and execute 19 scenarios.
The additional feature text names the messages that each rule acts on and
includes the explicit-mention scenario.

One send binding supports
plain messages, replies, and mentions in setup and in actions. Admission
uses the same binding with full history or access from the time of the
grant. History and addressed-message checks share their respective empty
and populated forms. Sending, revoking access, and changing a forge link
share the exact role-refusal assertion. The assertion first checks which
operation produced the result. Helper grants still check whether the node
stored an entry.

One registry holds message IDs for reads, edits, retractions, replies,
Activity, and cursor checks. The original text identifies a message within
a scenario. Sending registers the returned ID. Editing changes the visible
text without changing that reference. Empty and populated collections use
the same checks for each observation. An exact list of addressed IDs, a
message body held by a replica, and the text a participant can read remain
distinct observations.

The later [feature language review](bdd-best-practices.md#give-the-feature-and-the-scenario-different-jobs)
applied the same distinction across all features. Operator policy remains a
stateful example, and admin moderation and seat succession now each have a
separate case. Delegation keeps its own case. Every case still uses the
same retraction steps and the original replica body assertions.

The explicit-mention feature compares two observations on the same replica.
Ben reads both messages in channel history. His addressed read returns the
message with a structured mention. Both messages contain `@Ben` as text.
The scenario compares message IDs in the addressed read and compares the
addressed index with a scan. The native simulator case checks membership
agreement and the count and equality of valid entries separately.
[Explicit mentions](../crates/node/tests/features/threads/mentions.feature) ·
[Replica agreement](../crates/node/tests/sim.rs)

## Feature gap review

The following are gaps in the executable specification. Each listed rule
has an existing Rust witness. The review prioritises cases where a reader
could otherwise infer a broader rule from the current features.

| Priority and missing example | What should the feature prove? | Existing witness and reusable steps |
|---|---|---|
| 1. Retracting an entry after membership changes | A removed writer cannot retract an earlier entry. An authorised moderator can retract an eligible entry. Verify a member's readable view and the mailbox's header and body separately. The current authority table covers roles and delegation but only an active membership state. | Reuse revoke, retract, synchronization, and body observations. Add mailbox authorization and a header-presence observation. [Removal and mailbox retraction](../crates/node/tests/sim/revisions.rs) |
| 2. Sub-channel subscription and mention delivery | A subscriber receives the exact message. A mentioned non-subscriber receives an addressed notice and no message body. A later subscription fetches the missed message. The forge feature exercises configuration alone. | Reuse participant setup, sub-channel creation, sends, and synchronization. Add subscription and notice-target steps. Keep tagged replay and pathless-ID checks in Rust. [Subscription tests](../crates/node/tests/sim/subchannels.rs) |
| 3. Lease reassignment and fencing | An arbiter assigns the next requester after the holder expires. The old token can no longer finish the work, and another replica reads the same holder. The quorum feature only covers a vote deadline. | Reuse actor, sync, and explicit deadline language. Add named requests and grants. Preserve generated arrival-order and fencing properties. [Lease tests](../crates/node/tests/sim/contracts.rs) |
| 4. Permanent membership after demotion or departure | A demoted member stays in the channel, keeps its old messages and helpers, and loses the ability to make new writes. The observer and helper features cover related actions with different outcomes. | Reuse admission, named histories, role refusals, and membership observations. Add the demotion operation and define the cutoff explicitly. [Demotion and helper tests](../crates/node/tests/sim/subs.rs) |
| 5. Recovery and successor history | A recovered owner can open entitled history after cutover. A newly admitted successor member cannot read the predecessor's history. Show who serves the history and at what point the successor becomes writable. | Reuse named participants and history observations. Use the existing signed enrollment, cutover, and archive fixtures to add recovery actions. Keep byte-level archive and compatibility checks in Rust. [Recovery and history delivery](../crates/node/tests/owner_migration.rs) |
| 6. Offline delivery through a keyless mailbox | A sender and recipient can be online at different times and still exchange a message. The mailbox holds encrypted entries and lacks a participant identity. | Reuse sends and named replica observations. Add a mailbox fixture and explicit online intervals. Preserve encrypted envelope and per-peer retention checks. [Mailbox simulator tests](../crates/node/tests/sim/mailbox.rs) |
| 7. Direct-channel privacy and restart | The peers reuse the same direct channel and a third party receives nothing. A restarted replica can still read its entitled history. | Reuse participants, reads, and sync. Add named direct channels and a journal-backed restart. Keep the suite matrix, replay and recovery mechanics, and real relay separate. [Direct exchange](../crates/node/tests/sim.rs) · [Restore tests](../crates/node/tests/sim/restart.rs) |

A separate edit-policy example would improve the edit feature's scope.
The current feature proves that the author can edit and that retraction
prevents further edits. Exact refusals for another author, an expired edit
window, a reaction, and disabled edits are in
[the native revision tests](../crates/node/tests/sim/revisions.rs).
An outline can share the author and channel setup for independent cases.
The clock boundary and non-chat envelope setup warrant distinct actions.
