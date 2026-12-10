# Node behaviour test migration

Implementation record for [ADR 0039](adr/0039-node-behaviour-tests.md).
The `sim` target runs seeded replicas and signed recovery fixtures.
The `iroh` target drives real loopback endpoints through a relay.
Cargo discovers both targets normally. [Node scenarios](../crates/node/tests/features) ·
[Feature authoring guide](bdd-best-practices.md) ·
[Workspace assessment](workspace-behaviour-assessment.md)

## Assertions carried over

| Replaced Rust example or pilot case | Scenario tags and Rust checks | Assertions exercised |
|---|---|---|
| Retraction authority matrix and four Rust pilot counterparts | `enable`, `disable`, `author_retraction`, `delegation`, `operators`, `edit_then_retract` | Exact authority and moderation outcomes, retained and discarded bodies, corrected remote text before retraction, and the exact reason the node refuses a later edit. |
| `a_removed_member_cannot_retract_and_a_mailbox_discards_the_body` | `retraction_after_removal`, `mailbox_retraction` | The removed writer's retraction fails for lack of a usable key. Alice can still read the exact message. Separately, an authorized moderation removes the body held by the mailbox and preserves the header of the same entry. [Removal](../crates/node/tests/features/sim/retraction/removal.feature) · [Mailbox](../crates/node/tests/features/sim/retraction/mailbox.feature) |
| `edits_are_refused_outside_their_rules` | `edit_author`, `edit_policy_admin`, `edit_policy`, and the native edit checks | The node refuses an edit from another writer, a writer's policy change, and the author's edit after the admin's policy reaches the replica. The native checks retain the reaction-target error, exact edit-window boundary, and both settings in the replicated policy. [Edit permissions](../crates/node/tests/features/sim/edits/permissions.feature) · [Native revisions](../crates/node/tests/sim/revisions.rs) |
| `a_new_member_gets_full_history_or_new_messages_only` | `history_access` and `limited_history_preserves_membership_and_accepts_new_writes` | The scenario compares the new member’s exact readable history before and after the full history grant. The native test checks the two earlier envelope IDs, held entry counts, membership agreement, and delivery of the restricted writer’s new message. [Native simulator test](../crates/node/tests/sim.rs) |
| `an_observer_reads_everything_and_cannot_be_removed` | `observer`, `observer_writer`, and the native creation retry test | The native test checks same-key retries and different-key channel creation. The observer retains readable history and its permanent reader role after revocation. The node refuses a send with the role error and accepts a send after a writer grant. |
| `a_writer_admits_a_sub_identity_that_reads_from_its_admission_on` | `helper_history` | Helper key and expiration returned by admission, role and history at both replicas, issuer, owner, participant kind, and exact channel history visible to each identity. |
| `an_operator_cannot_grant_its_helper_full_history_or_an_elevated_role` | `helper_grant` | Both grant attempts use the signed chain and return the role error, neither emits a stored record, and the helper still has no readable history. |
| `a_member_removes_its_own_sub_identity_and_leaving_removes_them_all` | `helper_revocation`, `helper_removal` | The non-issuer receives the role error, the issuer can remove its helper, leaving removes the issuer and its helper, earlier history remains, and the replicas agree on the valid entry set. |
| `a_sub_identity_is_removed_when_its_sub_delegation_ends_unless_renewed` | `helper_expiry`, `helper_unrenewed_expiry`, `helper_grace_period`, and the native expiry tests | The issuer removes an unrenewed helper at its deadline. A renewed helper can write at 61 minutes after admission, past its original deadline. The admin can remove an expired helper after the grace period. The native expiry tests check the millisecond boundary and retained history. The same grant on retry and the non-issuer refusal are checked only by `helper_renewal_checks_issuer_and_retry_key`; no scenario asserts them. [Expiry tests](../crates/node/tests/sim/subs.rs) |
| `replies_address_the_identities_that_watch_their_thread` | `thread_default_watch`, `thread_start_watch`, `thread_watch`, and the native watch choice test | Exact addressed message IDs, equality of indexed and scanned addressed reads, root resolution from a nested reply, implicit and explicit watch states, mention after opting out, Activity flags, and resetting to the default. [Watch choice test](../crates/node/tests/sim/social.rs) |
| `a_hidden_retraction_shows_a_placeholder_only_for_a_thread_head` | `thread_placeholder` | A standalone hidden message disappears, a hidden thread root has a placeholder without content, and the thread still has the same root ID and one reply. |
| `activity_groups_other_reactors_and_keeps_mentions_and_watched_replies` | `activity_reactions`, `activity_addresses`, `activity_order` | The examples check grouped reactions, exact event membership, and the named order of entries delivered at different times. The native Activity test checks descending composite keys. |
| `an_identity_s_own_entries_are_never_unread_to_it` | `unread` | The participant's own message leaves its baseline count unchanged, and the other participant's message adds one. The cursor example checks the reset after a participant marks all entries as read. |
| `marking_a_message_unread_moves_the_cursor_back_to_just_before_it` | `read_cursor` | The cursor and method result identify the position before the target, the read suffix has the exact IDs in order, a later target keeps the cursor in place, and a message in a different channel causes no change. Acknowledging again clears the count. |
| `an_owner_counted_vote_finishes_without_more_input_after_the_deadline` | `quorum_deadline` | The vote is open after the single ballot. Processing the deadline over the same replica ticks and sync rounds decides against the vote on all four replicas, with the same declaration ID. |
| `administrators_alone_set_the_forge_of_a_channel_and_its_subchannels` | `forge_links`, `forge_link_scope` | An operator creates a sub-channel. Both link changes receive the role error from the operator. A remote participant reads the administrator's exact provider, address, and repository values, then sees each link removed. With both links present, clearing the sub-channel link leaves the channel link in place. |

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

