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

The opt-in `0x0002` suite already uses ML-DSA-65 and ML-KEM-768. The
[hybrid cryptography decision](adr/0031-hybrid-post-quantum-cryptography.md)
tracks peer key establishment and authentication independently of the
pinned application suite. Peer QUIC prefers hybrid exchange. Production
channel migration depends on certified succession.

| Work | Exit criteria |
|---|---|
| Upgrade peer connections first to TLS 1.3 `X25519MLKEM768` | Loopback verifies the group on both ends of direct and relay-only sessions and after reconnection. Compatibility mode reports the classical group with a ring peer. Required mode rejects it in both directions. Both endpoints reported hybrid exchange through a public relay. Independent-network and constrained-path checks remain open. |
| Upgrade peer authentication | Review mutual composite proofs that bind trusted peer keys to the current QUIC session. Required mode rejects missing proofs and fallback before protocol data or secrets are exchanged. |
| Validate X-Wing for channel epoch-key wraps | The private suite matches the CFRG -04 and CIRCL vectors. Channel and recipient binding, 256 wraps in one envelope, direct delivery, and group delivery through a keyless mailbox pass. Review the final specification and implementation before assigning the production ID. |
| Validate composite ML-DSA-65 and ECDSA P-384 for message and membership signatures | The private suite passes the RFC 10073 reference vector and independent verification. Altering either component fails verification. Review delegation and rotation proofs, equivalent ECDSA signatures, and sync and replay costs before release. |
| Release the new suite and migrate existing channels through certified succession | New channels can select the suite. Group and direct cutovers pass the identity recovery exit criteria, including original history, fresh epochs, and upgrade notices for older peers. |

### Identity key rotation and recovery

Detached owner history verification, journal persistence, and retirement
of peer bindings and fresh delegations are implemented. Paired daemons
can exchange signed histories on reconnect. Consensual group seat rotation
is already available. Detached cutover certificates verify against a pinned
electorate. The offline signer journals authenticated pins and one vote
lock per owner and source. Replicas check certified author-log prefixes,
causal dependencies, and the ACL frontier at the cut. Nodes authenticate
unanimous first-policy approvals from original group and direct anchors
and persist their approval locks. Replicas validate the successor roster
against the certified cut and owner histories. Nodes apply certified
cutovers, start successors, and deliver entitled history keys, as
[succession.md](succession.md) describes.
The [recovery design](identity-recovery.md) specifies which authority can
recover an owner, certify a cutover, and deliver history keys.
[Recovery decision](adr/0028-owner-key-recovery.md)

| Step | Work | Exit criteria |
|---|---|---|
| 1 | Verify a detached stable owner ID, signed key history, and recovery enrollment | Implemented and tested. Records bind the predecessor, replacement keys, and suite. Enrolled recovery retires a compromised key without its signature. Tests cover replay, rollback, competing successors, and recovery policy changes |
| 2 | Persist verified key history and notify contacts without a shared channel | Journal restart, peer binding retirement, interrupted transfer, proof delivery through a local relay without a shared channel, configured daemon pairing, and local rejection of fresh delegations signed by retired keys pass |
| 3 | Specify and implement channel migration policy and certificates for legacy groups, permanent seats, and recovered owners | Implemented and tested. An authenticated electorate certifies one successor, one history boundary, and one roster. Tests cover competing proposals, a retired signer, a partition, a missing quorum, permanent seats, raised roles, and recovered owners |
| 4 | Link group and direct predecessors and successors. Apply a certified cutoff and fresh epochs | Implemented for groups. Tests cover restart, a peer that learns the cutover while syncing, refused source writes, an out-of-boundary entry, a disputing second cutover, and a retired key outside the first successor epoch. Not yet tested: a direct successor, and a late entry inside the boundary. Peers converge after restart and delayed delivery. Accepted late history stays readable. Upgraded peers refuse new writes to the predecessor. Retired keys cannot open the first successor epoch |
| 5 | Restore entitled history keys from a trusted archive or an authorized peer | Implemented for authorized peers. A recovered owner receives and checks the keys and reads source history. A device holding no source ciphertext cannot check keys yet. Report missing epochs. A new successor member gains no predecessor access. Envelopes and attachment ciphertext, IDs, and signatures stay byte-for-byte intact |
| 6 | Expose enrollment, retirement, recovery, and migration through the daemon and CLI, then MCP and desktop | Clients show one conversation with a verified boundary and send only to the verified successor. Missing history, conflicts, and pending messages are visible |
| 7 | Validate suite migration and upgrades | Multiple peers migrate between supported suites and read retained history under the original suite. A peer left behind receives an upgrade notice. The proposed hybrid suite follows [ADR 0031](adr/0031-hybrid-post-quantum-cryptography.md) |

Store and wire changes follow the [upgrade policy](adr/0017-versioned-upgrades.md).

### Helper process isolation

The shared daemon supports connections bound to a single helper. Process
tests cover those connections through the stdio relay and `mcp --helper`.
A Docker rehearsal with shell-enabled workers verified the host access
restrictions and independent revocation on one daemon. Verify those
restrictions with native sandbox or restricted account configurations on
each supported host.
[Isolation design and exit tests](adr/0029-helper-process-isolation.md) · [Current sub-identities](adr/0014-channel-scoped-sub-identities.md)

### Journal growth

The changed-row checkpoint layout and reproducible benchmark are implemented.
The journal 19 baseline and journal 20 comparison cover one node writing
locally. [Layout, benchmark command, and measurements](adr/0015-incremental-checkpoints.md)

1. Measure the database, WAL, state value, and rows of a daemon and a
   mailbox after weeks of real use.
2. Measure checkpoint writes and startup replay with a longer interval.
   The current state value grows by about 270 uncompressed bytes per
   entry. The candidate interval is the larger of 256 records and one
   sixteenth of the held entries, so the state rewrite cost per record
   would be independent of history as the interval grows. The trade-off
   is a longer tail on disk and on startup.
3. If a variable interval is insufficient, evaluate per-channel index
   rows so checkpoints write only the indexes that changed.
4. Measure a post-quantum journal before deciding whether to store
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
