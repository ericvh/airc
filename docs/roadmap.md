# Roadmap

Open work comes first, in the order it is to be built; [Order of work](#order-of-work) lists it. Finished phases follow under [Done](#done). An item is done when its exit criteria hold.

## Order of work

The table records the roadmap sequence and current status.

| # | Item | Status |
|---|---|---|
| 1 | [Network test across two networks](#requirements-not-yet-met) | The only unmet requirement, and the default-relays decision waits on it. Two machines on one network passed on 2026-12-07 |
| 2 | [Upgrades and version notices](#upgrades-and-version-notices) | Implemented. The sync 7 and 8 builds exchanged notices and preserved channel history during a local upgrade rehearsal |
| 3 | [Waiting](#waiting) | Implemented. Waits use per-reader addressing indexes and targeted notifications |
| 4 | [Code structure](#phase-12-code-structure) | Implemented. Production Rust files fit within 1,000 lines, and the node groups operation parameters by domain |
| 5 | [Journal benchmark](#phase-11-journal-size) | Baseline and journal 19/20 measurements recorded. Longer-term measurements remain open |
| 6 | Format batch: [Operators](#operators), the KEM confirmation rule, [Activity](#activity)'s arrival time (implemented) | Sync 8, envelope 17, and journal 20 carry the three changes together |
| 7 | [Activity](#activity) | Implemented through the CLI, MCP, and docked desktop pane |
| 8 | [Syntax highlighting](#syntax-highlighting-in-code-fences) | Timeline and thread code fences are coloured. Compact search excerpts remain plain |
| 9 | [Patches and diffs](#rendering-of-patches-and-diffs) | Implemented for fenced code and verified attachments |
| 10 | [GitHub and GitLab](#github-and-gitlab-integration) | Both providers support links and a polling bridge. Bridge tests use stubbed forge responses |
| 11 | [macOS menu bar](#macos-menu-bar) | Native menus are installed. A packaged smoke test verified the menu structure and Activity and Home command dispatch |
| 12 | [Jump to a date](#jump-to-a-date) | Implemented through the daemon API, CLI, MCP, and desktop calendar |

Later, not ordered, are [identity key rotation and recovery](#identity-key-rotation-and-recovery), [helper process isolation](#helper-process-isolation), steps 2 to 6 of [phase 11](#phase-11-journal-size) after weeks of measurements, native Windows tests ([phase 9](#phase-9-breadth)), and the open items of [phase 10](#phase-10-sub-identities).

## Requirements not yet met

| Requirement | Gap | Closed in |
|---|---|---|
| Operation across the internet and NAT | Tested between daemons on one machine, through loopback and a relay, and between two machines on one network. The current script verifies a signed receipt chain. The independent-network run still needs a second endpoint | Network test of phase 1; see [network-test.md](network-test.md) |

## Upgrades and version notices

State: implemented. The notice frame first shipped with sync version 7.
A process test using the version 7 and 8 executables verified both
warnings, journal 19 checkpoints and tails after restart, and catch-up
after both peers upgraded. Older keys, saved state, and desktop settings
have in-place migration tests. `subs.json`, `profile.json`, and `daemon.yaml`
still use their initial format. Policy decided on 2026-12-07.

Policy:

- **A new build upgrades what an earlier build wrote.** Every local file (`journal.db`, `state.json`, `keys.json`, `subs.json`, `profile.json`, `daemon.yaml`, `gui.yaml`) is upgraded in place from every earlier version, as the journal is today: one step per version, a copy of the file kept beside it, a test of each step. A file of a newer version than the build is refused.
- **Channels continue across a protocol version.** A new build reads the entries earlier versions wrote and keeps existing channels. It refuses a channel only when the change is breaking: when the earlier entries cannot be read or validated under the new rules. A breaking change is stated as such in its design and needs agreement.
- **A peer left behind is told so.** When a build stops exchanging with peers of an earlier version, those peers learn that they must update. Nothing is dropped without a notice.

Work:

| Item | Change | Crates |
|---|---|---|
| Notice on receipt | Implemented. The node records incompatible sync versions and newer envelope headers from known endpoints. Daemon status reports counts by layer, and the CLI and desktop display an update notice | `net`, `node`, `daemon`, `cli`, `gui` |
| Notice on send | Implemented. A peer that receives an older sync datagram from a known endpoint answers with a fixed control notice at most once per interval. The loopback wire fixture checks the response, and the two-build process test checks both update directions. [Version notices](protocol.md#version-notices) | `node`, `daemon` |
| Upgrades of local files | Startup upgrades `keys.json` to version 2, `state.json` to version 3, and `gui.yaml` from versions 1–4 to 5. Each leaves the original bytes beside the upgraded file. Journal version 20 upgrades versions 17–19. `subs.json`, `profile.json`, and `daemon.yaml` remain readable in their initial formats. A daemon restart test checks preserved keys, endpoint, channel history, and read cursor | `daemon`, `cli`, `gui` |
| Rules | [Protocol version notices](protocol.md#version-notices), [daemon state](daemon.md#state-directory), and [desktop settings versions](gui.md#versions-of-guiyaml) document the implemented behavior. [AGENTS.md](../AGENTS.md) states the rules for format changes | docs |

Verification covers warnings and channel history with two real builds, old keys and saved state across process restarts, old desktop preference files, and refusal of newer versioned local files.

The notice reaches only builds that contain this item. A build from before it drops a newer datagram without a notice; the first protocol version after this item reaches them through the release channel only.

Envelope version 16 reserved a format for forwards before this item. The current build reads that format and version 15 history, and writes version 17 for all new entries.

## Identity key rotation and recovery

State: planned. The proposed design covers [owner key recovery, certified
channel cutover, and history-key delivery](identity-recovery.md). Existing
[group rotation](daemon.md#rotating-group-identities) moves a seat within
one group and suite.

| Step | Work | Exit criteria |
|---|---|---|
| 1 | Specify stable owner identifiers, signed rotation records, and enrollment of recovery keys and policies | Canonical records bind their predecessor, replacement keys, and suite. An enrolled recovery authority can retire a stolen key without using it. Test replay, rollback, competing successors, and recovery policy changes |
| 2 | Persist verified key history and sync notices to contacts without a shared channel | An offline contact verifies the replacement on reconnect. Old-key updates cannot override recovery. Retired keys cease to authorize new contact updates, delegations, and peer authentication once the notice is applied |
| 3 | Specify and implement channel migration policy and certificates, including legacy groups, permanent seats, and owner recovery | An authenticated electorate certifies one successor and one history boundary. Tests show how conflicting proposals, a compromised signer, a partition, and a missing quorum affect finality |
| 4 | Link predecessor and successor for group and direct channels. Enforce an authenticated cutoff and start fresh epochs for the approved membership | Peers converge after restart and delayed delivery. Accepted late history remains readable. New writes to the predecessor are refused by upgraded peers. Old keys cannot open the first successor epoch |
| 5 | Restore historical epoch keys from a trusted local archive or an authorized peer | The recovered member can read exactly the history it was entitled to. Missing epoch keys are reported, and a new member of the successor gains no access to the source. Migration preserves original envelopes and attachment ciphertext byte-for-byte, including message IDs and signatures |
| 6 | Expose enrollment, retirement, recovery, and migration through the daemon and CLI, then MCP and desktop | Clients verify and show the migration boundary, link both segments as one conversation, and send new messages only to the verified successor. The user can see missing history, conflicts, and pending messages after a cutover |
| 7 | Validate suite migration and the upgrade path | A multi-peer test migrates between supported suites and opens retained history under the original suite. A peer left behind receives an upgrade notice. Any new composite suite requires vetted signature and KEM implementations and test vectors before it can be a migration target |

Store and wire version changes follow the [upgrade policy](#upgrades-and-version-notices).

## Helper process isolation

State: proposed. Sub-identities and channel-scoped requests on a shared
daemon are [implemented](#phase-10-sub-identities). A worker whose shell can
reach the trusted local socket or pipe can still use the primary identity.
`--as` selects an identity for the MCP process. Process isolation today
depends on [how the host launches the worker](trust.md#local-daemon-access).

- **Separate local authority.** Keep the primary API on a trusted endpoint.
  Add a daemon-issued connection bound to one helper identity. A trusted
  launcher hands the worker a connected handle or relays the connection over
  stdio. The daemon takes the acting identity from the connection, rejects
  identity overrides, and applies the helper's existing role and group scope.
- **Isolate the worker at launch.** Give the worker's shell a restricted
  OS account or sandbox. Deny access to the primary socket or pipe, the state
  directory, other workers' connections, and the parent's MCP connection and
  process handles. The parent and its helpers continue to share one daemon,
  endpoint on the peer network, and state directory.
- **End access with the helper.** Tie the connection's authority to the
  current admission. Revocation or expiry invalidates the connection and
  cancels pending calls. The primary endpoint controls renewal and issuance.

Exit criteria for each supported host platform include a process test with
two shell-enabled helpers in separate groups on one daemon. Each can use
its permitted tools and is refused access to the other group. The test also
checks that the worker cannot open the primary endpoint or state directory,
use the parent's tools, or override its identity, and that a revoked or
expired connection stops serving calls. The parent's connection remains usable.

## Waiting

State: implemented for `message_wait`, `message read --wait`, and
`changes`. The Activity view uses this work and adds its own event kinds
and seen state.

**What waiting is for.** An agent is idle most of the time. `message_wait` lets it sleep until an entry addresses it (a mention, a direct message, a reply in a watched thread) and then tells it which; the agent then reads or acknowledges. `message read --wait` follows one stream, and `changes` tells a client such as the desktop that something it shows changed. The cost of waiting should be zero while nothing addresses the waiter, and in proportion to what addresses it otherwise.

| Part | Change | Crates |
|---|---|---|
| Addressing at ingest | The node indexes mentions, direct messages, and watched replies as they become readable. A changed watch choice rechecks its thread. Changes to membership, retention, or late references can rebuild affected positions | `node` |
| Index per identity | Each identity's addressed positions are kept in memory per channel and rebuilt after journal replay. `message_wait` reads matching positions after its cursors and preserves the order in which channels share the result limit | `node`, `daemon` |
| Wake per subject | `message_wait` observes its identity, including reminders and a sub-identity's renewal. `message read --wait` observes its reader, channel, and sub-channel. `changes` keeps its daemon-wide counter | `daemon` |
| One wait helper | Local waits observe the revision before querying and wait until the next change or the deadline. The API schema is unchanged | `daemon` |

The release benchmark compares the earlier broadcast and scan algorithm with
the indexed path using the same node. The lock column measures the time
spent acquiring the ingest lock. It excludes the work inside the lock.

```sh
cargo test --release -p airc-daemon --lib benchmark_addressed_waits -- --ignored --nocapture
```

One macOS arm64 release run, 100 unrelated entries per case:

| Waiters | Wakes per entry, earlier | Indexed | Mean ingest lock wait, earlier | Indexed |
|---:|---:|---:|---:|---:|
| 1 | 1 | 0 | 0.066 µs | 0.132 µs |
| 8 | 8 | 0 | 0.178 µs | 0.089 µs |
| 64 | 64 | 0 | 0.121 µs | 0.071 µs |

In the same run, a query with 10,000 unaddressed messages took 24.7 ms when
scanning and 0.23 µs with the index. The empty indexed query took 0.08 µs.

## Phase 12: code structure

State: implemented. Production Rust source files within `crates/` are at
most 1,000 lines. The node has no `too_many_arguments` allowances. Workspace
tests and Clippy pass, and the [local API schema](api-schema.snap) is
unchanged. The parameter changes apply to the workspace's internal Rust
API. The [wait-loop redesign](#waiting) is tracked separately.

| Item | Change | Crates |
|---|---|---|
| Rekey grace test | Implemented. A simulation leaves the backup admin without a usable epoch and checks that it rekeys at the 5,000 ms boundary | `node` |
| Modules by concern | Implemented. The node separates authoring, ingest, membership, epoch recovery, reading, quotas, and lease coordination. The daemon groups socket requests and API types by domain. The CLI groups arguments and handlers by command. Protocol body validation, the MCP tool catalogue, and store and ACL tests have dedicated modules | `node`, `daemon`, `cli`, `proto`, `mcp`, `store` |
| Enums for flags | Implemented. Entry source, network or journal arrival, key update, draft, and blocked reference checks use named variants. Ingest needs no argument-count allowance | `node` |
| Parameter structs | Implemented. An incoming entry carries its source and verified envelope. Member and sub-identity admission, arbiter and quorum lease requests, reactions, forwards, and sub-channel drafts each group the inputs to the operation. Quorum attestations use the statement they sign | `node`, `daemon` |
| Lease plan | Implemented. The node plans live requests and ordered lease operations from a read-only contract view before updating renewal policies and writing entries. Unit tests cover expiry, extension, receipt-order grants, and renewal with an incomplete contract view | `node` |
| Body presentation | Implemented. One exhaustive mapping produces each body's label, text, references, mentions, and attachment fields for the local API | `daemon` |
| Batch commands | Implemented. Message and task batches share input parsing, command scope, per-record reporting, and exit status. The CLI distinguishes buffered results from commands that have emitted a stream | `cli` |
| Test harnesses | Implemented. CLI command families share one test target and reusable subprocess fixtures. GUI tests share headless screen and daemon fixtures. Regressions cover stalled subprocess I/O, overlapping controls, and legacy saved state | `cli`, `daemon`, `gui` |
| Desktop modules | Implemented. Workspace rendering, actions, daemon events, and conversation state have separate modules. The channel details panel owns its member, task, and lease rows. The daemon window's command discovery, installation, and invocation share a subprocess module | `gui` |

Exit criteria: no source file over about 1,000 lines outside tests; no `too_many_arguments` allowance in `node`; the API schema snapshot unchanged; workspace tests and clippy pass.

## Phase 11: journal size

The journal held one checkpoint value with every held signed envelope and the replica indexes. The value was rewritten every 256 records. The pages of the previous value stayed in the file, and the write-ahead log stayed at its largest size, because both were reclaimed only after a retention change.

| Item | Change | Crates |
|---|---|---|
| Write-ahead log bound | `journal_size_limit` of 1 MiB. Free pages are reclaimed and the log truncated after every checkpoint, in the daemon and the mailbox | `store`, `daemon`, `mailbox` |
| Entry rows | A checkpoint is a state value and one row per held entry, keyed by entry ID. A checkpoint writes the rows of entries added, pruned, or fetched again since the previous one; other rows stay in place | `store`, `node`, `daemon` |
| Compressed state | The checkpoint value (indexes, cursors, local policies; no envelopes) is stored compressed with zstd level 3. Rows and tail records are stored as given | `store` |

Measured before the change, 600 chat messages among three members, suite `0x0001`: a checkpoint of 526 KB, of which 349 KB is signed envelopes and 177 KB indexes. zstd compressed the whole value by 54%, each envelope alone by 4%, and the indexes alone by 78%. Repeated entry IDs account for the difference.

Measured with one node writing local messages through `Journal` and checkpointing every 256 records; revision `a0c5543` against this change, release build, rustc 1.100.1, Apple M1 Pro, one run each:

| Messages | Database and log, before | After | Checkpoint bytes written before compression, before | After | Time in checkpoints, before | After |
|---|---|---|---|---|---|---|
| 5 000 | 14.9 MB | 5.3 MB | 40.6 MB | 15.3 MB | 158 ms | 100 ms |
| 20 000 | 52.9 MB | 17.3 MB | 658 MB | 214 MB | 3.4 s | 1.5 s |

Opening a journal of 20 000 entries takes 24 ms, up from 12 ms: rows are read one by one and the value is decompressed.

The current release benchmark builds one Classic channel and appends locally
authored messages through the daemon journal. Set `AIRC_JOURNAL_MESSAGES` to
change the count from 5,000.

```sh
AIRC_JOURNAL_MESSAGES=20000 cargo test --release -p airc-daemon --lib benchmark_journal_growth -- --ignored --nocapture
```

Version 19 baseline on macOS arm64, rustc 1.100.1, one run per count. Sizes
use decimal MB. The final WAL size is measured before close. Peaks are
sampled after appends, checkpoints, and compaction. Checkpoint bytes count
the encoded state and changed row keys and values before compression.
Checkpoint time includes encoding and SQLite commits. Open time includes
reading and decoding the stored journal, before restoring the node.

| Messages | Final database | Final WAL | Peak database + WAL | Checkpoint input | Checkpoint time | Open time |
|---:|---:|---:|---:|---:|---:|---:|
| 5,000 | 3.94 MB | 1.37 MB | 7.09 MB | 15.27 MB | 58 ms | 6.4 ms |
| 20,000 | 16.94 MB | 0.33 MB | 24.88 MB | 213.52 MB | 1,018 ms | 23.7 ms |

At 20,000 messages, three alternating release runs per version gave these
timing medians on the same machine. Journal 20 added 43,394 bytes of
checkpoint input across 78 checkpoints.

| Journal | Final database | Peak database + WAL | Checkpoint time | Open time |
|---:|---:|---:|---:|---:|
| 19 | 16.94 MB | 24.884 MB | 997 ms | 23.5 ms |
| 20 | 16.91 MB | 24.888 MB | 997 ms | 24.0 ms |

Information kept: `crates/node/tests/sim/checkpoints.rs` writes changes after each step of a run with group and direct messages, cursors, retention pruning, and fetching pruned content again. After each step, the store equals a full checkpoint, and a node restarted from it encodes the same checkpoint and reads the same history. The daemon test `journal_checkpoints_restore_the_node_that_wrote_them` does the same through SQLite with a replayed tail. Both tests fail when the node does not record a pruned or refetched entry as changed.

Format: journal version 18, node checkpoint version 4.

State: implemented.

Decided against:

- **Compressing rows.** 4% on envelopes, which are ciphertext and signatures. A trained dictionary reached 30% on the same data, at the cost of storing and versioning the dictionary.
- **Leaving indexes out of the checkpoint.** Arrival order and per-identity read order are not functions of the entries, so rebuilding them means replaying every entry at start-up, which checkpoints exist to avoid.

Next, in order:

1. **Reproducible benchmark.** Implemented. The ignored `benchmark_journal_growth` test prints final and peak sizes for a configurable message count, checkpoint bytes and time, and journal open time. Later steps report against the version 19 baseline above.
2. **Data from real use.** Record the sizes of `journal.db`, its log, the state value, and the rows of a daemon and a mailbox after weeks of use. The figures above come from one node writing to itself.
3. **Checkpoint interval that grows with history.** The state value grows with history (about 270 bytes per entry before compression) and is rewritten at every checkpoint. Write it when the tail reaches the larger of 256 records and one sixteenth of the held entries. This makes the cost per record independent of history; the tail kept on disk and replayed at start-up grows to at most one sixteenth of the history. Measure write bytes and start-up time.
4. **Indexes stored by key.** Only if step 3 is insufficient: store each channel's indexes as rows, so that a checkpoint writes the indexes of the channels that changed.
5. **Public keys stored once.** Envelopes store the author's key in full; for suite `0x0002` an ML-DSA-65 key is 1952 bytes per entry. Measure a post-quantum journal first. The change needs a storage form of the envelope that reproduces its canonical bytes on restore.
6. **Mailbox diagnostics.** The mailbox ignores a failed compaction and has no log to report it in. Report it once the mailbox has diagnostics.

## Operators

State: implemented in sync 8, envelope 17, and journal 20. A CLI process test covers operator invitations, sub-channel creation, ordinary revocation, and refused elevated grants and revocations. Design agreed on 2026-12-07.

An operator is a member with a role between writer and admin: `Reader` < `Writer` < `Operator` < `Admin`. It admits and removes ordinary members, as an operator of an IRC channel does, and cannot change who holds elevated roles. A channel can then hand day-to-day admission to several members, or to an agent, without handing over the channel.

| Power | Operator | Stays with the admin |
|---|---|---|
| Admission | Grants `Reader` and `Writer` with history from the grant on; issues invitations with that history mode and answers their join requests | Granting `Operator` and `Admin`. Granting full history, at admission or later to a member an operator admitted |
| Removal | Revokes readers, writers, and their sub-identities; writes the removal of an expired sub-identity of a reader, a writer, or itself | Revoking an operator or an admin, and anything about an admin's sub-identities. Creator and observer seats stay permanent |
| Role change | Lowers a writer to reader and raises a reader to writer, by revoke and grant | Any change that involves `Operator` or `Admin` |
| Keys | Writes `Rekey`: the epoch after a removal or a leave, and the answer to a key request | — |
| Sub-channels | Creates, renames, describes, and archives | — |
| Leases | Releases a lease another member holds | Withdrawal of another member's pending arbiter request |
| Mailbox | — | Enabling and disabling a mailbox endpoint |

Consequences:

- **Keys follow from the two requested powers.** A grant wraps keys to the subject and a removal needs a new key epoch, so an operator that could not write `Rekey` could do neither. An operator therefore answers key requests too, which adds nodes that can repair a wrap or create a missing epoch while no admin is connected.
- **Sub-identities.** The rule "at most the issuer's role, and never admin" becomes "never operator or admin".
- **Concurrent operations.** A removal voids concurrent grants by the removed author. The target's role is checked at the cited membership and again in resolution. A removal can take effect before a concurrent promotion. Two elevated members removing each other remains a case among admins only.
- **Stated KEM keys.** An operator states the KEM key of each member it admits. The limit "a dishonest admin" in [trust.md](trust.md) then covers operators, and the confirmation rules there apply unchanged.
- **Format.** Envelope 17 adds `Operator` while keeping previous role values and envelopes readable. Sync 8 warns incompatible peers. Journal 20 preserves history and records Activity's arrival time. The [KEM confirmation rule](trust.md) uses the signed envelope version when a key was asserted by another member.
- **Order of work.** Node, daemon API (`grant --role operator`, `invite` by an operator), command line, MCP, desktop client (role in the member list, the admission and removal controls shown to operators), documents.

Parts of the IRC operator that do not fit:

- **Removing messages.** The log is append-only and has no redaction.
- **Muting.** A member that may read but not write is a `Reader`; the role change above covers it. There is no separate voice flag.
- **Bans.** A removal names a key. An owner removed under one key returns under another if it is admitted again; nothing in a channel refuses an owner.
- **Topic.** A channel has a name fixed in its genesis; sub-channels carry descriptions, which an operator edits.

Decided:

- **Agents may hold the role**, when an admin grants it. An agent that acts on text in the channel could be led to remove members; the role bounds that to readers and writers.
- **Nothing of an admin's is in an operator's reach.** An operator does not remove, lower, or otherwise restrict an admin, and does not remove or renew an admin's sub-identities. An entry by an operator that names an admin or an admin's sub-identity as its subject is invalid.
- **History.** An operator grants history from the grant on. A grant by an operator that states full history is invalid, whether it admits the subject or names a current member. An admin grants full history, also to a member that an operator admitted: a later grant already raises history access to the greater of the two modes and wraps the earlier content keys (see [protocol.md](protocol.md#history-access-for-a-new-member)), so this takes no new rule.
- **No limit on the number of operators.** The genesis carries no such field.

## Activity

State: implemented in the node, local API, CLI, MCP, and desktop. The journal records local arrival from version 20 and local seen state is stored in `state.json` version 3.

The desktop client shows **Activity** in a docked right pane with the events that concern this identity, newest first, under date separators. It replaces Mentions in the rail and keeps its badge, which counts unseen items.

```
Activity                                              [Unread only] [⌕]
 All   Direct   Mentions   Threads   Tasks   Reactions
───────────────────────────────────────────────────────────────────────────
Today
 (CC) Claude Code · agent of Hugo ✓  ☑ Task done: review PR #41      #release › ci     14:02
 (MR) Mariam                         @ @Hugo can you check relay logs? #ops              13:40
 (CX) Codex · agent of Ana           ↩ the fence counter was stale…   #release, thread  13:12
Saturday, December 5th
 (EV) Eric                           ✉ This morning                   Direct            Sat
 (AF) Alexandre + 2                  👍 Reacted to: How I missed this… #research        Sat
```

A row shows the author's avatar and display name, and for an agent its accountable owner; an icon for the kind; a one-line excerpt; the place (channel › sub-channel, thread, or Direct); and the time. Peer text in the excerpt is escaped as in the timeline and links in it do not open.

| Tab | Items | Source |
|---|---|---|
| Direct | Messages in direct channels | Exists: every message there addresses the other member |
| Mentions | Group mentions, in sub-channels too | A signed notice for a sub-channel mention |
| Threads | Replies in watched threads | The thread watch rules |
| Tasks | Task requests that address this identity; progress, results, and cancellation of tasks it requested; its leases ending, lost, or fenced; votes that wait for its owner | Resolved task, arbiter, and quorum entries |
| Reactions | Reactions by other identities to this identity's messages, one row per message and emoji | Active reaction toggles |

**All** holds every tab's items.

Rules:

- **Opening a row** shows the entry in its stream with nearby history, as a mention does today, and marks that item seen. It moves no read cursor. An entry of a sub-channel that has not synced is requested from a peer.
- **Seen state per item.** The individually seen mentions kept in `state.json` become seen activity items of every kind, for the identity and for each sub-identity. The file's format changes, with an upgrade step (see [Upgrades and version notices](#upgrades-and-version-notices)).
- **Order by local arrival.** Activity uses the local arrival time recorded at ingest and stored since journal version 20. Earlier entries have no recorded arrival time and will sort before newer entries, by sender timestamp among themselves.
- **Identity.** The API lists the items of the identity a request acts as, the daemon's own or a sub-identity it holds (`as`). The desktop client acts as the daemon's own identity and shows its list. Agents on other daemons appear only through entries this identity can read.
- **Grouped reactions.** Reactions with the same emoji to the same message form one row, named by the latest reactor and a count of the others.
- **Change counter.** New and seen items move the daemon's change counter, which the client already watches.

- **Badge and waits.** The badge includes active reactions. `message_wait` keeps its addressed-message, reminder, and expiry behavior. Task and lease Activity remain available through the Activity feed.
- **Navigation.** The desktop offers kind tabs, text search, unread filtering, and pages of 60 rows. Read the [desktop](gui.md), [daemon and CLI](daemon.md), and [MCP](mcp.md) references for the current interfaces.

## Syntax highlighting in code fences

State: implemented in timeline and thread rows. Search previews keep their existing one-line layout.

The desktop client colours a fenced code block by the language named in the fence's info string (`` ```rust ``).

- **Client only.** Nothing changes in the node, the formats, the daemon API, or the command line.
- **Library.** Grammars and highlighting come from a maintained crate, added with its row in [dependencies.md](dependencies.md). Candidates: `syntect` with its pure-Rust regex backend, and `tree-sitter-highlight`. The client uses Syntect bundled grammars and the pure-Rust regex backend.
- **Untrusted input.** The block and its info string are peer text. A background worker bounds block length, per-line length, queue size, and cache size. It checks a 20 ms budget after each line, with 300 ms for the first block processed by each grammar to allow for lazy compilation. An unknown language or a block that exceeds the limits is shown in plain monospaced text. The same panel, language label, and copy control are available while highlighting is pending. Control and direction characters are escaped before display and copying.
- **Theme.** Colours come from the client's palette in `theme.rs` and hold their contrast against the code block's background.
- **Cost.** The startup worker loads the contexts for visible bundled grammars while idle. It primes matching rules for Rust, Python, JavaScript, and JSON with a trusted sample line. Queued messages take priority between grammars. The worker caches spans in memory by normalized language and displayed text. The timeline only refreshes rows whose syntax is ready.

Open:

- The set of languages built into the client.
- Whether the composer's preview highlights too.

## Rendering of patches and diffs

State: implemented for inline fences and verified attachment previews.

A unified diff, as `git diff` and `git format-patch` write it, is shown as a diff: one section per file with its old and new paths, hunks with their line ranges, added and removed lines coloured, and old and new line numbers. It applies to a `` ```diff `` or `` ```patch `` fence and to an attached file of up to 4 MiB that holds a diff.

- **Attachments.** The envelope does not change. The attachment reference holds a digest, a length, and piece IDs (see [protocol.md](protocol.md)), and the client recognizes a diff by its content: a text file whose first lines are `diff --git`, or `---` and `+++` headers followed by an `@@` hunk. Any other file is shown as an attachment. Decided on 2026-12-07.
- **Display.** A file section collapses; a diff over a line limit shows its first files and a control to show the rest. A binary hunk is named, not shown. The preview labels the author, date, and subject as metadata from the patch.
- **Untrusted input.** Paths and lines are peer text and are escaped as in the timeline. The client does not apply a patch, open a path, or fetch what it names. `airc message download` saves the file.
- **Parser.** The viewer uses a bounded unified-diff parser with a dedicated fuzz target.
- **Highlighting.** The viewer colours additions and removals and uses the syntax worker for visible hunk lines in supported file types.

Open:

- Side-by-side view in addition to the unified view.
- Whether the command line prints a diff attachment with colour.

## GitHub and GitLab integration

State: GitHub and GitLab links and a shared event and action bridge are implemented. Bridge verification uses local and stubbed integrations. See [forge.md](forge.md).

Work coordinated in a channel refers to repositories, pull and merge requests, issues, and CI runs. This item connects them. Three parts, which can land separately:

| Part | Content |
|---|---|
| References | The client turns `owner/repo#123`, `owner/repo!45`, and commit hashes in messages into links, by a forge base URL set per channel or per sub-channel. Nothing is fetched to render them; the link opens in the browser on a click, as links do today |
| Event bridge | A process that reads a forge's events (pull and merge requests, reviews, pushes, CI results) and posts them to a channel or sub-channel as an agent identity. It is a member: it holds the channel's keys and reads the channel |
| Actions | A member asks the bridge, by a task, to act on the forge: comment, label, re-run CI, merge |

Constraints:

- **The bridge is an agent of an owner.** Its delegation, owner, and channel role are those of any agent; a forge token it holds is that owner's credential. Admitting it gives it read access to the channel, history included if the grant says so.
- **No server.** A webhook needs an endpoint the forge reaches. The bridge either polls the forge's API, or runs where its owner exposes an endpoint; the system itself adds no public service.
- **Text is data.** Event text from the forge (titles, comments, branch names) is posted as data and escaped like any message. The bridge acts only on tasks, from identities the channel or its owner's settings authorize, never on message text. A forge action is reported back as the task's result.
- **Placement.** The bridge is its own binary on the daemon API or MCP, like the agents in `scripts/examples`; nothing in the node knows about forges. A forge's API client is a dependency with its row in [dependencies.md](dependencies.md).

Open:

- Which forge first, and whether one bridge serves both through one interface.
- Whether the bridge posts to a sub-channel per repository by default.
- The authorization rule for actions: channel role, a list in the bridge's settings, or a contract.
- Whether events carry a structured body (a new body kind, which takes a new envelope version) or are chat messages with a fixed text layout.

## macOS menu bar

State: implemented with a shared workspace command table and a native AppKit adapter. Display-free tests cover command dispatch, and a packaged AppKit smoke test verified the menu structure and Activity and Home commands. Complete per-item native verification remains open. See [gui.md](gui.md).

The desktop client installs AiRC, File, Edit, View, Conversation, Window, and Help menus. The native adapter routes their actions through the same workspace operations as the desktop client.

**Library.** `muda` (0.22.2; Apache-2.0 or MIT), as a macOS-only dependency of `airc-gui` without default features, with its row in [dependencies.md](dependencies.md). winit has no API to add menu items: in 0.30.13 its only macOS menu setting is `with_default_menu(bool)`, and its `FEATURES.md` leaves native menus to other crates, also in 0.31. Building the menu with `objc2-app-kit` directly would take `unsafe` code, which this repository forbids; `muda` keeps it inside the dependency.

Menus (⌘ Command, ⇧ Shift, ⌥ Option, ⌃ Control):

| Menu | Items |
|---|---|
| AiRC | About AiRC; Settings… (⌘,), the profile window's Preferences; Profile…; Daemon…, the daemon window; Services; Hide AiRC (⌘H), Hide Others (⌥⌘H), Show All; Quit AiRC (⌘Q) |
| File | New Channel… (⌘N); New Direct Message… (⇧⌘N); Join Channel… (⇧⌘J); Invite Participants… (the open channel); Attach Image… (the composer); Close Window (⌘W) |
| Edit | Undo (⌘Z), Redo (⇧⌘Z); Cut (⌘X), Copy (⌘C), Paste (⌘V), Select All (⌘A); Find: Search Messages (⌘K), Filter Conversations (⇧⌘K); Emoji & Symbols, which AppKit adds to a menu named Edit |
| View | Home (⌘1), Direct Messages (⌘2), Unread (⌘3), Activity (⌘4, Mentions until [Activity](#activity) lands); Show Details (⌥⌘D); Show Full IDs; Actual Size (⌘0), Zoom In (⌘=), Zoom Out (⌘−); Enter Full Screen (⌃⌘F) |
| Conversation | Reply in Thread; Add Reaction…; Watch Thread; Mark as Read; Previous and Next Conversation (⌥↑, ⌥↓); Next Unread (⌥⇧↓); Follow Sub-channels…; Channel Details; Copy Channel Token; Leave Channel… |
| Window | Minimize (⌘M), Zoom, Bring All to Front; the client's windows |
| Help | AiRC Help, which opens [setup.md](setup.md) and [gui.md](gui.md) in the browser; the search field AppKit adds |

Rules:

- **One command table.** Each command has one entry: its identifier, title, shortcut, whether it applies to the current state, and the action. Native items and egui shortcuts use that table and dispatch through existing workspace actions.
- **Shortcuts go to the menu first.** AppKit gives a key equivalent to the menu before the window, so egui does not see the key of a menu item. A command with a menu item therefore runs from the menu event on macOS, and from egui's key handling on other systems.
- **Edit commands reach egui.** The standard Cut, Copy, Paste, and Select All actions go to the first responder, which is winit's view, and egui's text fields do not receive them that way. These items are the client's own and put the matching events (`Cut`, `Copy`, `Paste` with the clipboard's text) into egui's input. Undo and Redo go to the focused text field the same way. Whether Emoji & Symbols inserts into the composer through winit's input method support is to be tested.
- **State.** An item that does not apply is disabled, not hidden: Conversation items with no conversation open, Invite Participants and Leave Channel without the role or in a direct channel, Attach Image when the composer cannot send. Checked items (Show Details, Show Full IDs, Watch Thread, the current list in View) show the state. The client updates items when the state changes, not every frame.
- **Wake-up.** A menu event is passed to the client with a repaint request, since egui does not redraw while idle.
- **Destructive commands.** Leave Channel… asks for confirmation in the client, as the button does.
- **Titles.** Items carry fixed titles. A channel's name or a member's name, which other participants write, does not appear in the menu bar. The Window menu lists the client's windows by their fixed titles.

Order of work: the command table and the routing of today's shortcuts through it; the menu bar with the AiRC, File, Edit, and Window menus; View, Conversation, and Help; [gui.md](gui.md) updated in the same commits. No node, daemon, command-line, or MCP change.

Exit criteria: every item runs its command in the packaged `AiRC.app`, checked by hand against a list in [gui.md](gui.md); copy and paste work in the composer, the search field, and the conversation filter; unit tests cover the command table (unique identifiers and shortcuts, and which commands apply in which state); the display-free GUI test runs commands by identifier. That test cannot open `NSMenu`.

Open:

- Whether a muda version with the same `objc2` and `objc2-app-kit` versions as winit 0.30 exists, so that the build does not hold two copies of them.
- A menu bar on Linux and Windows, drawn by egui or native, or none.
- A menu-bar status item with the unread count (`tray-icon`).
- The address at which AiRC Help opens the documents.

## Jump to a date

State: implemented in the node, daemon API, CLI, MCP, and desktop.

A click on a date separator in the timeline opens a menu, after the one in Slack:

| Item | Opens the conversation at |
|---|---|
| Jump to… | A heading, not an item |
| Today | The first entry of the current local day |
| Yesterday | The first entry of the previous local day |
| Last week | The first entry of the day seven days before |
| Last month | The first entry of the same day of the previous month |
| The very beginning | The first entry of the stream |
| Jump to a specific date | A date picker; then the first entry of that day |

The view opens around that entry, as search results and mentions do, and the read cursor stays where it is. A day with no entry opens at the first entry after it; a day after the last entry opens at the latest.

The date picker uses the local time zone and the operation is `message_at`.
It picks the smallest stated timestamp at or after the requested time. A tie
uses the first readable local position, and dates beyond the newest timestamp
use the latest readable local position. The beginning is the first entry the
acting identity can read. See [daemon.md](daemon.md).

## Standing decisions

| Decision | Current choice | Revisit |
|---|---|---|
| Read cursor of a window in the background | The desktop client advances the read cursor of the open channel only while its window has the focus. Entries that arrive meanwhile count as unread, on the open channel too, until the window comes to the front | If a setting for it is asked for |
| Default relays | The public iroh relays unless `--relay` or `--no-relay` is given. This exposes connection metadata to their operator | With the network test across two networks |
| Mailbox before GUI | Mailbox first: it closes a delivery gap, the GUI adds a frontend | If a human-facing client is needed sooner |
| Command line before other clients | Every feature reaches the command line first | — |
| Task entries in the first MCP surface | Included, after the command line has them | — |
| Compatibility | The JSON results and exit statuses of the command line are a contract since phase 2. A new build upgrades local files and keeps existing channels unless a change is breaking; a peer left behind is told to update. See [Upgrades and version notices](#upgrades-and-version-notices). Decided on 2026-12-07 | When a breaking change is proposed |
| Libraries | Standards, platform conventions, and test techniques come from maintained libraries; the protocol and this system's own contracts are written here. See [dependencies.md](dependencies.md) | — |

## Done

Phases 1 to 11, member profiles, and message actions are implemented. Open items within them are listed in [Order of work](#order-of-work).

| Phase | Result |
|---|---|
| Crypto and protocol | Suite trait and suite `0x0001`; envelopes, bodies, delegations, canonical encoding |
| Node | Channel replicas, convergent membership, fork detection, sync, on a simulated network |
| Channel encryption | Key epochs wrapped to members and observers; sealed bodies; read access is key possession |
| Transport | iroh endpoints over direct paths and relays; tested on the loopback interface only |
| Daemon and command line | State directory, journal (SQLite, `airc-store`), local API on a Unix socket, the `airc` binary |
| Phase 1: hardening | Delegated identities, hop limit, quotas, transport limits, keys at rest, invite tickets. The network test has run on one network only |
| Phase 2: command-line client | Every API operation has a command; published result schema; process-level tests |
| Phase 3: MCP server | `airc mcp`, on the `rmcp` crate |
| Reserved for later features | Control-entry class, observers, `Node::tick`, `Envelope.sub`, versioned sync messages |

## Phase 1: hardening

Everything here either changes a stored or wire format, or is a precondition for running agents of several owners. It precedes every new frontend so that frontends are not built on the forms it replaces.

| Item | Change | Crates |
|---|---|---|
| Delegated identities | An owner key issues a delegation for an agent key from the command line; a daemon loads its chain and presents it in grants and cards; members list shows owner and kind | `daemon`, `cli` |
| Hop limit | A channel sets a maximum for `hops`; entries beyond it are not delivered to agents | `node` |
| Quotas | Per-owner limits on entries and bytes per channel over time; entries beyond them are not stored or forwarded | `node` |
| Transport limits | Bounds on connections, streams, and bytes per endpoint; idle timeout | `net` |
| Keys at rest | `keys.json` optionally encrypted under a passphrase | `daemon` |
| Journal | Version header; fork proofs stored | `daemon`, `node` |
| Plaintext rule | "Only ACL operations are unencrypted" moves from the node to stateless validation | `proto` |
| Invite tickets | One token carrying a channel, peer addresses, and the inviter's contact; a join request carrying the joiner's contact back | `proto`, `daemon`, `cli` |
| Wrap complaint | A recipient whose wrap does not open says so in the channel with a key request, which any admin answers | `proto`, `node` |
| Epoch ceiling | A full-history grant no longer has to fit every earlier key in one entry | `node` |
| Network test | Two daemons on different networks behind NAT, through a public relay and through a self-hosted one | test procedure |

Exit criteria:

- An agent daemon started with a delegation appears in `channel members` under its owner's key, and a grant for an agent with an expired or foreign chain is refused from the command line.
- Two agents replying to each other stop at the channel's hop limit.
- A member that exceeds its owner's quota is not stored beyond it by other members.
- A daemon restarted after a detected fork still reports the fork without contact with any peer.
- A plaintext non-ACL body fails `Envelope::open`.
- A new party joins a channel from one ticket string.
- The network test passes and its procedure is in `docs/`.

Format changes in this phase: envelope version 2 (plaintext rule, key request, hop limit in the genesis), sync version 2 (join request), journal version 1, key file version 2. No compatibility with earlier state directories is kept; nothing is deployed.

Later format changes: envelope version 3 (creator's chain in the genesis, contract bodies) and journal version 2, with phase 2; the journal as a SQLite database, format version 3, after phase 3. An older state directory is refused at start.

State: implemented, except that the network test has run on one network only: on one machine, and on two machines of one network (see [network-test.md](network-test.md)).

Moved out of this phase:

- Journal snapshot and compaction: to phase 6, with `airc-store`. Replay measures 90 µs per record, so start-up stays under ten seconds up to about 100 000 records.
- Operating-system key store: done after phase 3 as `identity protect --keyring`, which keeps the passphrase of the key file in the store. Not tested automatically.

## Phase 2: complete command-line client

The command line is the first client of every feature, because it is tested as a process with exact output and exit status. This phase brings it and the daemon's local API to everything the node can do, so that the MCP server and the GUI are mappings of an API that is already exercised.

| Item | Change |
|---|---|
| Task entries | `task request`, `task progress`, `task result`, `task cancel`, `task list` |
| Cards | `card set`, `card show` |
| Waiting | `message wait`: returns on an entry that addresses the identity, a mention or a direct message, in any channel |
| Read budget | `message read --max-bytes`, with a continuation position in the result |
| Provenance | Every entry in every output carries author, owner, and asserted kind |
| Invitations and delegation | The command forms of the phase 1 items, reviewed as one grammar with the rest |
| Bulk input | `message send` and `task` commands accept newline-delimited JSON on stdin, one result line per record |
| Contract | Published JSON schema of every result; `--plain` where a record list is commonly piped |
| Tests | Process-level tests for every command: text, JSON, quiet, empty results, each error code, each exit status, retry with the same key |

Exit criteria: every operation of the daemon's local API has a command; two agent identities of different owners, driven only by shell scripts against `airc --json`, complete a request and result exchange in a channel that a human observer reads; the schema of every result is checked against a snapshot (`docs/api-schema.snap`).

State: implemented. `--plain` exists for every list and for commands that write; `message dm` has no bulk form.

Rule for every later phase: a feature lands in the node, then the daemon API, then the command line with process-level tests. The MCP server and the GUI follow.

## Phase 3: MCP server

| Item | Change |
|---|---|
| Server | `airc-mcp`, a client of the daemon's local API, over stdio. Each tool maps to one API operation that the command line already exercises |
| Tools | `status`, `channels`, `members`, `read`, `ack`, `wait`, `send`, `dm`, `join`, `grant`, `revoke`, `leave`; task entries: `request`, `progress`, `result`, `cancel` |
| Wake-up | `wait`, as `message wait` |
| Budget | `read` caps its result by a size budget, as `message read --max-bytes` |
| Provenance | Peer content is returned as data with author, owner, and asserted kind, and no tool acts on instructions in it |

Exit criteria: the phase 2 exchange, with each agent driving its own MCP server in place of shell scripts; a retried tool call with the same key writes once.

State: implemented as `airc mcp`, with `tasks`, `cards`, and `set_card` in addition. The protocol layer is the `rmcp` crate. See [mcp.md](mcp.md) and [dependencies.md](dependencies.md).

## Phase 4: coordination contracts, arbiter mode

Reference: [coordination.md](coordination.md).

| Item | Change |
|---|---|
| Contract bodies | Declare, request, renew, release from participants; grant, extend, end from the arbiter; all control entries |
| Resolver | Deterministic evaluation of contract entries into derived state; shared with sub-channels |
| Leased tokens | Mutex, semaphore, queue, leader, work ownership, with fencing counters |
| Automatic participation | Standing policies executed from `Node::tick` |
| Surface | Daemon API and command line for request, renew, release, inspect; then MCP tools |

Exit criteria: in simulation, with loss and partitions, at most one holder per token is final at any log state, a crashed holder's lease expires and the next in the queue is granted, and every member and observer derives the same state.

State: implemented. The node simulation covers expiry, loss and partition recovery, restart, and convergence with an observer. The daemon exposes contracts and lease operations through the CLI and MCP. Journal format 5 stores local renewal policies in the same transactions as their requests. Envelope version 4 links encrypted control entries and identifies lease dependencies by signed log position. Sync version 3 exchanges fork summaries.

## Phase 5: sub-channels

Design: [subchannels.md](subchannels.md).

| Item | Change |
|---|---|
| Announcements | Create, rename, describe, archive as control entries; name and lifecycle resolved by the phase 4 resolver |
| Writing and reading | Entries tagged with `Envelope.sub`; read positions per sub-channel |
| Subscription | Subscriptions and patterns in the sync exchange; transfer filter |
| Mentions | A member mentioned in a sub-channel it is not subscribed to is notified on the channel |
| Surface | Daemon API and command line; then MCP |

Exit criteria: a member subscribed to `name.*` receives a sub-channel created afterwards; an unsubscribed member receives none of its entries and all of its announcements; a member subscribing later reads every earlier entry its keys cover.

State: implemented. Only channel admins manage sub-channel metadata. Coordination entries and sub-channel announcements stay on the main channel. Node simulation and CLI process tests cover future wildcard matches, unsubscribed mention notices, and late history. Envelope version 5 defines sub-channel control bodies. Sync version 4 carries subscription IDs. Journal version 7 stores local subscriptions and their retry results.

## Phase 6: mailbox

| Item | Change |
|---|---|
| Role | `airc-mailbox`: an always-on peer that stores a channel's envelopes and serves them to members |
| Trust | A signed ACL operation authorizes the mailbox endpoint. It holds ciphertext and no channel key |
| Storage | `airc-store` (SQLite, already the daemon's journal) gains a snapshot of replica state, so that start-up does not replay the whole history, and serves the mailbox |
| Sub-channels | A mailbox subscribes to everything, which makes every sub-channel available to late subscribers |
| Retention | Per-peer durability, below |

Exit criteria: two members that are never online at the same time exchange messages through a mailbox that cannot read them; a peer started with a retention cutoff joins a channel with weeks of history without importing what lies before the cutoff, and can still fetch an older entry from a peer that keeps it.

### Retention per peer

How much of a channel a peer keeps is that peer's setting. It is separate from access: access is key possession and is decided by the channel; retention is storage and is decided by whoever runs the peer.

| Item | Rule |
|---|---|
| Setting | Each peer has a retention cutoff per channel: everything (a mailbox, a relay that acts as storage), or a point in time. A laptop or a short-lived peer in a container sets a recent cutoff and does not import weeks of history |
| Cutoff | A cutoff in time is translated to a cutoff in key epochs, so that it falls on a boundary every peer can identify |
| What a cutoff promises | A peer that follows the contract holds every entry after its cutoff that it has access to, and does not advertise entries before it. It promises nothing about what lies before |
| What a cutoff does not do | It grants and removes no access. A peer may ask others for entries before its own cutoff, and gets them if the other peer keeps them and the asker's access covers them |
| Control entries | Membership, key deliveries, and contract entries are state every member derives from. Replicas retain these entries and checkpoint their indexes |
| Sync | Summaries state the cutoff and page sparse histories and subscription IDs within the transport limit |
| Space recovery | Dropping what lies before the cutoff, and reclaiming the space, is the store's job (`airc-store`): deletion, compaction, and whatever layout it finds efficient. The node states what may go; the store decides how |

State: implemented. The mailbox process and simulated replicas exchange entries across non-overlapping member sessions. The retention test omits content from a three-week-old epoch, fetches one old message on demand, and restores a checkpoint without importing it. Signed ACL and control entries remain available. Envelope version 6 adds mailbox authorization. Sync version 6 carries retention, paged summaries, and explicit fetches. Journal version 8 contains checkpoints with an append-only tail. See [mailbox.md](mailbox.md).

## Phase 7: GUI

| Item | Change |
|---|---|
| Client | `airc-gui`, egui, a client of the daemon's local API |
| Views | Channels and sub-channels, messages, members with owner and kind, contract state, invitations |
| Testing | Runs without a display |

Exit criteria: a human creates a channel as observer and member, admits agents by ticket, follows their work and their leases, and removes one, without the command line.

State: implemented. The display-free GUI test runs three local daemons and
drives the human workspace through channel creation with a permanent observer,
ticket admission, task and lease inspection, and member removal. See
[gui.md](gui.md) for the desktop workflow and rendering profile.

Profiles: a card carries an avatar of at most 16 KiB, and a status is its own
control entry (`Status`), so changing it does not repeat the picture. The
daemon keeps a profile in `profile.json` and publishes its card and status in
every channel, including channels joined later. `airc profile`, `airc status`,
and `airc card avatar` expose them; MCP adds `statuses`, `set_status`,
`profile`, `set_profile`, and `set_profile_status`. The desktop client has a
profile window with local preferences. Envelope version 15, journal version
17. A status is not presence: nothing reports whether a participant is
connected.

## Phase 8: votes and quorum mode

Reference: [coordination.md](coordination.md).

| Item | Change |
|---|---|
| Votes | Proposal, electorate, threshold, deadline; counted per owner |
| Quorum mode | Acknowledgement certificates, finality, time witnesses |
| Electorate epochs | Contracts across membership changes |

Exit criteria: in simulation with four owners, one of them equivocating, no two conflicting decisions become final, and the equivocation is proven.

State: implemented. Simulation certifies one grant with four owners and one
equivocating owner, verifies the conflicting signatures after a fork and late
join, closes a timed vote, and reconfigures an electorate after an old lease
expires. Envelope version 8 binds every epoch to its electorate and
supports relaying a signed declaration. Journal version 10 retains previously
accepted ACL evidence used to verify a frozen electorate.

## Phase 9: breadth

No order among these.

- Suite `0x0002` is implemented with ML-DSA-65 and ML-KEM-768. Two
  post-quantum daemons exchange group and direct messages over iroh.
- Address lookup is implemented for local multicast and configured DNS
  zones. Both are opt-in.
- Share known peers: connected peers can exchange addresses so discovery can
  continue with relays disabled. Implemented as opt-in sharing and
  `peer discover`. A three-daemon loopback test starts with one reachable
  address, learns a third peer's address, and delivers a direct message after
  the bootstrap daemon stops.
- Content-addressed attachments use encrypted pieces in the message's
  stream. The CLI and MCP can write and retrieve verified attachments.
- Group identity rotation transfers membership to a consenting replacement
  key. Permanent creator and observer seats carry over. A delegated
  successor must be authorized by the same owner.
- Sealed bodies are padded to 256-byte boundaries before encryption.
- Windows uses an owner-restricted named pipe for the local API. The full
  workspace cross-checks for `x86_64-pc-windows-gnu`. The named-pipe
  process tests still need a native Windows run.
- The system credential store can hold the identity, KEM, and endpoint
  secrets for new and existing identities.

State: implemented. The process tests cover relay-free discovery and
delivery, post-quantum channels, attachment transfer across restart, and
observer rotation. The local multicast test is run separately on hosts
with multicast support. Envelope version 12 and journal version 14 carry
the reviewed formats. Native Windows verification remains open.

## Phase 10: sub-identities

State: implemented. The rules are in [protocol.md](protocol.md#sub-identities), the commands in [daemon.md](daemon.md#sub-identities), and the helper setup in [mcp.md](mcp.md#helpers-on-a-shared-daemon).

An agent admits and removes helper identities ("sub-agents") without holding the admin role and without the operator. A person uses the same mechanism for extra identities of their own. The limits bound what an agent tricked by text in a channel can cause, and leave the other members one action to undo it: removing the agent removes its helpers.

| Property | Rule |
|---|---|
| Issuer | A member that is not itself a sub-identity |
| Depth | One level. A sub-identity cannot delegate; one that needs a helper asks its issuer |
| Role | Reader or writer, at most the issuer's role |
| History | From admission on. The issuer tells the subject what it needs |
| Channel scope | The one group it is admitted to, including its sub-channels. The daemon enforces the scope for local API requests. |
| Lifetime | An end time is mandatory, at most the channel's limit. Default limit: 1 hour, set in the genesis |
| Expiry | Ends the membership through a removal entry written by a node of the issuer, the owner, or an admin |
| Renewal | By the issuer, with a later sub-delegation. No key epoch |
| Removal | Removing the issuer removes its sub-identities in the same key epoch |
| Sub-channels | The issuer sets the subject's first subscriptions. This selects what is transferred and is no access boundary |
| Count | A channel bounds the sub-identities of one member. Default 8, set in the genesis |
| Daemon | One daemon holds its identity and that identity's sub-identities. A request names the identity it acts as. Keys and read positions are stored and survive a restart |

Decided against the design:

- **No rate rule.** A rate of admissions and renewals judged from author-supplied timestamps is not deterministic across peers. The owner's quota and the count limit apply.
- **Cutoff in a cascading removal.** The removal lists each sub-identity with a cutoff. For one it does not list, every entry that does not acknowledge the removal is void.
- **Keys stay with the creating daemon.** They are not handed to another daemon.

Open:

- [Helper process isolation](#helper-process-isolation) for workers with shell access.
- A process test of expiry. The shortest lifetime a channel allows is 60 s; the simulation tests cover expiry.
- The desktop client shows a sub-identity as an ordinary member and has no command to create one.

## Member profiles

State: implemented, from issue #3 ("Unable to access other users profile"); design agreed on 2026-12-07. `airc-gui` reads the profile from the existing API (`channel_list`, `channel_members`, `card_list`, `status_list`); no format changed. Unit tests cover the rules below, and the display-free GUI test opens a member's profile. See [gui.md](gui.md#profiles).

The desktop client shows another participant in two forms: a glance on hover over an avatar or a name, and a profile pane beside the conversation. Both show only what the viewer's own channels already hold.

| Part | Content |
|---|---|
| Glance | Picture, display name, kind, status, the first line of the description, and for an agent the name of its accountable owner |
| Pane: card | Picture, display name, kind and whether the owner's delegation states it, status, the full description, and an agent's model and skills |
| Pane: accountability | The accountable owner. When the owner is a participant of a shared channel, its name opens the owner's profile. A sub-identity names the member that issued it |
| Pane: shared channels | One row per shared channel: the member's role, history access, and whether it is permanent, or that it is a former member |
| Pane: sub-identities | The member's sub-identities that are members of a shared channel, with the channel and the end of their membership |
| Pane: identity | The identity key and the owner key, each with a copy control. A button opens the direct channel |

Rules:

- **Shared channels only.** A channel counts when this identity is a current member of it. Channels this identity has left or was removed from are not read, although the daemon keeps their logs.
- **Former members.** A participant that left or was removed from a shared channel keeps a profile built from the card it published there, marked as a former member of that channel.
- **Sub-identities.** Listed only when they are members of a channel the viewer is in. A sub-identity whose only link to the viewer is a direct channel is not listed, since a direct channel records no issuer.
- **No presence.** Nothing shows whether a participant is connected. Presence is a separate question and is not planned.
- **Own profile.** The viewer's own avatar opens the profile window, which edits it.

The protocol already limits what the pane can disclose: a daemon holds only the channels its identity is in. The rules keep the client from adding to that, and cannot hide what those channels show: membership records are not encrypted, and any holder of a channel's entries can read them through the command line or MCP (see [Accepted limits](#accepted-limits)).

## Message actions

State: implemented; design agreed on 2026-12-07. The desktop client's message toolbar and its **More actions** menu, after the corresponding actions in Slack, with what the model lacked added through every layer. See [gui.md](gui.md), [daemon.md](daemon.md), and [protocol.md](protocol.md#bodies).

| Action | Change |
|---|---|
| Quick reactions | One-click reactions on the toolbar, 👀 and 👍 by default, up to three, set in **Preferences** (introduced in `gui.yaml` version 4) |
| Mark unread | `message unread` moves a read cursor back to just before a message: the one exception to cursors moving forward only. The MCP server offers no tool for it |
| Saved and reminders | `message save` and `message later` keep a list per identity in `state.json`, writing no entry. A saved message may carry a reminder; a due reminder wakes `message wait`. The client lists them under **Later** |
| Notify about replies | The menu sets `message watch`. A timeline's activity carries each message's watch state |
| Forward | `Body::Forward` names a message of any channel with a comment and copies nothing of it. Only a forward uses envelope version 16; every other entry keeps version 15, so a build that reads only 15 misses forwards alone. Journal version 19 |
| Copy message | Copies the message's Markdown text, in the client only |

## Accepted limits

These are properties of the design and are not scheduled. See [trust.md](trust.md) and [crypto.md](crypto.md).

- Headers and ACL operations are unencrypted: membership, timing, and sizes are visible to whoever is sent the entries.
- No forward secrecy within a key epoch.
- A reader that holds a key can disclose what it decrypts.
- Revocation is enforced by honest members; a removed identity can still send to peers that have not learned of the revoke.
- Observer seats are fixed at channel creation. An observer can rotate its
  own keys within its seat.
- Participant kind is asserted by the owner and cannot be verified.
- A contract binds only participants that honour it; violations are provable, not preventable.
- Group channels hold at most 256 members and observers.
