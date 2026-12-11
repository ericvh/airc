# ADR 0043: Migrate daemon behaviour tests to executable Gherkin

## Status

Accepted on 2026-12-11. The executable features and their bindings
cover offline migration, signing markers, saved state, backups, owner
contacts, delegation adoption, program replacement, helper keys,
profile status, local socket authority, and waits.
[Daemon features](../../crates/daemon/tests/features)

## Context

`airc-daemon` owns local requests, service transitions, saved state,
owner contacts, program replacement, and offline migration signing. A
daemon rule can depend on when the journal stores a vote, which file a
process reopens, or what a local client is allowed to do.
[Daemon reference](../daemon.md) ·
[Daemon crate contract](../../crates/daemon/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained the daemon tests at the local socket or state-machine boundary,
including evidence that a change is committed before the response and
that a retry is persisted. A scenario can keep both boundaries, read the
journal, and observe a response, a reopen, and the state after it. Under
the [decision rule](../crate-behaviour-migration.md#decision-rule) those
are not reasons to retain Rust. This ADR replaces that disposition.

The original suite included four ignored benchmarks. The review found
these coverage gaps.

- Saved-state upgrade rows check different things: file mode only for
  version 1, the newest field's round trip only for versions 3 and 4.
  No row has a malformed body under a supported version 2–5, and no
  test upgrades when the backup path already exists.
- `owner-contacts.yaml` has no row for version 0, a missing version, or
  a non-integer version, which `state.json` tests have.
- The original signing-hold tests covered a new journal file under the
  location scope and an earlier position under the full scope. They
  did not cover offline position retention or a journal that is both
  a new file and older. The device-number test passed without a check
  on platforms that supply no journal identity.
- An offline authority under a signing hold is tested for `endorse`
  only, not for `pin_policy` or `abandon`.
- Backup never runs with a journal present.
- Authority, wait admission and wake-up, and profile expiry have no test
  over a local socket in this crate. Profile expiry is tested only
  through `current()` and wait selectivity only on `Watches`.

## Decision

Migrate the daemon tests into features under
`crates/daemon/tests/features/<subject>/`. Request scenarios use the
in-process daemon over real local sockets. Stopped-daemon scenarios use
the offline authority, state directory, and journal.

The offline authority, journal, keys, backup, and identity adoption are
public under `airc_daemon`, so the migration, backup, adoption, and
owner-contact exchange bindings run in an integration target beside
[local_requests.rs](../../crates/daemon/tests/local_requests.rs).
That integration target runs the profile, helper authority, and wait
scenarios over real sockets. Saved state, signing markers, program replacement,
the profile status clock check, helper-key removal, and owner-contact
configuration use `pub(crate)` items. Their bindings and runners
live in the crate's test modules.

A scenario that sends a request, reopens the daemon, and reads the
journal observes that the response's effect was stored. It does not
establish that the commit preceded the response; the binding review
records which scenarios rely on that order.

| Source | Disposition |
|---|---|
| `state/saved.rs`, 9 tests | Scenarios and outlines in `saved-state/upgrade.feature`. The unversioned fixture and versions 1–6 have the same upgrade observations. Separate cases cover malformed supported bodies, newer headers with unfamiliar bodies, and backup reuse or refusal. |
| `state/subs.rs`, 1 test | `helpers/removal.feature` checks live removal, refusal to replace the file, and persistence after retry. The other helper's encrypted record remains readable. |
| `src/owner_contacts.rs`, 3 tests | Outlines in `owner-contacts/configuration.feature` for the document version, route form, and endpoint pin or refusal. |
| `refused_configuration_does_not_commit_a_partial_pin`, `configured_contacts_exchange_and_keep_verified_history_after_restart`, and `only_owner_frames_are_sent_and_private_routes_stay_out_of_discovery` | Scenarios in `owner-contacts/history.feature` over real local sockets and the journal. |
| `refused_live_adoption_preserves_the_active_chain_and_its_file` and `offline_adoption_checks_owner_evidence_in_the_tail_and_checkpoint` | Scenarios in `identity/adoption.feature`, with an outline over the location of owner evidence: configuration, journal tail, or checkpoint. |
| `backup.rs`, 2 tests | Destination outlines and a live journal snapshot in `backup/backup.feature`. |
| `program.rs`, 9 tests | Scenarios with a table of program files seen by successive checks and a table of outcomes, and outlines for `--version` and `daemon check` output, in `program/replacement.feature`. The Unix cases check executable metadata, both subprocess limits, failure exit status, and replacement during either subprocess. |
| `server/profile.rs`: `expired_and_cleared_statuses_are_not_current` | The `profile/status.feature` outline controls the exact clock boundary. Socket scenarios check the profile and both channels before and after expiry, after clear, and across restart. |
| `state/signing/tests.rs`, 7 tests | Scenarios in `signing/marker.feature` compare journal location and position, replay a durable hold, distinguish channel and whole release, and check marker records and versions. |
| `state/migration/tests.rs`: `offline_migration_votes_survive_restart_and_compaction` | Split. The vote, reopen, compaction, and identical retry become a scenario in `migration/offline-vote.feature`. A full node refusing to restore the authority's checkpoint stays in Rust: an internal replay call with no caller action. |
| `a_signing_hold_refuses_a_new_vote_lock_and_keeps_an_existing_one` | The portable offline scenario replays a hold, refuses new and conflicting votes, and verifies that a matching retry keeps one lock. The copied-journal scenario releases the hold over the local socket and verifies that a first vote succeeds after reopening. |
| `an_offline_authority_whose_journal_is_another_file_holds_new_votes`, `an_offline_abandonment_survives_restart_and_compaction`, and `migration_signing_honors_and_persists_configured_retirement` | Scenarios in `migration/offline-vote.feature`. |
| `a_trusted_migration_policy_cannot_be_replaced` | Split. The offline scenario checks the refused second policy and reads back the original before and after reopening. The native test covers pending reservations and direct record replay. |
| `migration_bootstrap_lock_survives_journal_replay_and_compaction` | Split. The scenario checks replica approval after replay and offline pinning after compaction. The native test checks that checkpoint version 6 refuses the lock and version 7 accepts it. |
| `migration_vote_is_unavailable_until_durable_replay` | Rust. It drives the Node's `prepare_migration_vote` and `restore` states, which no daemon caller performs; the observable result is in the offline vote scenario. |
| `server/approval.rs`, 2 tests | Rust. The private approval table is exercised with exact token bytes, independent clocks, and controlled occupancy through the capacity boundary. The MCP approval workflow is verified in [ADR 0074](0074-mcp-message-delivery.md#verification). |
| `server/compact.rs`, 2 tests | Rust. The private reference table uses independent clocks and controlled occupancy. The issued capability check fixes the exact deadline and the keys compared at that boundary. Request workflows are verified in [ADR 0069](0069-compact-post-quantum-key-sharing.md#verification). |
| `server/waiting.rs`: `publications_wake_only_the_matching_reader_and_stream` | Split. The stream outline and the addressed inbox case in `local-requests/wait.feature` check that the socket replies only for matching entries. The native `Watches` test checks which subscriptions receive notifications. |
| `publication_during_a_query_is_observed_before_the_deadline` | Rust: non-linear control. The check closure branches on its first call to publish during the query. |
| `server/precedence.rs`: `a_dispatch_goes_first_until_it_returns` and `a_caller_blocked_on_the_lock_goes_first` | Rust: non-linear control. Spawned tasks and threads coordinate through channels and a `yield_now` loop. |
| `nothing_pending_yields_nothing`, `a_long_dispatch_holds_datagrams_back_for_the_limit_only` | Rust: internal scheduling primitives with no caller action. |
| `server/sorted_json.rs`, 3 tests | Rust. Each case is a Rust type serialized against `serde_json`, so a new case needs new Rust code and an Examples row adds nothing. |
| `server/connection.rs`: `a_result_as_text_gives_the_line_of_its_value` | Rust: internal fast path with no caller action. |
| `server/profile.rs`: `revision_keys_differ_by_nonce_tag_and_revision` | Rust: internal deduplication key with no caller action. |
| `tests/local_requests.rs`: `a_client_that_reads_no_answer_holds_back_no_datagram` | Rust: measurement. It compares delivery time over 30 messages with and without a client that reads nothing. |
| Benchmarks: `benchmark_addressed_waits`, `benchmark_reads`, `benchmark_peer_list`, `benchmark_busy_ingress` | Rust: measurement. |

Local socket scenarios cover a bound helper's channel scope and
authority, profile status expiry and clearing, and wait scope, timeout,
revocation, reserved status access, and ordinary capacity recovery.

Start with `offline_migration_votes_survive_restart_and_compaction`: an
offline vote and the same vote on retry after journal reopen and
compaction. Add the conflicting vote from the same steps. Signing-hold
steps reuse the Node wording for restarting from an older journal,
sending, and releasing the hold. Owner-contact steps reuse the Node
relay wording, and restart steps reuse the CLI wording. Keep remote
contact exchange through processes and other cross-interface journeys in
the integration study. Apply the [BDD guide](../bdd-best-practices.md)
and the [crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features make persistence and authorization boundaries explicit,
and the outlines show which versions, journal changes, and destinations
are covered. A replay or compaction step visits the real daemon path.
The Node scenarios continue to cover authority rules at the Node
boundary.

The retained Rust checks cover measurements, internal invariants, and
tests with non-linear control. The scenarios use `airc-testing` as a
development dependency and check step matching at run time.
[ADR 0047](0047-shared-behaviour-test-crate.md)

## Verification

`cargo test --locked -p airc-daemon` runs the daemon targets. The
pre-migration run at `609ea18` passed 61 tests and ignored four.
Select the migrated features with these commands.

```sh
cargo xtask scenario daemon-migration offline_migration_vote
cargo xtask scenario daemon-signing signing_marker
cargo xtask scenario daemon-program program_replacement
cargo xtask scenario daemon-saved-state saved_state_upgrade
cargo xtask scenario daemon-backup daemon_backup
cargo xtask scenario daemon-helper-keys helper_key_removal
cargo xtask scenario daemon-profile-clock profile_status_current
cargo xtask scenario daemon-profile socket_profile_status
cargo xtask scenario daemon-helper-authority socket_helper_authority
cargo xtask scenario daemon-wait socket_wait
cargo xtask scenario daemon-contact-settings owner_contact_configuration
cargo xtask scenario daemon-contact-history owner_contact_history
cargo xtask scenario daemon-adoption delegation_adoption
```

The migration record maps the replaced assertions and records the
negative checks.
[Daemon migration record](../crate-behaviour-migration.md#daemon)
