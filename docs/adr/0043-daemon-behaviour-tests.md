# ADR 0043: Migrate daemon behaviour tests to executable Gherkin

## Status

Proposed. Offline migration policy pins, bootstrap locks, vote retries,
signing holds and release, abandonment, and retired voting keys have
executable scenarios. Signing markers, saved-state upgrades, backups,
owner contact configuration and exchange, delegation adoption, program
replacement, helper-key removal, profile status, and helper authority
also have scenarios. Local socket wait coverage is pending.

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
That integration target runs the profile and helper authority scenarios
over a real socket. Saved state, signing markers, program replacement,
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
| `server/waiting.rs`: `publications_wake_only_the_matching_reader_and_stream` | Split. A wait over a local socket that wakes only for its own reader, channel, and sub-channel becomes an outline. The keying of `Watches` stays in Rust: an internal index with no caller action. |
| `publication_during_a_query_is_observed_before_the_deadline` | Rust: non-linear control. The check closure branches on its first call to publish during the query. |
| `server/precedence.rs`: `a_dispatch_goes_first_until_it_returns` and `a_caller_blocked_on_the_lock_goes_first` | Rust: non-linear control. Spawned tasks and threads coordinate through channels and a `yield_now` loop. |
| `nothing_pending_yields_nothing`, `a_long_dispatch_holds_datagrams_back_for_the_limit_only` | Rust: internal scheduling primitives with no caller action. |
| `server/sorted_json.rs`, 3 tests | Rust. Each case is a Rust type serialized against `serde_json`, so a new case needs new Rust code and an Examples row adds nothing. |
| `server/connection.rs`: `a_result_as_text_gives_the_line_of_its_value` | Rust: internal fast path with no caller action. |
| `server/profile.rs`: `revision_keys_differ_by_nonce_tag_and_revision` | Rust: internal deduplication key with no caller action. |
| `tests/local_requests.rs`: `a_client_that_reads_no_answer_holds_back_no_datagram` | Rust: measurement. It compares delivery time over 30 messages with and without a client that reads nothing. |
| Benchmarks: `benchmark_addressed_waits`, `benchmark_reads`, `benchmark_peer_list`, `benchmark_busy_ingress` | Rust: measurement. |

Local socket scenarios cover a bound helper's channel scope and
authority, and the expiry and clearing of a published profile status.
Wait admission and wake-up remain part of this migration.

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
AIRC_DAEMON_SCENARIO=offline_migration_vote cargo test --locked -p airc-daemon --test migration
AIRC_DAEMON_SCENARIO=signing_marker cargo test --locked -p airc-daemon --lib state::signing::behaviour::scenarios
AIRC_DAEMON_SCENARIO=program_replacement cargo test --locked -p airc-daemon --lib program::behaviour::scenarios
AIRC_DAEMON_SCENARIO=saved_state_upgrade cargo test --locked -p airc-daemon --lib state::saved::behaviour::scenarios
AIRC_DAEMON_SCENARIO=daemon_backup cargo test --locked -p airc-daemon --test backup
AIRC_DAEMON_SCENARIO=helper_key_removal cargo test --locked -p airc-daemon --lib state::subs::behaviour::scenarios
AIRC_DAEMON_SCENARIO=profile_status_current cargo test --locked -p airc-daemon --lib server::profile::behaviour::scenarios
AIRC_DAEMON_SCENARIO=socket_profile_status cargo test --locked -p airc-daemon --test local_requests profile::scenarios
AIRC_DAEMON_SCENARIO=socket_helper_authority cargo test --locked -p airc-daemon --test local_requests authority::scenarios
AIRC_DAEMON_SCENARIO=owner_contact_configuration cargo test --locked -p airc-daemon --lib owner_contacts::behaviour::scenarios
AIRC_DAEMON_SCENARIO=owner_contact_history cargo test --locked -p airc-daemon --test owner_contacts behaviour::scenarios
AIRC_DAEMON_SCENARIO=delegation_adoption cargo test --locked -p airc-daemon --test owner_contacts adoption::scenarios
```

The migration record maps the replaced assertions and records the
negative checks.
[Daemon migration record](../crate-behaviour-migration.md#daemon)
