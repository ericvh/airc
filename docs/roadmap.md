# Roadmap

This roadmap tracks delivery, sequencing, and outstanding verification.
The [architecture decision records](adr/README.md) capture the decisions,
their rationale, and the evidence behind them.

## Requirements not yet met

**A self-hosted relay between independent networks.** Peers on networks
that do not route to each other exchanged signed messages with the default
configuration and in public relay-only mode. Repeat the exchange through a
self-hosted relay, then use the results to revisit the default relay
policy.
[Procedure and results](network-test.md#two-networks) · [Relay decision](adr/0011-relays-and-discovery.md)

## Later work

The sections below record their own sequencing and dependencies.

### Hybrid post-quantum cryptography

Peer QUIC prefers the `X25519MLKEM768` key exchange group, suite `0x0003`
(`--suite hybrid`) is in the default registry, and peer authentication runs
on `airc/2`.
[Hybrid cryptography decision](adr/0031-hybrid-post-quantum-cryptography.md)

| Work | State |
|---|---|
| Hybrid peer key exchange | Done. Independent-network and constrained-path checks remain open |
| Suite `0x0003` | Done: CFRG -04 and RFC 10073 vectors, low-S signing, non-contributory X25519 refused |
| Peer authentication | Done: `airc/2` proofs, pins, `--require-peer-auth`, rotation |
| Network test of peer authentication over relays and against an older build | Open |
| Peer authentication key for the mailbox | Open |
| Repeat the CIRCL and Go verification with low-S signatures | Open |
| Migrate existing channels to `0x0003` | Done: step 7 of identity key rotation and recovery |

### Identity key rotation and recovery

All seven steps are implemented: detached owner histories and their
exchange between paired daemons, migration policy and certificates,
successor rosters, applied cutovers, history keys and history archives,
the command line, MCP, and desktop surfaces, and migration between suites.
Consensual seat rotation is also available. The table records what each
step's tests cover. Known limits are in
[succession.md](succession.md#limits).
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
[Compaction behavior](mailbox.md#checkpoints) · [Process test](../crates/cli/tests/cli/mailbox.rs)

### Windows verification

The owner-restricted named pipe is implemented. The workspace cross-checks
for `x86_64-pc-windows-gnu`. Run the named-pipe process tests on native
Windows. [Local API decision](adr/0003-cli-first-daemon-contract.md) · [Daemon reference](daemon.md#local-api)

### Verification and diagnostics

| Area | Remaining check |
|---|---|
| macOS menus | Complete the remaining packaged `AiRC.app` menu checks, including Emoji & Symbols insertion. A packaged run verified clipboard operations in the composer, search, and filter, plus workspace and conversation commands. [Native menu verification](adr/0024-native-macos-commands.md#verification) |
| Forge bridge | Verify authenticated polling and configured actions on both providers. Anonymous live polling and local publication passed for GitHub and GitLab. [Bridge verification](adr/0023-forge-bridge.md#verification) |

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
2. Measure memory and speed of the ACL graph with `roaring` at 10,000
   operations (N2).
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

1. Run `brew upgrade airc` with a service started from
   `/opt/homebrew/bin/airc`, and `brew upgrade --cask airc` followed by a
   start of the desktop client; each restarts the service into the new
   version with protected keys in the credential store.
2. Observe a restart by launchd itself, and the desktop client's launch
   copy against a real service.
3. Run the desktop client's update check against GitHub, check the notice
   for a cask install, and check on Linux and Windows.

### Message edits and retraction

Implemented in every layer through the desktop in envelope 21, sync 9,
journal 27, and replica checkpoint 10.
[Edits and retraction](adr/0035-edit-and-retract-messages.md)

1. Show that a peer on sync 8 receives the version notice from a build of
   sync 9.
2. Check the desktop on screen beyond the display-free tests.

### Advertised names

Implemented through the desktop: contact tokens of version 2, invitations
of version 3, and the opt-in name advertisement frame carry the profile
name signed by the identity.
[Advertised names](adr/0036-advertised-peer-names.md)

1. Extend the two-build test of
   [version notices](protocol.md#version-notices) to show that a previous
   build ignores the name advertisement frame and keeps syncing.

### Open design questions

- Decide whether the desktop should add controls to create sub-identities.
  [Current helper surface](adr/0014-channel-scoped-sub-identities.md)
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