## Dispositions by Node test family

The retained column below records the disposition before ADR 0039 was
amended. [Classification under the decision rule](#classification-under-the-decision-rule)
replaces it.

| Owning tests | Executable behaviour | Specialised Rust coverage retained |
|---|---|---|
| `sim.rs` | Member grants, revocation, permanent observers, privacy, history visibility, direct messages, quota, participant ownership and reply limits | Simulated loss, duplication and partition convergence, signature and malformed packet inputs, exact retries, suite parity and sealed bodies |
| `sim/keys.rs`, `sim/subs.rs`, `sim/subchannels.rs` | History across membership changes, backup-admin key recovery, helper lifecycle, sub-channel subscription and forge scope | Signed recipients, missed wraps, delivery batch limits, epoch convergence, expiry boundaries, tagged replay, and exact sub-channel IDs |
| `sim/format.rs`, `sim/social.rs`, `sim/revisions.rs` | Addressing, watches, unread, Activity, forwarding, edits and moderation, notices, placeholders and restored bodies | Arrival and author times, reverse replay, cursor positions, edit and retraction ordering, migration compatibility, exact update IDs and body/header boundaries |
| `sim/contracts.rs`, `sim/quorum.rs`, `sim/rotation.rs` | Assignment, expiry, renewal, voting deadlines and authority across seat transfers | Receipt and arrival order, resolver properties, fencing, electorate reconfiguration and signed conflict proofs |
| `sim/attachments.rs`, `sim/bare_headers.rs`, `sim/checkpoints.rs`, `sim/restart.rs` | File content after resend, retained headers and visible placeholders, readable history and forwarding across restart | Exact attachment piece IDs and digests, journal and checkpoint bytes and versions, incremental replay, pruned and refetched entries, and sync coverage for runs of bare headers |
| `sim/mailbox.rs` | Delivery across non-overlapping online periods, body removal at the mailbox, one-off older history reads | Mailbox registration, ciphertext and suite checks, epoch transfer, retention floors and response batching |
| `sim/migration.rs`, `sim/suite_migration.rs`, `sim/signing_hold.rs` | Writable successor, pending resend and retry, successor discovery after upgrade, recovery from a stale journal through a peer or owner release | Proof and frontier verification, journal ordering, old protocol encodings, refused or competing cutovers, missing file rollback, and signing floor records |
| `owner_history.rs`, `owner_migration.rs` | Retired delegation, detached contact recovery, direct successor, entitled source history and archive recovery | Signed historical fixtures, replay, owner forks and graph exchange, pin and key validation, archive sizing and part verification, roster and proof construction |
| `iroh.rs` | Group access, direct-message privacy and detached owner recovery through a real relay | Signed v1 fixture, endpoint address restrictions, exact message IDs, and proof that owner recovery leaves both channel journals empty, asserted by the relay bindings |
| Node unit tests, `sim/acl_benchmark.rs`, `sim/benchmark.rs`, and the owner migration benchmark | The scenario suite exercises the public Node rules above | Keep generated histories, ACL ancestry, contract resolver order, framing, expiry, range and work bounds, canonical encoding, and benchmarks in Rust |

The [workspace assessment](workspace-behaviour-assessment.md) records the
CLI pilot and separate decisions for other boundaries.

## Classification under the decision rule

The amended [ADR 0039](adr/0039-node-behaviour-tests.md) retains a Rust
test only for a reason the
[decision rule](crate-behaviour-migration.md#decision-rule) names. Every
remaining Node Rust test was classified again; the two Cucumber runners
are excluded.

| Result | Tests |
|---|---:|
| Migrate to scenarios; about 60 extend an existing scenario | 168 |
| Split into a scenario and a retained check, or between two scenarios | 19 |
| Retain in Rust | 20 |
| Remove: an existing scenario already covers it | 3 |
| Total | 210 |

Retained tests:

| Reason | Tests |
|---|---|
| Generated cases | `acl::ancestry::derived_ancestry_matches_arrival` and `acl::tests::extension::extending_the_kept_pass_matches_a_full_resolution` (proptest); `channel::replication` `normalized_ranges_contain_the_positions_the_reported_ones_do`, `normalized_ranges_hold_any_reported_position`, `sparse_sync_windows_cover_gaps_and_keep_the_correct_heads`, and `sync_windows_page_bare_positions_with_the_held_ones` (loops over every position or proptest); `contract::properties` `leases_respect_the_contract` and `leases_do_not_depend_on_arrival_order` (proptest); `sim::replicas_converge_after_loss_duplication_and_reordering` (25 seeds with random loss and duplication) |
| Non-linear control | `sim/bare_headers.rs` `a_long_run_of_retracted_headers_does_not_stall_catch_up`, `a_restarted_member_keeps_syncing_past_retracted_headers`, `attachment_pieces_of_retracted_messages_do_not_stall_catch_up`, and `a_sync_9_peer_is_not_sent_bare_headers_in_a_log_walk`, which repeat sync until caught up and fail after 20 idle rounds |
| Internal calculation with no reader and no variants | `channel::replication::a_stored_entry_updates_the_summary_as_a_rebuild_would` (cache against rebuild); `node::sync::signatures_fit_the_framing_bound` (every suite against a constant) |
| Measurement | `benchmark_membership_history`, `benchmark_delivery_and_catch_up`, `benchmark_read_pages`, `benchmark_retractions`, and `benchmark_history_archive` |

The retained parts of splits are generated cases in
`subchannel::paths_and_field_revisions_converge_in_different_arrival_orders`
(every rotation), `node::names::invalid_frames_are_checked_once_per_interval_per_endpoint`
(computed check times), `sim/contracts.rs`
`an_arbiter_reassigns_an_expired_lease_and_readers_converge` (lossy
rounds), and `owner_history.rs`
`recovery_supersedes_competing_rotations` (six computed orders);
non-linear control in `sync_9_and_sync_10_peers_converge_past_retracted_headers`;
and the incremental-equals-full checkpoint check in `sim/checkpoints.rs`.

Already covered and removed: `sim::entries_written_after_a_revoke_are_void`
(`late_write_after_revocation`), and `sim/revisions.rs`
`a_hidden_placeholder_kept_by_a_forward_survives_a_restart`
(`forward_placeholder_restart`) and
`a_retraction_voided_by_a_concurrent_removal_gives_the_body_back`
(`restored_retraction`).

The earlier retained column cited exact retries, signed and malformed
inputs, suite parity, sealed bodies, signed recipients, expiry
boundaries, tagged replay, exact IDs, arrival and author times, cursor
positions, journal and checkpoint bytes and versions, mailbox
ciphertext, proof and frontier verification, journal ordering, old
encodings, signed historical fixtures, and roster and proof
construction. Each is a step or an Examples row under the decision
rule. The fixed ACL graphs, contract resolutions, lease receipts, and
replication range tables in the unit tests become outlines with bindings
in the crate's own test modules. `node::names` and `node::versions`,
which the earlier record did not list, become `network/names.feature`
and `network/versions.feature`.

Laid out as Examples rows, the tests show these gaps:

- Arrival-order tests cover 3 of 24 orders, and five sub-identity refusal
  rules share one assertion.
- `grants_raise_and_never_lower` and `non_admins_cannot_grant` test one
  role each.
- Direct privacy, mailbox delivery, and suite migration lack suite rows;
  no row substitutes a hybrid suite for a hybrid suite or migrates a
  post-quantum direct channel.
- Boundaries one millisecond before the helper and backup-admin
  deadlines, the edit window plus one millisecond, and reaction targets
  have no scenario row.
- Checkpoint versions 3, 8, 9, 11, and 13 and the restore path for
  arrival times have no row.
- Retraction authority covers delegation depth 1 only and has no
  permanent-observer row; invalid task updates, refused forwards, and
  date anchors have no row.
- The contract resolver's `margin_ms` and release by the arbiter have no
  case; the incomplete lease view has no complete-view row.
- Owner history has no row for too few endorsements, a non-canonical KEM
  key, or watch expiry; owner migration has no three-claimant row and no
  archive part from another source.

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
the same checks for each observation. An exact collection of addressed IDs, the parts of a message held by a
replica, and the text a participant can read remain distinct observations.

The later [feature language review](bdd-scenario-structure.md#give-the-feature-and-the-scenario-different-jobs)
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
[Explicit mentions](../crates/node/tests/features/sim/threads/mentions.feature) ·
[Replica agreement](../crates/node/tests/sim.rs)

## Scenario focus review

The history example uses nine steps to show the change in Ben's readable
history. The earlier example used seventeen steps. The thread watching
example had thirty-six steps. The example for explicit mentions after
stopping the watch has six steps after the shared background. Default
watching and starting a watch from a reply have separate scenarios.

The scenario focus pass ran 29 scenarios and 350 steps. Compared with the
previous feature language review, the feature files gained five lines,
the runner and bindings lost 100 lines, and focused Rust tests gained 229
lines. The test source grew by 134 lines in total. Rust tests retain the
exact helper expiry boundary, thread watch state, and history replication
checks described above.

## Synchronization review

The synchronization pass reduced the same 29 scenarios to 340 executed
steps. Policy changes and seat transfers now use the same explicit
synchronization step as other replica writes. The admin moderation
scenario keeps one synchronization to deliver the original messages to
Alice and another to deliver Alice's retraction to Dana. Removing either
in a temporary copy makes the scenario fail. In the quorum example,
Alice checks for Ben's yes vote before the deadline. [Admin moderation](../crates/node/tests/features/sim/retraction/authority.feature) · [Vote deadline](../crates/node/tests/features/sim/coordination/vote.feature)

## Revision permissions migration

Five scenarios replaced the combined removal and mailbox test and the
participant-visible assertions of the native edit rules test. The native
suite retains the exact edit-window boundary and non-chat target. This
batch removed 86 lines from the native tests, added 57 lines of bindings
and added 67 lines of feature text. The total test source grew by 38
lines. The simulator executes 35 scenarios and 390 steps.

Temporary copies failed at the expected step when the mailbox assertion
asked for the body, the retraction scenario omitted removal, or the edit
scenario omitted the policy change.

## Scenario review changes

Modern retraction examples require the exact signed header when the body
is gone. The two replies after a watch stops share one message and mention
table. The addressed read checks their membership without specifying
order. Helper renewal uses the simulated time for both the send and its
delivery. The Activity order example uses distinct delivery times and a
named sequence. The permanent observer feature separates revocation from
the writer grant and keeps channel creation retry assertions in Rust.
The node simulator executes 37 scenarios and 398 steps. Temporary
changes failed when a replica had never received the required header,
the Activity order was reversed, a reply gained an extra mention, the
helper renewal was omitted, or the observer did not get a writer grant.
[Authoring guide](bdd-best-practices.md)

## The 31-test simulator and recovery batch

Four Rust tests were replaced. The other 27 supply behaviour examples and
retain lower-level checks in their native targets. The scenarios use
the simulated network or the shared signed recovery fixtures. At that checkpoint the simulator ran 71 scenarios across 38 features,
up from 37 scenarios across 18 features.
All 33 added scenario tags also pass individually. Six deliberately
changed examples fail at the target assertions for revocation,
subscription delivery, renewal, cutover, recovered history, and upgrade.

| Source test | Scenario tag | Native coverage |
|---|---|---|
| `history_is_filtered_per_identity_on_a_shared_node` [sim.rs](../crates/node/tests/sim.rs) | `shared_node_history` | Exact delegation chain, expired grant and participant metadata |
| `entries_written_after_a_revoke_are_void` [sim.rs](../crates/node/tests/sim.rs) | `late_write_after_revocation` | Replica convergence and the refusal after the offline sender learns the revoke |
| `outsiders_receive_nothing_and_cannot_write` [sim.rs](../crates/node/tests/sim.rs) | `outsider_history` | Endpoint replay, forged entry rejection and malformed datagrams |
| `a_delegated_creator_is_recorded_under_its_owner` [sim.rs](../crates/node/tests/sim.rs) | `delegated_creator` | Retry after delegation renewal and channel-scoped delegation refusal |
| `demotion_preserves_helpers_history_and_rejects_late_writes` [subs.rs](../crates/node/tests/sim/subs.rs) | `demotion_to_reader` | Concurrent writes, key metadata, valid entries and checkpoint restore |
| `removing_an_issuer_removes_its_sub_identities_in_the_same_epoch` [subs.rs](../crates/node/tests/sim/subs.rs) | `issuer_revocation` | Epoch recipients, a late write and validity convergence |
| `a_helpers_issuer_retracts_its_entries_and_is_told_of_moderation` [revisions.rs](../crates/node/tests/sim/revisions.rs) | `helper_issuer_retraction`, `helper_moderation_notice` | Replaced |
| `a_hidden_retraction_is_reported_to_a_reader_that_read_the_message` [revisions.rs](../crates/node/tests/sim/revisions.rs) | `hidden_retraction_update` | Replaced |
| `a_retraction_in_a_subchannel_is_reported_to_its_readers` [revisions.rs](../crates/node/tests/sim/revisions.rs) | `subchannel_retraction_update` | Replaced |
| `a_notice_waits_until_its_direct_channel_can_be_written` [revisions.rs](../crates/node/tests/sim/revisions.rs) | `pending_moderation_notice` | Pending notice records and checkpoint versions |
| `a_hidden_placeholder_kept_by_a_forward_survives_a_restart` [revisions.rs](../crates/node/tests/sim/revisions.rs) | `forward_placeholder_restart` | Checkpoint-specific restore and revision metadata |
| `a_forward_names_its_original_and_reveals_it_only_to_readers_of_its_channel` [social.rs](../crates/node/tests/sim/social.rs) | `forward_access` | Wire version, retry identity and refusal to forward non-chat entries |
| `activity_keeps_only_task_updates_that_affect_a_readable_request` [social.rs](../crates/node/tests/sim/social.rs) | `task_activity` | Invalid update targets, authorization and composite order |
| `a_direct_channel_opens_for_a_member_of_a_shared_channel_and_is_keyed_by_the_first_entry` [sim.rs](../crates/node/tests/sim.rs) | `direct_confirmed_key` | Legacy envelope key proof and channel ID allocation |
| `direct_messages_reach_only_the_two_members` [sim.rs](../crates/node/tests/sim.rs) | `direct_privacy` | Suite parity, exact entry IDs and addressing flags |
| `a_mailbox_forwards_ciphertext_between_non_overlapping_members` [mailbox.rs](../crates/node/tests/sim/mailbox.rs) | `mailbox_offline_delivery` | Ciphertext, mailbox authorization, epoch transfer and removal effects |
| `a_node_restored_from_its_stored_envelopes_reads_the_same` [restart.rs](../crates/node/tests/sim/restart.rs) | `journal_history` | Restored entry identity, direct history and journal output |
| `a_named_arbiter_keeps_its_seat_for_the_contract` [rotation.rs](../crates/node/tests/sim/rotation.rs) | `arbiter_seat` | Replaced |
| `an_arbiter_reassigns_an_expired_lease_and_readers_converge` [contracts.rs](../crates/node/tests/sim/contracts.rs) | `lease_reassignment` | Fencing, partitions and unaccepted lease control entries |
| `a_restored_holder_renews_and_a_retried_release_does_not_reopen_the_request` [contracts.rs](../crates/node/tests/sim/contracts.rs) | `lease_restart_renewal` | Exact journal contents, release and retry identity |
| `quorum_leases_renew_at_half_life_only_when_requested` [quorum.rs](../crates/node/tests/sim/quorum.rs) | `quorum_auto_renew` | Signed renewal, fencing identity and certified clock samples |
| `subchannel_patterns_notify_unsubscribed_readers_and_allow_late_catch_up` [subchannels.rs](../crates/node/tests/sim/subchannels.rs) | `subscription_delivery`, `subscription_mention` | Subscription metadata, cursor isolation, request identity and archive behavior |
| `agents_stop_replying_to_each_other_at_the_hop_limit` [sim.rs](../crates/node/tests/sim.rs) | `agent_reply_limit` | Incorrect hop claims, identity-specific reads and chain reset |
| `an_owner_over_its_quota_is_accepted_at_the_quota_rate` [sim.rs](../crates/node/tests/sim.rs) | `delivery_quota` | Throttle counters, the separate local allowance and valid entries |
| `a_rotation_keeps_the_owner_id_and_waits_for_an_active_vote` [rotation.rs](../crates/node/tests/sim/rotation.rs) | `vote_seat` | Stable owner identity, role and retry key |
| `retired_delegations_cannot_create_grants_but_existing_grants_replay` [owner_history.rs](../crates/node/tests/owner_history.rs) | `retired_delegation` | Raw admission, signed history replay and retry identity |
| `a_recovered_owner_receives_the_keys_of_its_source_history_in_the_successor` [owner_migration.rs](../crates/node/tests/owner_migration.rs) | `recovered_owner_history` | Delegated setup, exact roster entitlement and exclusion of later members |
| `a_device_holding_only_a_new_key_is_served_the_source_and_checks_delivered_keys` [owner_migration.rs](../crates/node/tests/owner_migration.rs) | `new_key_source_delivery` | Exact source frontier, retention and key validation |
| `a_history_archive_gives_a_new_key_the_source_keys_it_can_check` [owner_migration.rs](../crates/node/tests/owner_migration.rs) | `recovered_history_archive` | Fresh encapsulation, damaged archive, retry and partial epoch validation |
| `an_applied_cutover_closes_its_source_survives_restart_and_a_second_one_disputes_it` [migration.rs](../crates/node/tests/sim/migration.rs) | `channel_cutover` | Cutoff evidence, repeated application, restart and disputed successors |
| `a_peer_without_the_successor_suite_reports_it_and_joins_after_upgrading` [suite_migration.rs](../crates/node/tests/sim/suite_migration.rs) | `successor_suite_upgrade` | Offer counts, warning expiry, certificate identity and old-source history |

## Review of the new Node scenarios

The offline revocation example attempts delivery during the partition.
The vote, lease, and quota examples observe the boundary before the final
outcome. The vote and quorum lease steps advance the same simulator clock
for ticks and delivery. In Activity, a message written first arrives last.

The recovered device must hold the encrypted body and return no readable
history immediately before key delivery. The forwarding example observes
the same placeholder before and after journal replay. The cutover examples
show application and delivery, including the upgraded node learning the
successor before it follows the channel. The sub-channel notice example
checks an unmentioned reader too. The 71 scenarios now execute 754
steps. Nine temporary variants failed at their expected steps.
[BDD guide](bdd-best-practices.md)

## Follow-up acceptance coverage

| Source checks | Executable scenario tags | Native checks retained |
|---|---|---|
| `full_history_is_delivered_however_many_epochs_there_were`, `backup_admin_rekeys_at_the_end_of_the_grace_period` | `history_across_epochs`, `backup_admin_keys` | Multi-entry key bundles and exact signed rekey at the deadline |
| `history_cutoff_omits_old_epochs_but_can_fetch_a_single_older_entry` | `fetch_older_history` | Retention floor propagation, payload admission and checkpoint restore |
| `a_drafted_proposal_certifies_and_an_entry_outside_its_boundary_is_resent_once`, `a_resent_attachment_is_published_again_and_opens_in_the_successor_without_its_source` | `resend_attachment` | Exact certified frontier and multi-piece file references, refusal while signing is held and zero stored pieces when a resend fails |
| Stale journal signing and release in `sim/signing_hold.rs` | `signing_hold_peer_release`, `signing_hold_owner_release` | Checkpoint, journal and signing-floor records |
| Invalid moderation in `sim/revisions.rs` | `restored_retraction` | Revocation and retraction arrival order, body preservation and restart cases |
| `a_multi_part_archive_carries_more_than_four_mib_and_resumes_an_interrupted_import` | `resume_history_archive` | Archive geometry, part ordering, splicing refusals and byte limits |
| `a_direct_channel_migrates_to_the_direct_channel_of_a_recovered_party` | `direct_recovery` | Bootstrap and cutover journal records, roster derivation, and original channel key delivery |

Named history reads compare both IDs and text. Body-part checks include
the signed header ID. Simulator actions use the same clock as delivery,
and helper lifetimes are relative to the named helper's admission.
The revocation scenario synchronizes during the partition and checks the
removed writer's refusal after reconnection.

At this migration checkpoint the simulator ran 80 scenarios and 913
steps across 44 feature files.
All 78 tags selected passing examples. Empty, unknown, and invalid
UTF-8 selections failed.

## Real relay

The relay scenarios use endpoints without direct addresses, real
loopback transport, bounded waits, and explicit endpoint and driver
shutdown. The owner recovery scenario uses the original signed v1
enrollment and recovery bytes.
[Channel and direct messages](../crates/node/tests/features/relay/messaging.feature) ·
[Owner recovery](../crates/node/tests/features/relay/owner-contact.feature)

The two original native relay tests occupied 301 Rust lines. At the
migration checkpoint, the two Gherkin cases used 59 feature lines,
276 binding and support lines, 33 runner lines, and 232 fixture and
import lines. The migrated cases add exact message-ID checks and explicit
shutdown in both cases. Across six warm alternating sequential runs,
the native median was 1.692 s and the Gherkin median was 1.771 s.
The additional checks and shutdown are part of the latter measurement.

Each relay tag passed individually. An unknown tag, malformed selector,
wrong owner-key expectation, and undefined step failed. The incorrect
expectation and undefined step reported the owner-contact feature line.

```sh
cargo test --locked -p airc-node --test iroh
AIRC_NODE_RELAY_SCENARIO=relay_owner_recovery cargo test --locked -p airc-node --test iroh scenarios -- --exact
AIRC_NODE_RELAY_SCENARIO=relay_messages cargo test --locked -p airc-node --test iroh scenarios -- --exact
```

## Step and feature review

Shared simulator bindings send and read in named channels and sub-channels,
check replica message parts, and compare policy and lease results. The
relay target shares Node table validation and participant lists. Each
target drives its own boundary.

The feature review groups identical observations for several readers,
keeps independent permission decisions in labelled table rows, and gives
each scenario the participants it needs. Read order, sync boundaries,
and exact refusal reasons stay explicit when they determine the result.

| Target | Matcher registrations before → after | Executed steps before → after | Scenarios |
|---|---:|---:|---:|
| Simulator | 188 → 167 | 913 → 902 | 80 |
| Relay | 18 → 18 | 28 → 22 | 2 |
| CLI thread watch | 10 → 10 | 31 → 32 | 2 |

The same 78 simulator tags selected passing examples. Temporary changes
to a sub-channel history expectation, a retraction body expectation, and
an edit result failed at their feature lines. An undefined step and empty,
unknown, and invalid UTF-8 selections also failed.
