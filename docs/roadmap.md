# Roadmap

This roadmap tracks delivery, sequencing, and outstanding verification.
The [architecture decision records](adr/README.md) capture the decisions,
their rationale, and the evidence behind them.

## Recommended next work

> "So 606 MB of footprint went to exchanging 32 MB that carried 0.65 MB of
> text. Classic moved 6.0 MB with a 37 MB footprint."

Sync is judged against the text it carries.
[ADR 0089](adr/0089-carry-text-not-overhead.md) sets the route and its
baseline: 251 MB of receiver footprint and 31.9 MB on the wire for 0.65 MB
of hybrid text. Its steps are implemented: returning to 4,000 hybrid
messages written in batches, the receiver's footprint fell from 199 MB to
24 MB, its CPU per message from 1,290 to 125 µs, and the bytes on the
wire from 6,388 to 1,757 per message, 1.45 times classic, with
[signed runs](adr/0090-signed-runs.md) (ADR 0090). Key updates name their
recipients (envelope version 22) and messages one request writes are
signed once (version 23), breaks for mixed channels agreed on 2026-12-13.
ADR 0089 is closed with step 1's three gates missed: the footprint
against the live heap (2.19 hybrid, against 1.5), allocations per entry
(55 KiB, against 30) and journal replay against a checkpoint row (2.9
times classic, against 2). Their routes are under its
[Remaining](adr/0089-carry-text-not-overhead.md#remaining): decoding a
sync batch's entries one at a time, a `Signed` that shares a run's
signature, and a replay that admits without decrypting, whose hybrid part
needs a body format without the author's key in the associated data.
Messages written one per request, as MCP `send` and the desktop write
them, are still signed one by one:
[ADR 0091](adr/0091-late-runs-and-grouped-writes.md), accepted and not
yet implemented, signs late runs over them after they are sent and groups
writes that arrive together.

[Sync pacing](adr/0086-paced-catch-up.md) (0086) comes first: its steps
are implemented and the checks before acceptance remain. Beyond 4,096
entries of one owner in one channel, catch-up is bound by the receiver's
quota of 32 entries per second, whose values have no recorded basis:
[ADR 0088](adr/0088-owner-quotas-from-measured-capacity.md) proposes
deriving them from measured capacity and making them a setting.
Archive and deletion (0075) proceeds separately. After
[private references and introductions](#private-references-and-introductions)
(0078) and [MCP message delivery](#mcp-message-delivery) (0074), the
coordinated work continues on [test coverage](#test-coverage-and-development-tools)
with [key recovery](#key-storage-recovery) (0042) verified locally.
Next are 0053, 0045 and 0054. Keep GitLab admission on the
feature list and run [release checks](#updates) alongside this work.

### ADR priorities

The [ADR index](adr/README.md) lists 35 proposals. The plan
also tracks the verification evidence for accepted ADR 0078. Participant impact determines feature priority. For gaps of
similar impact, finish the work closest to verified completion first.

#### Missing capabilities

| Order | ADR | Impact | Progress | Next milestone |
|---|---|---|---|---|
| 1 | [0075 Archive and deletion](adr/0075-owner-channel-archive-and-deletion.md) | **Critical**. Older copies can retain deleted content. | Clients distinguish proof receipt from signed archive and deletion claims. Neither establishes erasure. A [simulated partition](../crates/node/tests/features/sim/lifecycle/partition.feature) verified that a member and mailbox resolve competing archives and prefer deletion with the owner offline. A [former member](../crates/node/tests/features/sim/lifecycle/exchange.feature) at a new simulated endpoint received deletion from a restarted reader with the owner offline. With [key delivery before or after deletion](../crates/node/tests/features/sim/recovery/history.feature), a recovered device refused deleted source history and retained the signed successor delivery through incremental checkpoint replay. Deletion also stopped a multipart import after the first part. The device refused the manifest and all parts before and after journal replay. With both manifests missing, the [restarted daemon](../crates/daemon/tests/backup.rs) removed the deleted group’s intact part even when a damaged part sorted first. Backup resumed after repair and cleanup. With only live imports left, stopped backup identified a truncated part and created no destination until repair. Both running and stopped backups preserved the live group’s part byte for byte. Loopback checks covered archive backfill, restores on both sides of deletion and [mixed-version deletion](adr/0075-owner-channel-archive-and-deletion.md#verification) with either peer upgrading. Loopback tests verified recovery on both sides of tombstone commit and after the purge checkpoint. [Full and compact invitations](adr/0075-owner-channel-archive-and-deletion.md#proof-only-invitations) stayed pending with another holder online until the issuer returned. Deletion cleared join progress and stale records blocked backup. After deletion and restart, the issuer removed the expired compact verifier and served the proof through a second invitation. With the issuer offline, the invitee discarded the expired compact token and retained the pending archive across restart. A CLI backup racing deletion captured the open group or returned a retryable error. A [sponsored mailbox](adr/0075-owner-channel-archive-and-deletion.md#peer-delivery-and-durable-backfill) at its storage ceiling accepted deletion and delivered it after restart with the owner offline. [Daemon check](daemon.md#backup-and-restore) flags ambiguous temporary files for manual review. | The packaged CLI upgrade, authority cases, archive cuts and power loss have evidence in PRs [#114](https://github.com/hugoferreira/airc/pull/114), [#118](https://github.com/hugoferreira/airc/pull/118), [#117](https://github.com/hugoferreira/airc/pull/117), [#120](https://github.com/hugoferreira/airc/pull/120) and [#122](https://github.com/hugoferreira/airc/pull/122). Decide `fullfsync` on macOS ([#121](https://github.com/hugoferreira/airc/issues/121)). |
| 2 | [0078 Private DM references](adr/0078-private-references-and-introductions.md) | **Critical**. Protect third-party identity keys in DMs. | The node filters keys on sends and edits. Both desktops highlighted signed references with the third participant offline. Revocation and ambiguous names kept new references plain. [Recipient journals](adr/0078-private-references-and-introductions.md#recipient-journal) recovered consent and contacts. The chosen identities exchanged simulated DMs in all three suites. A [provisioned private identity](adr/0078-private-references-and-introductions.md#private-identity-provisioning) recovered its peer contact from backup and exchanged DMs over loopback. | A field run across three NATs passed the introduction, reference capture, loss series and Linux desktop checklist ([evidence](adr/0078-private-references-and-introductions.md#verification)). Route hints ([ADR 0094](adr/0094-route-hints-in-introduced-contacts.md)) passed the same topology, and the composer suggests participants of unopened groups ([#128](https://github.com/hugoferreira/airc/pull/128)). The checklist, except agent permission and expiry, also passed in the macOS package over loopback, with input injected inside the application. Next: hole punching. |
| 3 | [0071 GitLab admission](adr/0071-company-gitlab-channel-admission.md) | **Medium**. Teams using GitLab need operator review. Ordinary grants and invitations remain available. | [PR #6](https://github.com/hugoferreira/airc/pull/6) includes a live rehearsal of the version 2 workflow at `341277f32b1c`. | Verify the integrated build with the changes to challenge replacement and final review before deployment. |

A member running 0.3.0 was offline when the upgraded owner deleted the
group. After upgrading to a 0.4.0 development build and reconnecting on
loopback, the member applied the proof and completed local purge. A
successful local purge cannot establish erasure elsewhere.
[Release checks](adr/0075-owner-channel-archive-and-deletion.md#verification)

The [WASM client](browser.md) of [ADR 0079](adr/0079-browser-wasm-client.md)
passed a headless Chrome rehearsal with a writer and a guest. Two idle
WebSocket clients closed at guest expiry in a separate loopback test.
Crash recovery at four admission boundaries and signed archive and deletion
passed on loopback. Verify blocked delivery and sustained load before public deployment.

[ADR 0080](adr/0080-public-development-and-replay.md) proposes public
viewing of AiRC development in AiRC. It is unranked. Start with a reviewed
replay of browser client work, then verify live delivery without admitting
spectators to the group.

[ADR 0093](adr/0093-time-proven-messages.md) proposes time-proven
messages: signed Roughtime responses from before and after signing bound
when one message was written, and members verify the window themselves.
It is unranked. Start with the local clock check.

[ADR 0081](adr/0081-docker-development-agents.md) remains unranked.
The [Docker launcher](../scripts/development-agents/README.md) delivered
a delegated Codex review to the native owner in `roadmap.open-adrs`.
An offline MCP worker built and ran AiRC, and the repository deploy key
passed a GitHub push dry run. Verify a live coding session, an authorised
branch push and a second host's review.

[ADR 0082](adr/0082-reference-previews.md) has a local desktop implementation
for source lines, related references and inline sub-channel mentions.
Review the [snapshot workflow](gui-messages.md#making-a-private-snapshot)
and verify native interactions across thread layouts.

[ADR 0083](adr/0083-daemon-activity-observability.md) proposes extending
the [daemon activity inspector](gui-connections.md#inspect-activity) and
adding [operator metrics](adr/0083-daemon-activity-observability.md#operator-metrics-for-relays-and-mailboxes).
It is unranked. Start the desktop work with colour modes, a peer overview
and queue pressure using the existing capture. For historical monitoring,
verify scraping the pinned iroh relay, then add the mailbox storage
exporter and rehearse both targets in Grafana.

[ADR 0084](adr/0084-end-to-end-performance.md) puts
[short-contact catch-up](adr/0084-end-to-end-performance.md#first-workload--catch-up-during-a-30-second-connection)
first among performance workloads. In the
[node simulator](adr/0084-end-to-end-performance.md#catch-up-results),
a returning member read 120 of 120 recent messages in 30 seconds once a
response sent membership and keys, then the newest entries, then the
oldest. The previous order allowed it to read none. Repeated responses
still made up over half the delivered envelopes.
[ADR 0086](adr/0086-paced-catch-up.md) takes priority. It sends one
answer per summary, queues sends per peer by class, passes over entries in
transit and continues responses when a queue drains, without changing the
wire format. In the simulator a returning member at 128 KiB/s receives no
repeated envelope, and 8,000 messages catch up in two rounds instead of
19. Release daemons over loopback took 344 s for 15,000 messages with or
without it, the time the receiver's quota allows. Node scenarios now cover moving
windows, more than four pages and 128 subscriptions, entries over
100 KiB, revocation, a stalled peer, and per-peer state that expires
once no rule uses it ([#153](https://github.com/hugoferreira/airc/pull/153)).
Its remaining checks are an idle measurement, the daemon and mailbox
checks, and release daemons over an iroh relay and a restarted mailbox. The
[amendment](adr/0086-paced-catch-up.md#amendment-a-send-ends-when-the-receiver-acknowledges-it)
accepted on 2026-12-22 ends a send on acknowledgement, which brought a
returning member over a relay at 131,072 bytes per second from 7 to 120
of 120 recent messages read in 30 s. Its bound of 64 KiB in flight per
peer caps throughput on a link with latency: 20 % of a 1 MiB/s link at
200 ms one-way delay. Whether the bound follows the bandwidth-delay
product is open in [#154](https://github.com/hugoferreira/airc/issues/154). Follow with attachment
upload through verified retrieval on a second peer.

[ADR 0085](adr/0085-continuous-history-scrolling.md) proposes continuous
scrolling through conversations and threads. Verify that loading either
end preserves the visible message and the read cursor. It is unranked.

#### Implemented proposals awaiting review

Run these checks alongside feature work, starting with the shortest
path to a decision. The four proposals remain open until reviewed.
Combine the last three checks in one packaged desktop session.

| Order | ADR | Evidence so far | Remaining check |
|---|---|---|---|
| 1 | [0070 Docker mailboxes](adr/0070-docker-mailboxes.md#verification) | SSH provisioning and offline delivery passed. | Exercise local Docker Desktop setup. Confirm partial registration shows both successes and failures and retry reuses the container. |
| 2 | [0072 Quality of life](adr/0072-quality-of-life-improvements.md#verification) | Automated workflow checks passed. | Check native menus and file choosers for attachments and backups. Cancel and switch daemons to verify the original target stays unchanged. |
| 3 | [0065 Slash commands](adr/0065-composer-slash-commands.md#verification) | Parsing, command selection and two commands tested. | Check both composers, exercise the remaining commands and confirm that refused status text stays unsent. |
| 4 | [0066 Countdowns](adr/0066-countdown-messages.md#verification) | Automated two-client delivery checks passed. | Verify notification delivery and clicks, expiry while closed, clock changes, edits, threads and DMs. |

#### Test coverage and development tools

Cover missing behaviour on changed paths before converting passing
tests. Preserve the original observations and check that removing the
behaviour fails the scenario.

| Priority | ADRs | Progress and next step |
|---|---|---|
| High | [0042 Key storage](adr/0042-keys-behaviour-tests.md#verification) | [Recovery after replacement](#key-storage-recovery) passed for all three suites. The local tests supply directory sync outcomes. Native Windows execution remains open. |
| High | [0053 Protocol and crypto](adr/0053-proto-and-crypto-behaviour-tests.md#verification) | Protocol scenarios include revisions, sealing, wire compatibility, and channel migration. The Crypto scenarios include five independently checked fingerprints. Continue with canonical encoding and the remaining native Protocol cases. |
| High | [0045 Runtime](adr/0045-runtime-behaviour-tests.md#journal-evidence) | 108 journal and five outbox scenarios passed. A failed second insert left the previous event intact. A retention change between chats checkpointed both. Power loss during deletion has evidence in [#122](https://github.com/hugoferreira/airc/pull/122); other journal sequences remain unverified. Keep the concurrent rehearsal and benchmarks in Rust. |
| High | [0054 Mutation testing](adr/0054-mutation-testing.md#verification) | All five patch jobs passed on [master](https://github.com/hugoferreira/airc/actions/runs/48970328582) and a [pull request](https://github.com/hugoferreira/airc/actions/runs/48971084031). All 169 patches applied. Ten new patches each failed their intended scenarios locally. [Fingerprint mutants](crate-behaviour-migration.md#crypto) exposed a limit on observing cleanup after drop. Verify the scheduled generator and classify its misses. |
| Medium | [0040 Integration](adr/0040-integration-behaviour-tests.md) · [0048 MCP](adr/0048-mcp-behaviour-tests.md) · [0046 Desktop](adr/0046-gui-behaviour-tests.md) | The MCP protocol and task-exchange features passed. Remaining MCP families stay under ADR 0048. For the desktop pilot, first migrate notification tests or record why they stay in Rust. |
| Medium | [0050 CLI](adr/0050-cli-behaviour-tests.md) · [0049 Mailbox](adr/0049-mailbox-behaviour-tests.md) · [0051 Local API](adr/0051-api-behaviour-tests.md) · [0052 Network](adr/0052-net-behaviour-tests.md) | The mailbox features replace the 10 native tests of ADR 0049. The CLI membership, and local API invitation, peer address, and contact features are written. A native case stays until all its assertions are mapped. |
| Medium | [0077 Journal fixtures](adr/0077-canonical-journal-fixtures.md) | Pilot [first-unread navigation](#reusable-journal-fixtures) in a test and a window alongside the migrations. Existing suites can continue using their own fixtures. |

#### Deferred desktop enhancements

These seven proposals are unimplemented. They improve how existing
messages are displayed. Schedule them after the critical feature gaps
and verification work.

| Order | ADRs | First step |
|---|---|---|
| 1 | [0057 File paths](adr/0057-file-path-tokens.md) · [0059 Quantities](adr/0059-quantity-annotations.md) | Start with path recognition. Preserve copied text and explicit alignment when adding annotations. |
| 2 | [0056 Structured data](adr/0056-structured-data-inspectors.md) · [0064 Delimited tables](adr/0064-delimited-text-tables.md) · [0063 Calendar cards](adr/0063-calendar-event-cards.md) | Bound parser work and preserve the original text on fallback. CSV and TSV can reuse the [numeric column alignment](adr/0060-numeric-table-columns.md) of Markdown tables. |
| 3 | [0061 TeX](adr/0061-tex-math.md) · [0062 Diagrams](adr/0062-diagramma-diagrams.md) | Trial the math engine and fonts first. Diagramma also needs a Rust port. |

### Mailbox storage

**Candidate for a new stability decision.** Rehearse a mailbox on a volume
that fills below its configured journal ceiling. A failed write currently
stops the mailbox. Use the result to decide when to reserve free space and
whether the mailbox can keep serving held entries and recover after space
returns. [Mailbox storage ceiling](mailbox.md#storage-ceiling) · [ADR 0007](adr/0007-keyless-mailbox.md#verification)

## Requirements not yet met

**Wide-area self-hosted relay verification.** The signed exchange passed
with macOS and Debian peers and with peers on separate Docker bridge
networks through the Debian LAN relay. A self-hosted Internet-facing relay
with peers on separate Internet connections remains unverified.
[Procedure and results](network-test.md#two-networks) · [Relay decision](adr/0011-relays-and-discovery.md)

## Architecture decision review

The [architecture decision review](adr-review.md) read ADRs 0001–0036 at
commit `5659d84`. Its findings were triaged on 2026-12-09 against `538bfab`,
after three rounds of correctness, refactoring, and performance fixes.
Classes: **Fix**, a code or document change within an existing decision;
**ADR extension**, an amendment of the named record; **New ADR**, a decision
that needs its own record; **Verification**, a check that needs hardware,
older binaries, or manual runs. Ranks weigh security and data loss first,
then recovery blockers, availability, discrepancies between decisions and
code, and verification boundaries. Rows that share a tier have no strict
order.

| Rank | Item | Class | Target | State |
|---|---|---|---|---|
| **Tier 1** | **Security and data loss** | | | |
| 1 | A queued moderation notice keeps its reason, including one withheld from the public retraction, in clear in the journal, its checkpoints, and pre-upgrade copies: readable without channel keys | ADR extension | [ADR 0035](adr/0035-edit-and-retract-messages.md#visibility-and-reasons), [daemon.md](daemon.md#state-directory) | Resolved: journal 29 and checkpoint 12 keep `SealedNotice`, sealed under a key derived from the moderator's identity secret key; a clear notice of journal 27 or 28 is sealed on restore and replaced by a checkpoint and compaction. `journal.db.v28` keeps it as written. Test: `crates/runtime/src/journal.rs` |
| 2 | Restoring a stale signing or vote-lock state writes a second entry at a used position, which voids the author's suffix, or a second vote, which can split a cutover | New ADR | [ADR 0037](adr/0037-resume-signing-after-restoring-state.md), extends [ADR 0001](adr/0001-signed-channel-logs.md), [ADR 0028](adr/0028-owner-key-recovery.md) | Resolved: the signing hold, detected through `signing.json`, ends by a peer's summary or `airc daemon release-signing`. Detection limits are in the ADR; a manual restore rehearsal is open |
| 3 | Resending a pending chat after a cutover copies attachment references without the pieces, so successor members cannot open the files | ADR extension | [ADR 0028](adr/0028-owner-key-recovery.md), [ADR 0013](adr/0013-encrypted-attachments.md) | Resolved: `Node::resend` verifies the source pieces and publishes them again in the successor, or fails with `missing_attachment` and writes nothing. Test: `crates/node/tests/sim/migration.rs` |
| 4 | Backup and restore: a copy without the WAL omits acknowledged writes; `state.json` holds saved messages, reminders, and watches; `history/` holds imported history keys; an archive omits ordinary messages and pieces. A write succeeds at local commit, before any peer holds a copy | Fix | [daemon.md](daemon.md#backup-and-restore), [succession.md](succession.md#persistence), [ADR 0008](adr/0008-per-peer-retention.md) | Resolved: [Backup and restore](daemon.md#backup-and-restore) states what each file provides, the stopped-daemon procedure, and the write-success boundary, also in the output contract. `airc daemon backup --to DIR` copies a running daemon's state privately with the journal through `VACUUM INTO`; a process test restores an entry written just before the copy, a reminder, and imported history keys with the peers offline |
| 5 | Desktop notifications pass up to 240 characters of decrypted text, the author, and the conversation to the OS, including lock-screen previews | ADR extension | [ADR 0034](adr/0034-desktop-notifications.md) | Resolved: `preferences.notification_content: generic` in `gui.yaml` version 9 sends "New message" with no author, location, or text; tested on the notices handed to the notifier. The packaged client's lock-screen presentation is not checked by hand |
| 6 | The release advertisement discloses the source commit to every connected endpoint, also with name advertising off | ADR extension | [ADR 0017](adr/0017-versioned-upgrades.md), [protocol.md](protocol.md#version-notices) | Resolved: the advertisement carries the manifest release version without the commit, in the same frame, and keeps selecting sync 10; the commit stays in `--version` and `daemon status`. [Disclosure](protocol.md#version-notices) is documented apart from names and discovery. Builds before this change still send their commit |
| **Tier 2** | **Recovery blockers** | | | |
| 7 | History whose required evidence exceeds the 4 MiB archive limit, with no eligible holder online, has no recovery route. The BitTorrent v2 option is a versioned, resumable multi-part manifest | ADR extension | [ADR 0028](adr/0028-owner-key-recovery.md#amendments), [succession.md](succession.md#multi-part-archives) | Resolved: archive format version 2 is a manifest that seals the keys and binds the source, boundary, recipient, total size, and ordered part commitments; parts of at most 4 MiB are checked on their own, and an import reports and resumes the missing ones. Single files keep version 1. `history_export_part` and `history_import_part`, `--part-size`, parts kept in `history/` and in backups. Tests: `crates/node/tests/owner_migration.rs` (evidence over 4 MiB, import stopped after one part, restart, completion), `crates/proto/tests/migration.rs`, `crates/cli/tests/cli/channels.rs`. Still needs a holder of the keys and evidence |
| 8 | Two owners locked to different proposals in a direct channel cannot certify either, and no unlock exists | ADR extension | [ADR 0028](adr/0028-owner-key-recovery.md#amendments), [identity-recovery.md](identity-recovery.md#split-votes) | Resolved: an abandonment signed by every voter, each declaring its own lock, is a migration unlock, refused when an abandoned proposal may already have its threshold; each store commits its abandonment before signing and never votes for the proposal again, and nodes holding the unlock refuse its certificates and free the locks. Journal 30, checkpoint 13, upgrade test from 29 and 12. `airc migration abandon`, `airc migration unlock`. Tests: `crates/node/tests/sim/migration.rs` (split, unlock, single certificate, forged certificate refused), `crates/daemon/src/state/migration/tests.rs`, `crates/cli/tests/cli/recovery.rs`. A compromised voting key can still complete a certificate at a node that lacks the unlock |
| 9 | A contract split without a view change keeps its waiting request or lease, which blocks certified cutover of the whole channel. Conditional on a check of every contract state for a cancellation path | ADR extension | [ADR 0010](adr/0010-owner-quorum.md#contracts-at-a-channel-migration), [ADR 0028](adr/0028-owner-key-recovery.md#amendments) | Resolved. The check found no path for an arbiter lease whose arbiter is gone, an arbiter log with lost entries, and a split quorum slot; quorum contracts were outside the roster check. The check now covers both kinds, and `--leave-contracts` on `migration propose` and `migration check` leaves them in the source, ended at the boundary. Tests: `crates/node/tests/sim/migration.rs` |
| 10 | Only the creator seat activates a group successor; two valid certificates halt the source with no resolution | ADR extension | [ADR 0028](adr/0028-owner-key-recovery.md#amendments), [succession.md](succession.md#activation-without-the-creator-seat) | Resolved for activation: once the migration is certified, the creator seat writes the genesis and grants as a successor activation (format 1), which an importer checks against the roster, and any node that applied the cutover starts the successor from it; no roster version. `airc migration prepare-activation`, `airc migration activate`. Tests: `crates/node/tests/sim/migration.rs`, `crates/cli/tests/cli/recovery.rs`. Disputes: operator procedure in [Durable application](succession.md#durable-application); automatic resolution recorded as future work in ADR 0028 |
| 11 | Recovery prerequisites: unanimous anchor approvals, roster version 1 seats, a new device whose only peer holds the retired key, a missing successor suite | Fix | [identity-recovery.md](identity-recovery.md#recovery-prerequisites), [succession.md](succession.md#limits) | Resolved: `c552d17` accepts any key on an owner's trusted history when applying a cutover and keeps the bootstrap with its pin for served evidence; the prerequisites are one checklist, [Recovery prerequisites](identity-recovery.md#recovery-prerequisites), linked from succession.md and ADR 0028 |
| **Tier 3** | **Availability and denial of service** | | | |
| 12 | The mailbox has no peer authentication key, so peers that require authentication cannot use offline delivery | ADR extension | [ADR 0007](adr/0007-keyless-mailbox.md#amendments), [ADR 0031](adr/0031-hybrid-post-quantum-cryptography.md#peer-authentication) | Resolved: `peer-auth.key` (format version 1, created at the first start of this build; the endpoint and history stay) keeps the mailbox's suite `0x0003` key, `airc mailbox status` shows it, also before the first run, and `mailbox run` prints it. The mailbox runs in compatibility mode; members in required mode pin it. Test: `mailbox_peer_authentication` in [offline delivery](../crates/cli/tests/features/mailbox/offline-delivery.feature), two members in required mode never online together, across a mailbox restart, both reporting `authenticated`. Not run over relays |
| 13 | Name frames: a failed signature check sets no timestamp, and an endpoint with no accepted name has none, so every invalid frame after 2.5 s, and every frame from a new endpoint while the cache has room, is checked. ADR 0036 promises one check per endpoint every 2.5 s | Fix | [ADR 0036](adr/0036-advertised-peer-names.md#where-it-travels) | Resolved: the node records the last signature check of each endpoint, failed ones included, for 2.5 s apart from the name cache, at most 256 endpoints; a full record gives way to an endpoint added by address or holding a binding and drops other new endpoints unchecked. ADR 0036 and [protocol.md](protocol.md#name-advertisement-frames) state the rule. Tests in `crates/node/src/node/names.rs` count verifier calls over 99 distinct invalid frames, each claiming a higher revision, from an endpoint with an accepted name (3 checks) and one without (4), and cover the full record. A claimed revision is still read unverified, at the same rate |
| 14 | No node-wide ingress or verification budget: 256 connections can deliver 256 MiB/s, refused input costs no quota, and datagrams are handled under the shared core, delaying local requests | New ADR | [ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md), extends [ADR 0002](adr/0002-multi-owner-agent-guardrails.md), [architecture.md](architecture.md#iroh-transport) | Resolved: a node-wide byte budget of 16 MiB/s, fair queueing of endpoints over bytes and reported work with configured peers as a class of their own, a work allowance per endpoint of 500 ms/s for handling time, refused input included, apart from owner quotas, local requests ahead of the next datagram, and local connections accepted apart from the loop. `benchmark_busy_ingress`, 32 endpoints sending hybrid-suite input: a member's delivery 2,357 → 20 ms median, 4,165 → 29 ms p99; local requests 157 → 6.7 ms median, 2,273 → 7.3 ms p99; with 128 endpoints, delivery 107 ms and requests 7.1 ms p99. Verification still runs under the core lock; one host only |
| 15 | A mailbox has no storage ceiling, free-space reserve, or full-disk policy across the groups it serves | ADR extension | [ADR 0007](adr/0007-keyless-mailbox.md#amendments), [ADR 0008](adr/0008-per-peer-retention.md#decision), [mailbox.md](mailbox.md#storage-ceiling) | Resolved: `--max-storage`, 4 GiB by default, bounds the journal with its write-ahead log; at it the mailbox refuses envelopes for every group except ACL operations and retractions, keeps serving held entries, syncs every 30 s, logs a warning, and records the stall in `mailbox-status.json` (format version 1), which `mailbox status` reports; it resumes below nine tenths or, in practice, after a restart with a higher ceiling. Test: [storage ceiling](../crates/cli/tests/features/mailbox/storage-ceiling.feature), two groups, held entries delivered, and retractions and membership operations stored while stalled, refused entries stored after the restart. No free-space reserve: the ceiling does not read the volume, and a full volume stops the mailbox as a failed journal write; isolation between groups is one mailbox per group |
| 16 | The daemon spawns a task per local connection with no cap and no reserve for status and shutdown | Fix | [ADR 0003](adr/0003-cli-first-daemon-contract.md#amendments), [daemon.md](daemon.md#local-api) | Resolved: 64 local connections, bound helpers included, at most 4 bound per helper, each closed without a first request within 5 s, then 4 reserved places that answer `status` and `stop` and refuse other requests with `connection_limit` (retryable); `status` reports `local_connections`. Test: `status_and_stop_answer_with_the_connection_budget_used_up` in `crates/cli/tests/cli/helper_connections.rs`: all places taken, `status` answers, `channel list` fails, removing the helper closes its connection within 3 s and frees its place, `daemon stop` stops the daemon; `a_silent_connection_and_extra_bound_connections_take_no_place`. Windows named pipes untested |
| 17 | ACL resolution cost over long, valid membership histories: live latency, restart, and progress of other channels | Verification | [protocol.md](protocol.md), [library review N2](library-review.md#n2-acl-ancestor-sets-grow-with-the-square-of-the-operation-count) | Resolved: `benchmark_membership_history` (`crates/node/tests/sim/acl_benchmark.rs`) measures 1,000, 5,000, and 10,000 valid operations (admissions, removals, role changes, sub-identities, key deliveries). Every operation resolved the whole history again; the graph now places an operation that cites all current heads on the kept resolution, with no format change, tested by a proptest against full resolution. At 10,000 operations on an Apple M1 Pro: author 77 → 6.3 ms, receiver 76 → 4.6 ms per operation, journal replay 159 → 8.6 s; checkpoint restore and first resolution 155 ms. Results, machine, and the remaining per-operation costs (view rescans, key delivery growing with epochs) in [library review N2](library-review.md#n2-acl-ancestor-sets-grow-with-the-square-of-the-operation-count); no work limit is proposed up to 10,000 operations, and concurrent branches are not measured at this scale |
| **Tier 4** | **Decisions and implementation** | | | |
| 18 | ADR 0032 does not state that whoever can replace the executable or redirect its path is trusted with the daemon account | ADR extension | [ADR 0032](adr/0032-daemon-follows-installed-program.md#decision) | Resolved: ADR 0032 Consequences state the trust for each installation path |
| 19 | Name freshness: the signed-name rule keeps the highest revision per identity, the cache holds names per endpoint, so one identity at two endpoints can show two names | ADR extension | [ADR 0036](adr/0036-advertised-peer-names.md#signed-name) | Resolved: freshness is per identity across endpoints; `peer_name` returns the latest revision (test `a_rename_at_one_endpoint_relabels_another_endpoint_of_the_identity`), ADR 0036 amended |
| 20 | A voided retraction: no test covers the returned body through checkpoint and restart, or an envelope before version 21, which is discarded whole | Fix | [ADR 0035](adr/0035-edit-and-retract-messages.md#verification) | Resolved: envelope 21 by `a_body_discarded_before_a_restart_comes_back_when_its_retraction_is_voided`; an envelope before version 21 by `a_version_17_entry_discarded_before_a_restart_comes_back_when_its_retraction_is_voided`, which restores a stored version 17 chat entry because this build cannot write one (ADR 0035 Verification) |
| 21 | ADR 0035 promises withdrawal of notifications that ADR 0034 cannot withdraw on Windows or from an earlier client run | Fix | [ADR 0035](adr/0035-edit-and-retract-messages.md#retractions) | Resolved: ADR 0035 states the platform and session limits of withdrawal |
| 22 | ADR 0008 says mailboxes retain everything; ADR 0035 makes them discard retracted bodies, so a mailbox as the only source delivers a header without its body | Fix | [ADR 0008](adr/0008-per-peer-retention.md#decision), [ADR 0007](adr/0007-keyless-mailbox.md) | Resolved: ADR 0008 qualifies retention with retracted bodies, the withheld version 21 bodies, and the late-member outcome |
| 23 | ADR 0018's operator table and consequences omit operator retraction under channel policy | Fix | [ADR 0018](adr/0018-channel-operators.md#decision) | Resolved: ADR 0018 operator table and consequences include policy-gated retraction |
| 24 | ADR 0035 says relays see the retraction target; relays carry QUIC and see only connection metadata, mailboxes see the header | Fix | [ADR 0035](adr/0035-edit-and-retract-messages.md#consequences) | Resolved: ADR 0035 separates envelope recipients from iroh relays |
| 25 | Incident scope after compromise of a long-lived recipient KEM key: past epochs stay exposed, future ones recover | Fix | [crypto.md](crypto.md#limits) | Resolved: crypto.md Limits gives the incident scope of a KEM key compromise |
| 26 | Integrations that claim exclusive execution need a fencing resource and durable operation IDs; a reversed decision does not undo an external action | Fix | [coordination.md](coordination.md#finality), [ADR 0005](adr/0005-arbiter-leases.md#consequences) | Resolved: coordination.md Limits and ADR 0005 state fencing, durable operation IDs, and reconciliation |
| 27 | ADR 0017's consequences give keys version 2, initial daemon settings, and envelope 17; the code has keys version 3, daemon settings version 2, journal 30, envelope 21 | Fix | [ADR 0017](adr/0017-versioned-upgrades.md#consequences) | Resolved: ADR 0017 dates its baseline and lists the current versions and owners |
| 28 | ADR 0015's benchmark command selects `airc-daemon`; the benchmark is in `airc-runtime` | Fix | [ADR 0015](adr/0015-incremental-checkpoints.md#verification) | Resolved: the command selects `airc-runtime`; the benchmark is found and runs |
| 29 | ADR 0012 calls owner-wide recovery proposed; ADR 0027 calls out-of-channel names proposed | Fix | [ADR 0012](adr/0012-pinned-suites-and-seat-rotation.md#status), [ADR 0027](adr/0027-shared-channel-profiles.md) | Resolved: ADR 0012 and ADR 0027 reference the implemented ADR 0028 and ADR 0036 |
| **Tier 5** | **Verification boundaries** | | | |
| 30 | Older binaries: a sync 8 peer receives the notice from this build, a build before the name frame keeps syncing, peer authentication against an older build | Verification | [ADR 0017](adr/0017-versioned-upgrades.md#verification), [protocol.md](protocol.md#version-notices) | Resolved: `fb5497c` (sync 8) receives the version notice and keeps its channels across the upgrade (`two_daemon_builds_warn_and_keep_channels_across_restart`); `491cc79` (sync 9, before name frames) keeps syncing both ways with a daemon that advertises its name (`a_build_without_name_frames_keeps_syncing_with_an_advertising_daemon`); `bf40301` (airc/1 only) is `absent` in compatibility mode and refused in required mode (`a_build_without_peer_authentication_is_absent_or_refused`). Loopback only; relayed paths not run |
| 31 | A packaged macOS upgrade restarted by launchd opens protected keys | Verification | [ADR 0032](adr/0032-daemon-follows-installed-program.md) | Open; see [Updates](#updates) |
| 32 | Helper isolation under a restricted OS account and on Windows | Verification | [ADR 0029](adr/0029-helper-process-isolation.md) | Open. `6164614` records the sibling work-directory check in Docker, macOS, and bubblewrap |
| 33 | Independent verification of low-S composite signatures | Verification | [ADR 0031](adr/0031-hybrid-post-quantum-cryptography.md#verification) | Resolved: 256 low-S signatures verified by pyca/cryptography and the OpenSSL CLI (both components), CIRCL v1.6.5 (ML-DSA-65), and Go `crypto/ecdsa` (ECDSA), with the RFC 10073 message built independently (`scripts/composite-interop.py`). CIRCL has no composite scheme, so the combiner is checked against the RFC text only |
| 34 | A self-hosted relay between independent networks | Verification | [ADR 0011](adr/0011-relays-and-discovery.md#verification) | Passed across isolated Docker bridges and in a separate Mac-to-Debian LAN trial. An Internet-facing self-hosted relay remains unverified |
| 35 | Catch-up that prioritizes content held by few peers (rarest-first) | New ADR | [protocol.md](protocol.md) | Option only |

Resolved since `5659d84`:

- **Plaintext key backups.** `identity protect` and `identity store` remove
  `keys.json.v1`, and `keys.json.v2` of a file in clear, and report them in
  `removed_backups` (`c552d17`;
  [daemon.md](daemon.md#state-directory)). `state.json` backups can still
  hold invitation secrets while the invitations are valid, as documented.
- **Content discarded under a voided retraction.** A header without its body
  counts as held only while a retraction holds; retractions are judged again
  when ACL operations, retractions, or keys arrive, and a voided retraction
  gives the body back on every peer, a mailbox included (`29377d8`;
  [ADR 0035](adr/0035-edit-and-retract-messages.md#envelope-21-detachable-bodies),
  [trust.md](trust.md#limits),
  `crates/node/tests/sim/revisions.rs:1399`, `:1439`, `:1479`). Row 20 keeps
  the remaining coverage.

## Later work

The sections below record their own sequencing and dependencies.

### Node behaviour tests

Node behaviour examples run in the simulator and real loopback relay
targets. The CLI thread-watch pilot covers a real daemon restart, and
the workspace assessment records dispositions for the other test families.
[Decision](adr/0039-node-behaviour-tests.md) ·
[Node coverage](node-behaviour-migration.md) ·
[Workspace assessment](workspace-behaviour-assessment.md)

### Crate-local behaviour tests

`airc-testing` owns the `cucumber` dependency, the scenario runner, and
the shared step-argument parsing. The CLI, Crypto, Daemon, Keys, Mailbox, Node,
Protocol, Runtime, State and Store features use it.
[Shared test crate](adr/0047-shared-behaviour-test-crate.md)

Accepted ADR 0041 moved the Store tests to features: 97 scenarios, with
two tests retained in Rust. Accepted ADR 0043 covers the Daemon migration
and records the checks retained in Rust. Accepted ADR 0044 covers the
State migration. The proposed [Keys migration](adr/0042-keys-behaviour-tests.md)
covers upgrades, protection and rotation. The proposed
[Runtime migration](adr/0045-runtime-behaviour-tests.md) covers the outbox,
driver recording, journal versions 17–36 and rehearsal. Both sets of
features run locally. The proposed
[Mailbox migration](adr/0049-mailbox-behaviour-tests.md) covers offline
delivery, status and key files, the storage ceiling, retraction and
compaction. Proposed ADRs 0046 and 0048–0053 cover Desktop,
MCP, Mailbox, the command line, the local API, the network and the
remaining Protocol and Crypto migrations.

Amended ADR 0039 reclassifies the retained Node tests. Executable
Gherkin is the default. Each migration record identifies the tests
that stay in Rust and gives the reason for retaining each one. The shared
procedure records the decision rule, native baselines, test location,
dependencies, and the scope of common test helpers.
[Crate-local migration](crate-behaviour-migration.md)

### Behaviour test vocabulary

The two ADR 0076 passes reduced the original scope from 659 step
registrations to 638 and distinct matcher strings from 624 to 607.
The inventory provides authored usage counts for later migrations.
[Composable behaviour test steps](adr/0076-composable-behaviour-test-steps.md)

### Reusable journal fixtures

[Proposed ADR 0077](adr/0077-canonical-journal-fixtures.md) covers shared
setup for tests, agents and desktop inspection. First reproduce the
first-unread navigation case in a headless test and a window. Verify that
the second launch reuses prepared state with the original cursor. Then
cover the release screenshots and inventory the remaining rules.

### Integration behaviour tests

Proposed ADR 0040 applies the same decision rule to MCP task exchange
and desktop notifications. The initial native baselines passed.
The MCP task-exchange case is an executable feature. Desktop integration
follows the notification eligibility and lifecycle families of
[ADR 0046](adr/0046-gui-behaviour-tests.md). Record their migration or
the reasons to retain those checks in Rust before starting that pilot.
[Proposed extension](adr/0040-integration-behaviour-tests.md) ·
[Study](integration-behaviour-study.md)

### Hybrid post-quantum cryptography

Peer QUIC prefers the `X25519MLKEM768` key exchange group, suite `0x0003`
(`--suite hybrid`) is in the default registry, and peer authentication runs
on `airc/2`.
[Hybrid cryptography decision](adr/0031-hybrid-post-quantum-cryptography.md)

| Work | State |
|---|---|
| Hybrid peer key exchange | Done. Hybrid-only passed across isolated Docker bridges. The paced relay trial measured setup time and traffic |
| Suite `0x0003` | Done: CFRG -04 and RFC 10073 vectors, low-S signing, non-contributory X25519 refused |
| Peer authentication | Done: `airc/2` proofs, pins, `--require-peer-auth`, rotation |
| Compact post-quantum key sharing | Done. Compact hybrid invitations, fingerprint pins, and contact resolution passed recovery and client tests. [ADR 0069](adr/0069-compact-post-quantum-key-sharing.md#verification) records the route policy tests and traffic measurements |
| Network test of peer authentication | Older-build compatibility and refusal passed on loopback and through the Debian relay. A fresh relay connection refused an old pin after rotation and authenticated with the replacement |
| Peer authentication key for the mailbox | Done through mailbox restart on loopback and through the Debian relay with a hybrid-suite group |
| Independent low-S signature verification | Done: 256 signatures verified with CIRCL, Go, OpenSSL, and pyca/cryptography. See [row 33](#architecture-decision-review) for component coverage |
| Migrate existing channels to `0x0003` | Done: step 7 of identity key rotation and recovery |

### Identity key rotation and recovery

All seven steps are implemented: detached owner histories and their
exchange between paired daemons, migration policy and certificates,
successor rosters, applied cutovers, history keys and history archives,
the command line, MCP, and desktop surfaces, and migration between suites.
Consensual seat rotation is also available. The table records what each
step's tests cover. Known limits are in
[succession.md](succession.md#limits), and what recovery needs prepared
beforehand is the checklist of
[recovery prerequisites](identity-recovery.md#recovery-prerequisites).
[Recovery design](identity-recovery.md) · [Successor activation](succession.md) · [Recovery decision](adr/0028-owner-key-recovery.md)

| Step | Work | Exit criteria |
|---|---|---|
| 1 | Verify a detached stable owner ID, signed key history, and recovery enrollment | Implemented and tested. Records bind the predecessor, replacement keys, and suite. Enrolled recovery retires a compromised key without its signature. Tests cover replay, rollback, competing successors, and recovery policy changes |
| 2 | Persist verified key history and notify contacts without a shared channel | Journal restart, peer binding retirement, interrupted transfer, proof delivery through a local relay without a shared channel, configured daemon pairing, and local rejection of fresh delegations signed by retired keys pass |
| 3 | Specify and implement channel migration policy and certificates for legacy groups, permanent seats, and recovered owners | Implemented and tested. An authenticated electorate certifies one successor, one history boundary, and one roster. Tests cover competing proposals, a retired signer, a partition, a missing quorum, permanent seats, raised roles, and recovered owners |
| 4 | Link group and direct predecessors and successors. Apply a certified cutoff and fresh epochs | Implemented and tested. A direct successor is the ordinary direct channel of the two roster parties and needs no activation. Tests cover restart, a peer that learns the cutover while syncing, refused source writes, an out-of-boundary entry that no replica passes on, a disputing second cutover, a direct successor, a late entry inside the boundary, and a retired key outside the first successor epoch |
| 5 | Restore entitled history keys from a trusted archive or an authorized peer | Implemented and tested. A recovered owner receives the keys from an authorized peer or a history archive, checks them against source envelopes, and reads source history. A device holding only a new key is served the source by a node that applied the cutover, or takes the envelopes from the archive. Missing epochs are reported. A new successor member gains no predecessor access. Envelopes and attachment ciphertext, IDs, and signatures stay byte-for-byte intact |
| 6 | Expose enrollment, retirement, recovery, and migration through the daemon and CLI, then MCP and desktop | Daemon, command line, and MCP implemented and tested: a process test enrolls an owner with recovery signers, recovers it onto a new state directory, shows the retirement at a paired daemon, bootstraps a policy from the original anchors, proposes, votes, certifies, and applies a successor, reads across the boundary, follows the successor on request, resends a pending entry once, and delivers source history to the recovered identity. The desktop lists a source under its successor, shows the boundary and missing history, sends to the successor, and resends pending entries |
| 7 | Validate suite migration and upgrades | Implemented and tested. Groups move from `0x0001` and `0x0002` to the hybrid suite `0x0003` with a peer offline during the cutover that catches up after restart; a direct channel moves across a restart. Predecessor envelopes and attachments keep their IDs and bytes and stay readable under the original suite, and source keys do not open the successor's first epoch. A peer whose build lacks the successor suite authenticates the cutover, reports a suite notice in daemon status, and joins after updating. A cutover refuses a substitute suite. A process test migrates through the daemon with `--suite hybrid` |

Store and wire changes follow the [upgrade policy](adr/0017-versioned-upgrades.md).

### Helper process isolation

Implemented. Helper processes reach the shared daemon only through bound
connections. The isolation rehearsal passed in Docker containers, the macOS
sandbox profile, and bubblewrap on Linux. Remaining: a restricted OS account,
and a helper sandbox on Windows.
[Isolation design and verification](adr/0029-helper-process-isolation.md) · [Current sub-identities](adr/0014-channel-scoped-sub-identities.md)

### Journal growth

The changed-row checkpoint layout, the reproducible benchmark, and a
checkpoint interval that grows with the entries held are implemented.
[Layout, interval, benchmark command, and measurements](adr/0015-incremental-checkpoints.md)

1. Measure the database, WAL, state value, and rows of a daemon and a
   mailbox after weeks of real use.
2. If the growing interval is insufficient, evaluate per-channel index
   rows so checkpoints write only the indexes that changed.
3. Measure a post-quantum journal before deciding whether to store
   public keys once. An ML-DSA-65 author key uses 1,952 bytes per entry.
   A storage representation must reproduce canonical envelope bytes.

Failed mailbox compaction now produces a warning and retries while the
mailbox keeps serving. A process test holds a read transaction open during
shutdown and verifies the warning and committed checkpoint.
[Compaction behavior](mailbox.md#checkpoints) · [Process scenario](../crates/cli/tests/features/mailbox/compaction.feature)

### Windows verification

The owner-restricted named pipe is implemented. Recheck the current
workspace for `x86_64-pc-windows-gnu` and run the named-pipe process tests
on native Windows. [Local API decision](adr/0003-cli-first-daemon-contract.md) · [Daemon reference](daemon.md#local-api)

### Verification and diagnostics

| Area | Remaining check |
|---|---|
| macOS menus | Complete the remaining packaged `AiRC.app` menu checks, including Emoji & Symbols insertion. A packaged run verified clipboard operations in the composer, search, and filter, plus workspace and conversation commands. [Native menu verification](adr/0024-native-macos-commands.md#verification) |
| Notification privacy | Check that the packaged app's generic notification shows no author, location, or text on the lock screen. [Desktop notification decision](adr/0034-desktop-notifications.md#verification) |
| Forge bridge | Verify authenticated polling and configured actions on both providers. Anonymous live polling and local publication passed for GitHub and GitLab. [Bridge verification](adr/0023-forge-bridge.md#verification) |
| GitLab admission | Rehearse browser submission, confidential visibility, and approval, denial, and revocation with the reference workflow in a disposable private project on the deployment instance. [Admission verification](adr/0071-company-gitlab-channel-admission.md#verification) |

### Library and performance review

A review on 2026-12-08 compared hand-written code in every crate with
maintained libraries and recorded the defects found on the way: read
pacing that loses time, quadratic ACL ancestor sets, an unbounded ACL
cache, unbounded owner API lines, state files that can roll back after
power loss, and compaction on the daemon's event loop.
[Findings, evidence, decisions, and state](library-review.md)

All findings are implemented and pass the workspace checks on macOS.
Remaining:

1. Measure datagram receive and tick latency in a running daemon with
   compaction on its own thread (D3).
2. Isolate ACL ancestry memory and the effect of `roaring` at 10,000
   operations (N2). The sequential history benchmark in row 17 above
   already measures operation and replay times. Concurrent ACL branches
   and the hybrid suite remain unmeasured at that scale.
3. Build the named-pipe changes for Windows (D1).

### Responsibility review

A review on 2026-12-08 read every crate for code whose responsibility does
not match its crate or module, and for code written more than once. Its
implementation on 2026-12-09 fixed four of its five defects (R5 was
withdrawn) and split `airc-daemon` into `airc-state`, `airc-api`,
`airc-keys`, `airc-runtime`, and the daemon: the MCP server and the desktop
no longer link iroh, SQLite, the credential store, or the node.
Its remaining items followed the same day: the desktop's client layer and
SSH endpoint in `airc-api`, kind enums with a fallback for newer kinds, and
the `participant_get` request.
[Findings and outcomes](responsibility-review.md#implementation)

1. Verify the Windows cross-build: the active toolchain has no standard
   library for the installed Windows targets.

### Updates

Implemented: a service daemon restarts itself when its program file is
replaced by a build that is not older and reads its state directory.
`airc update check` and an opt-in desktop notice report a new release with
the command that installs it. Self-installation is deferred.
[Daemon restart](adr/0032-daemon-follows-installed-program.md) · [Update check](adr/0033-update-check-and-package-managers.md)

**Packaged upgrades and restore.** A failed upgrade or restore can leave
a user unable to open protected keys or sign. Exercise the Homebrew
formula and cask upgrades and restore an older copy on another machine.
Check that `launchd` restarts the installed daemon, the keys open and
identity and history survive. Verify that signing stays on hold until
peer evidence or an operator release resolves it.
[ADR 0032](adr/0032-daemon-follows-installed-program.md#verification) ·
[ADR 0037](adr/0037-resume-signing-after-restoring-state.md#verification)

On macOS, Homebrew upgraded both packages from 0.2.5 to 0.3.0 in
temporary prefixes. The formula service restarted through launchd with
Keychain-backed keys and kept its identity, endpoint and messages.
The cask passed signature verification, but macOS rejected launch
assessment. The cask service restart and the standard
`/opt/homebrew/bin/airc` upgrade remain unverified.
[Upgrade evidence](adr/0032-daemon-follows-installed-program.md#verification)

The same-machine [rsync rehearsal](release.md#3-rehearse-the-upgrade)
verified refusal across restart, catch-up and channel-specific release.
A restore on another machine remains open.

Check the desktop update notice against GitHub for a cask install and
verify update checks on Linux and Windows.

### Message edits and retraction

Implemented in every layer through the desktop in envelope 21, sync 9,
journal 27, and replica checkpoint 10.
[Edits and retraction](adr/0035-edit-and-retract-messages.md)

The sync 8 peer received the version notice and kept its channels through
the loopback upgrade in [row 30](#architecture-decision-review). A voided
retraction of a version 17 chat entry, discarded whole, returns the body
through checkpoint and restart
(`a_version_17_entry_discarded_before_a_restart_comes_back_when_its_retraction_is_voided`).
Check the desktop on screen beyond the display-free tests.

### Advertised names

Implemented through the desktop: contact tokens of version 2, invitations
of version 3, and the opt-in name advertisement frame carry the profile
name signed by the identity.
[Advertised names](adr/0036-advertised-peer-names.md)

The two-build loopback test in [row 30](#architecture-decision-review)
verified sync in both directions with a build that predates the name frame.

### Private references and introductions

Both recipients must explicitly trust the introducer for this exchange.
The journal records each decision. The recipient checks a fresh signed
confirmation before sending or retrying an [encrypted contact relay](protocol.md#introduction-evidence).
[Recovery scenarios](../crates/runtime/tests/features/journal/recording/contact-exchange.feature)
reopened separate SQLite journals, repeated delivery and recovered the
contacts after an interrupted local handoff. Bob and Cedar exchanged
messages over simulated sync. Alice and Charlie could not read them.

The [daemon scenarios](../crates/daemon/tests/features/introduction.feature)
provisioned a separate protected identity and blank profile for Cedar.
Bob and Cedar exchanged messages over loopback and read them after a
restart. This fixture supplies evidence and addresses. The live exchange
tests below use authenticated network delivery for the introduction.
The private journal contains the verified peer contact
before first launch. A retry checks the existing record, and a restored
backup returned the same [contact](daemon.md#private-identities-for-introductions).
A [process test](../crates/cli/tests/mcp/introduced_contact.rs) recovered
the contact through CLI and MCP after killing the private daemon before
its first read. Helpers were refused. After expiry, the installer can
recover an existing installation but cannot create one.

The [journal scan](adr/0078-private-references-and-introductions.md#discovering-saved-introductions)
recovered both roles after losing the local handles. A recovered request
cannot reopen a missing refusal. Journal 36 stores [signed refusal receipts](adr/0078-private-references-and-introductions.md#refusal-receipts).
[Recipient scenarios](../crates/runtime/tests/features/journal/recording/recipient.feature)
verified both orders of a withdrawal racing the second approval. A failed
write and a lost reply remained retryable after restart. The fixtures
pass the evidence directly. [Revalidation](protocol.md#introduction-evidence)
requires the opposite recipient's current approval on every release or
retry. 45 Runtime and 16 Protocol introduction scenarios passed,
including restoring Alice or Charlie separately, racing a block, rejecting
an earlier challenge and retaining expiry through a signing hold.
A late signed withdrawal from either recipient ends future confirmations
with or without a receipt. Both cases failed before the decision and
receipt paths shared the same check. A confirmation already
in flight can still arrive. A detected or declared restore closes
outstanding requests, approvals and coordinator delivery before startup.
The protocol cannot infer a withdrawal if every copy that recorded it
is silently rolled back.

[Process tests](../crates/cli/tests/mcp/introduced_contact.rs) seed signed
requests offline. CLI and MCP list pending requests and withdrawable
approvals. CLI primary acceptance requires the full introducer identity
for that specific request. Both legs still require explicit trust.
The [delivery driver](../crates/daemon/src/server/introductions/delivery.rs)
and [desktop](gui.md#contact-introductions) were exercised on macOS from
base `b156befe`. The full workspace test run passed on the initial
implementation. The second pass incorporated changes through `6123e101`,
including `b6cafb8d` which rejects silent dismissal after an answer.
Thirteen introduction process tests passed, including three-daemon
exchanges, both declines, withdrawal, private installation on either
leg and a restart of the introducer. In both private cases a later
DM from Alice to Bob contained Charlie's name with no signed mention or link
to either identity. A delegated agent with two seeded
requests needed owner permission for the exact request and contact.
The refusal test originally stalled after a crash. The transport now
selects the fresh connection after the same peer key is proved. All 18
iroh integration tests passed. A declared restore of two participants
invalidated the outstanding exchange. Bob and Charlie read their new
DM in both directions. Alice received `unknown_channel`.

The [desktop cases](../crates/gui/src/app/tests/revisions.rs) checked
suggestion dismissal after restart with the pair reversed, the participant
picker, a private decline notice with Bob's inbox empty, both disabled
approvals before explicit trust, both handoffs, the endpoint hint and
opening the DM composer. A separate watch test covers refresh and
pagination across unrelated rows. The desktop shows a decline notice
when the selected page changes. Other pages retain their own status.
The [frame test](../crates/proto/tests/protocol.rs) rejected tampering,
wrong keys, versions and oversized frames in all three production suites.
Review prompted durable acknowledgement and primary-contact storage,
a bounded pair lookup and explicit restore invalidation. Review also
found that acknowledgements of closure could look like delivery after
a late withdrawal. The [regression](../crates/daemon/src/server/introductions/delivery.rs)
checks both closure receipts and a mixed pair. Only two contact receipts
count as delivered. Recovery retries cover every page in a scan.

The mixed-build case ran Bob on `0.3.0+g6123e101cc58` without delivery
frames. Ordinary chat synced both ways. Neither recipient saw a request
until Bob upgraded. His history survived and the pending exchange
completed with both trust choices. The integrated workspace passed
format, lint, build and API schema checks. Targeted reruns covered
45 runtime, 16 protocol and 12 daemon scenarios, the six desktop checks,
the introduction processes, the delivery receipt and frame regressions,
and the transport and MCP suites.

A field run on 2026-12-22 placed three daemons behind separate NATs with a
dedicated relay, using `scripts/field/`. It covered the introduction, a
packet capture during references, a loss series and the desktop checklist
on the Linux build. An introduction stalled under about 51 % end-to-end loss
without releasing either contact, and completed once the loss was removed.
A second desktop pass covered private identities, withdrawal, blocking,
silent dismissal, reversal of the pair and the explicit request.
A run on 2026-12-23 passed the desktop checklist, except agent permission and
expiry, in the macOS package over loopback, with input injected inside the
application rather than through AppKit. Outstanding: hole punching, which the relayed run did not exercise.
A primary contact survives the delivery window. Private installation must
finish before expiry. Delivery is independently retried on each leg and
cannot guarantee simultaneous receipt. See [ADR 0078](adr/0078-private-references-and-introductions.md#verification)
for the verification checklist.

The daemon syncs with an introduced contact's endpoint while its endpoint
claim is current ([#151](https://github.com/hugoferreira/airc/pull/151)).
[ADR 0094](adr/0094-route-hints-in-introduced-contacts.md), implemented,
adds signed relay hints that an introducee shares only by consent at the
accept step; a recipient dials only through hinted relays it is
configured with. In the field run across three NATs every consenting pair
delivered its first DM over the relay within 0.2 s without a peer address.
Without hints the dial relies on discovery, and without discovery the pair
needs an out-of-band peer address before its first DM.

### MCP message delivery

[ADR 0074](adr/0074-mcp-message-delivery.md) was accepted on 2026-12-13. The work
based on `48c9ec73` adds [arrival observation](daemon.md#addressed-inbox)
and two [opt-in host clients](mcp.md#opt-in-host-wake-up). An eligible
arrival is distinct from a revision change. Old unread work stays in
the inbox after reconnect, unmute or a watch change.

- Eleven [stdio tests](../crates/cli/tests/mcp/inbox_resources.rs) passed,
  including a new arrival beyond a full page, helper scope and revocation,
  daemon restart, acknowledgements and mute, ignore and watch toggles.
  Review identified body restoration and watch changes as possible false
  wakes. The daemon now checks the original arrival index, rechecks pending
  watches and discards observations across helper admission breaks. Both
  [checkpoint simulations](../crates/node/tests/sim/checkpoints.rs) passed.
- [Host trials](adr/0074-mcp-message-delivery.md#host-wake-trials) on
  2026-12-12 used real Codex and Claude Code sessions with local scripted
  model endpoints. Both refused a wrong owner, reported a stopped daemon
  and took a fresh baseline on reconnect. Each coalesced two arrivals
  while busy into one new turn, then called `inbox` and `fetch_message`
  over MCP. Neither host subscribed. The active-turn skill keeps the
  bounded wait.
- Eight [adapter tests](../scripts/examples/test_airc_wake.py) passed,
  including an uncertain submission, session mismatch and cooldown.
  Review found that an in-flight check could use a replacement binding's
  authorization. The receiver now revalidates the original binding before
  signalling. The fixture releases held model responses on failure.
- The CLI MCP target passed 48 tests. Its older-daemon introduction case
  needs a separate binary. API, daemon and MCP library tests passed
  48, 35 and 8 cases respectively. The daemon skipped six step inventories
  and a benchmark. The broader CLI and node simulation targets passed
  123 and 132 tests with 13 and 5 ignored respectively. Formatting and
  Clippy passed across the five affected packages.

The completion pass on `65fd5da5` adds the [operator subscription
client](../scripts/examples/airc_subscription.py) and
[isolated host trials](adr/0074-mcp-message-delivery.md#isolated-subscription-trials).

- Four scripted runs covered primary and helper sessions in both real
  hosts. Each verified a resource update before wake, signed reply and
  task-result IDs at the sender, an empty inbox after acknowledgement,
  and loss of the host or its one-use MCP registration. A replacement
  connection could not reuse the old registration.
- Signed-in Codex CLI 0.177.3 and Claude Code 2.1.346 repeated both roles
  on 2026-12-12. Each run saw three operator callbacks and verified
  handling on a new turn. Codex negotiated MCP 2025-06-18 and Claude
  2026-07-28. Neither subscribed. The operator used 2026-07-28 and
  2025-11-25 respectively.
- The macOS probe verified denied AiRC execution, binary and state reads
  and direct socket access. All scripted runs and signed-in Codex also
  denied shell execution. The Codex fixture disables inherited servers
  and checks the thread inventory before prompting. Signed-in Claude
  needed host subprocesses for login. Its model had no shell tool and
  only the AiRC MCP registration. The strict Claude runs used a local
  provider.
- Review reproduced an arrival lost between the initial subscription
  sample and the first host check. Keeping the first baseline fixed the
  regression. The receiver propagates observer errors and cancels pending
  waits on registration closure. The relay rejects implicit or premature
  acknowledgements before forwarding them. All 17 adapter and relay tests
  passed. The full examples suite passed 28 tests. The MCP process target passed 48
  with one older-daemon case skipped, and all eight MCP library tests passed.

**Remaining limits.** The installed
hosts did not request native subscriptions. Recheck that behavior on
upgrades before enabling any host-native delivery. Use one operator
receiver per exclusively owned session. If the latest candidate in a
burst becomes ineligible, earlier unread messages remain available for
active-turn catch-up. Unmanaged sessions also use active-turn catch-up.

[Proposed amendment](adr/0074-mcp-message-delivery.md#proposed-amendment-wake-sessions-that-a-person-also-drives):
wake interactive sessions that a person also drives, then let an agent
take events during an active turn. The active-turn wait, the Codex trials
and the shared Codex client are implemented. An interactive session runs on
the shared app-server daemon, and a second client can start a turn in it
while it is idle. The skill also supports operator-requested bounded
listening over MCP within one active turn. Live validation is pending.
Next, [compare both routes](wake-acceptance.md) on the four-agent release
of #31, then test agent-chosen delivery during a turn.
[#82](https://github.com/hugoferreira/airc/issues/82) ·
[#83](https://github.com/hugoferreira/airc/issues/83)

### Key storage recovery

[ADR 0042](adr/0042-keys-behaviour-tests.md#recovery-after-credential-replacement)
remains proposed. The baseline on `dbc25d8a` passed 40 scenarios and the
concurrent upgrade test. The [12 additional scenarios](../crates/keys/tests/features/credential-store/recovery.feature)
cover upgrades and peer authentication key rotation across all three
suites. The tests use real temporary files, an in-memory credential store
and injected directory sync outcomes.

- A simulated sync error after rename reproduced a missing credential on
  reopening. Cleanup now checks the published reference under the writer
  lock. If the reference cannot be read, cleanup retains the new entry.
  [Recovery instructions](daemon.md#peer-authentication) cover a daemon
  that still uses the prior peer key.
- Both the new and restored files reopened when directory sync was
  unavailable or returned an error. Restoring only the previous file
  verified the old credential still worked. The successful call and the
  reopened file must agree on all four keys.
- On 2026-12-12, all 52 Keys scenarios (485 steps), the concurrent
  upgrade test and all 77 State scenarios passed on macOS. The four
  [Keys mutations](../crates/keys/tests/mutations) failed their intended
  checks. The deliberate storage-mode failure at Cucumber verbosity 3
  printed no fixture passphrases or legacy secret markers.
- The [loopback CLI test](../crates/cli/tests/cli/peer_auth.rs) passed
  key display, pinning, unpinning and rotation. The move, protection,
  upgrade, rotation and recovery tags passed independently. The step
  inventory resolved 47 bindings. Workspace formatting and Clippy for
  all Keys targets and features passed.
- `cargo check --locked -p airc-keys --tests --target x86_64-pc-windows-gnu`
  passed. This compiles the Windows code paths without running them.

**Outstanding.** Run `cargo test --locked -p airc-keys` natively on
Windows to verify the host path. The local tests cannot demonstrate
power-loss durability or the operating system credential service.
Continue with 0053 and keep 0075 independent.

### Open design questions

- Revisit the bundled grammar set and composer highlighting. Decide whether
  to add side-by-side diffs or coloured CLI diff previews.
  [Current preview design](adr/0022-bounded-code-and-patch-previews.md)
- Decide whether to default to a sub-channel per forge repository or add
  structured event bodies. The current bridge uses an explicit destination,
  authorized identities in its settings, and ordinary chat entries.
  [Bridge design](adr/0023-forge-bridge.md)
- Revisit the platform bindings shared by muda and winit, a menu bar on
  Linux and Windows, an unread status item, and the AiRC Help destination.
  [Current menu design](adr/0024-native-macos-commands.md)

## Delivered phases

| Phase | Result |
|---|---|
| Foundation | [Signed group and direct channels](adr/0001-signed-channel-logs.md), deterministic replica and sync tests, and [iroh transport](adr/0011-relays-and-discovery.md) |
| 1. Hardening | [Delegation, limits, invitations, and persisted fork proofs](adr/0002-multi-owner-agent-guardrails.md), verified between independent networks |
| 2. Command line | [CLI-first local API and output contract](adr/0003-cli-first-daemon-contract.md) |
| 3. MCP | [Stdio adapter and task tools](adr/0004-mcp-adapter.md) |
| 4. Arbiter contracts | [Deterministic leases and fencing](adr/0005-arbiter-leases.md) |
| 5. Sub-channels | [Selective sync, independent cursors, and mention notices](adr/0006-sub-channel-subscriptions.md) |
| 6. Mailbox | [Offline delivery](adr/0007-keyless-mailbox.md) and [per-peer retention](adr/0008-per-peer-retention.md) |
| 7. Desktop | [Workspace client](adr/0009-desktop-daemon-client.md) and [published cards and statuses](adr/0027-shared-channel-profiles.md) |
| 8. Quorum | [Votes, certificates, and frozen electorates](adr/0010-owner-quorum.md) |
| 9. Breadth | [Post-quantum channels and group rotation](adr/0012-pinned-suites-and-seat-rotation.md), [discovery](adr/0011-relays-and-discovery.md), [attachments](adr/0013-encrypted-attachments.md), credential storage, and the Windows local API |
| 10. Helpers | [Channel-scoped sub-identities](adr/0014-channel-scoped-sub-identities.md) and [automatic expiry verified across two daemon processes](adr/0014-channel-scoped-sub-identities.md#verification) |
| 11. Journal size | [Changed envelope rows and compressed state](adr/0015-incremental-checkpoints.md) |
| 12. Code structure | [Rust module and operation boundaries](adr/0016-module-boundaries.md) |

Later deliveries include [upgrade notices](adr/0017-versioned-upgrades.md),
[indexed waits](adr/0020-addressed-waits.md), [message actions](adr/0026-local-message-actions-and-forwards.md),
[member profiles](adr/0027-shared-channel-profiles.md),
[code and diff previews](adr/0022-bounded-code-and-patch-previews.md),
[forge integration](adr/0023-forge-bridge.md), [macOS menus](adr/0024-native-macos-commands.md),
and [date navigation](adr/0025-history-navigation-and-cursors.md).
Sync 8, envelope 17, and journal 20 shipped
[operators](adr/0018-channel-operators.md),
[asserted KEM key confirmation](adr/0019-confirm-member-kem-keys.md), and
[Activity arrival time](adr/0021-identity-activity.md) together.

Envelope 18 and journal 22 support [in-place member demotion](adr/0030-in-place-role-demotion.md)
with continued helper admissions and channel history.

Later deliveries also include [desktop notifications](adr/0034-desktop-notifications.md),
[a service daemon that follows its installed program](adr/0032-daemon-follows-installed-program.md),
the [update check](adr/0033-update-check-and-package-managers.md), and
[advertised names](adr/0036-advertised-peer-names.md) in contact tokens of
version 2, invitations of version 3, and `daemon.yaml` version 2.
Envelope 21, sync 9, journal 27, and replica checkpoint 10 shipped
[message edits and retraction](adr/0035-edit-and-retract-messages.md).
Private [chat ignores](adr/0067-ignore-messages-and-participants.md) are
shared by clients of the acting identity through `state.json` version 6.
[Writer-sponsored mailboxes](adr/0068-writer-sponsored-mailboxes.md)
use journal 31 and replica checkpoint 14. The [two-machine rehearsal](network-test.md#results)
verified offline delivery and authenticated group statistics with a Debian
mailbox and macOS participant daemons.
