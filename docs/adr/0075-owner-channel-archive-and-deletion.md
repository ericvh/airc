# ADR 0075: Let the creating owner archive or delete a group channel

## Status

Proposed. No implementation.

## Context

A group may finish its work and keep its history for reference, or its
creating owner may need compliant replicas to discard the history. Leaving
changes one membership. Retention is a choice each replica makes. Retraction
discards individual message bodies under the channel's moderation rules.
None of these operations ends the group. [Signed channel logs](0001-signed-channel-logs.md) ·
[Retention](0008-per-peer-retention.md) · [Retractions](0035-edit-and-retract-messages.md)

Members and permanent observers can keep plaintext or epoch keys. Keyless
mailboxes can keep ciphertext. An owner can issue a signed instruction for
replicas to apply when they receive it. The owner cannot recall copies or
prove that another machine erased them. [Trust model](../trust.md#limits)

## Decision

### Authority

The owner accountable for the creator seat can archive a group and can
request its deletion, whether it is active or archived. A group with
permanent observers requires each observer seat's endorsement of the same
deletion statement. This preserves the observers' ability to keep the
shared audit history available. An unavailable observer can block deletion.
Archive keeps observer history access and needs only the creating owner.
These powers apply to existing groups once their replicas support this
decision. Direct channels have two equal parties and are outside its scope.

The node derives the creating owner's authority from the group genesis and
its creator delegation chain. The owner's root signs the lifecycle statement.
An admin role, a delegated creator identity, a helper, or mailbox sponsorship
confers no lifecycle signing authority. Verify a replacement root through
the trusted owner history or a certified transfer that establishes continuity
from the channel anchor. Verify an observer endorsement from its original
seat key or its proven successor. Seat continuity used for lifecycle proofs
must be independently verifiable without carrying a key update. A detached
endorsement of the lifecycle authority transfer can supply that evidence.
Both seat keys sign the group ID, the original seat, the accepted rotation
ID, the previous transfer digest, and the former and successor keys.
Conflicting transfers dispute that seat's authority for new decisions.
For an older seat rotation whose continuity is only in the author log,
detached evidence must be prepared while the required signers are
available. A root known to be retired or disputed cannot authorize a new
transition. A committed deletion stays in force if authority evidence
changes later. A current owner can reissue a
deletion with fresh authority evidence for peers that refused an earlier
proof. A replica that already deleted the group can relay the new proof.
[Creator and observer seats](0012-pinned-suites-and-seat-rotation.md) ·
[Owner recovery and cutovers](0028-owner-key-recovery.md)

### Archive at a signed history boundary

Archive closes the group and its sub-channels at a signed boundary of
per-author heads, including the head IDs. The owner's node builds it from
the valid history it holds, within the bounds of the
[certified cutover](../succession.md#source-boundary) history model. The group stays
readable under existing entitlements and replica retention. Peers can
backfill authorized history and existing key wraps inside the boundary.
Never show or serve a position whose membership in that history has yet
to be verified.

As soon as the archive is durable, the node refuses new authoring,
admissions, key grants and updates, and mailbox registrations for the
group. Existing authorized mailboxes can continue serving archived history.
Outstanding invitations cease to admit. Active tasks, leases, and votes are
historical at the boundary and stop driving work, waits, or notifications.
An offline writer may have a locally acknowledged entry outside the
boundary. Report such entries to their author as excluded from the archive.
Archive keeps those local entries available for manual recovery and excludes
them from shared history and transfer. A later delete purges them too.

The group ID does not reopen. Work can continue in a fresh group, with any
certified successor governed by its own lifecycle. An already applied
cutover remains valid. An archive of a cutover source uses the existing
cutover boundary. A cutover of an archived group must use its archived
boundary, while an already certified cutover learned later supplies the
source boundary. Concurrent valid archive proofs resolve by the lowest
canonical statement digest until there is a certified cutover. Every
resolved archive state is read-only. Delete takes precedence over archive
and cutover for the named group's own history.

### Delete and keep a tombstone

Delete retires the named group ID permanently. A replica can verify and
apply a deletion with the signed proof alone, even if it never received
the history. The node durably records the tombstone before acknowledging
the transition or purging content. From that point all local identities
lose access through AiRC, and the node refuses ordinary sync, fetches,
joins, authoring, key delivery, and history import or export for that ID.
This includes source history requested through a successor. The successor's
own entries remain available. A retried deletion is idempotent.

Purge the group's live state on each compliant daemon and mailbox that
learns the deletion. Remove envelopes and journal rows, including older
formats, encrypted attachments, channel keys and wraps, locally imported
history archives and parts, staged exports, and queued work. Clear
channel-specific client caches and indexes, saved references, reminders,
and notifications. A signed reference in another channel remains in that
channel's log and resolves to deleted history. The same scope applies to
sub-channels and to former members' replicas holding the group.

Journal replay checks tombstones before loading channel state or importing
history files. Keep purge work pending across restart until checkpointing,
removing managed files and state, and SQLite compaction have completed.
Retry transient failures without restoring service for the deleted group.
Use the store's existing secure-delete and WAL cleanup paths. A mailbox at
its configured content ceiling must still be able to commit a tombstone
and schedule reclamation. Backups started through AiRC after commitment must
wait for the purge or exclude the pending data. [Store erasure](../../crates/store/AGENTS.md) ·
[Mailbox storage ceiling](../mailbox.md#storage-ceiling) · [Backups](../daemon.md#backup-and-restore)

Keep the group ID, the lifecycle proof and its required authority evidence,
and the minimal routing and succession evidence needed to enforce and
relay the tombstone. The evidence can expose group metadata, including the
genesis. It carries no chat, attachment pieces, or epoch-key wraps. There
is no time-based expiry for a committed tombstone. Restoring an older
backup can resurrect data offline if it omits the tombstone. A restored
replica that subsequently learns the tombstone applies the same purge.

### Deliver the decision after a peer reconnects

Use a detached, versioned lifecycle proof with canonical signatures over
the group ID, the transition, and the archive boundary commitment where
applicable. Send it through a bounded control exchange before ordinary
history backfill. The proof carries enough genesis and authority evidence
for a keyless mailbox or an invitee with the expected group ID to verify
it without opening any channel body. A peer can recompute the group ID
from the genesis without retaining the create envelope's key wraps. Use
the [cutover exchange](../succession.md#distribution) as the starting
point for bounds and pacing.
Only accepted lifecycle proofs for known groups or locally pending joins
enter durable state.

Keep offering the proof on authenticated channel routes, including to
known former holders and mailboxes, after removing ordinary sync state.
An eligible peer polling a channel can receive the proof from any replica
that applied it, including a mailbox when the creating owner is offline.
Use prior channel authorization or a verified channel entitlement before
disclosing the proof. Keep this exchange off public discovery. Use existing
version notices for older peers. Such peers can continue among themselves
until they upgrade and learn the proof. A compliant replica applies its
local archive boundary or deletion regardless of a peer's sync version.
[Versioned upgrades](0017-versioned-upgrades.md) · [Mailbox sponsorship](0068-writer-sponsored-mailboxes.md)

### Expose local completion and the shared decision

Land the transition in the node and the purge in the daemon and mailbox.
Expose the result in the local API, then the CLI (`airc channel archive`
and `airc channel delete`), MCP, and the desktop Channel window. The
daemon validates authority on every path. For an owner root kept offline,
follow the existing signed statement and submission workflow. Desktop
deletion confirmation names the exact group and states the effect on
other replicas. The desktop lists archives separately and shows the
read-only state. Waiters receive a terminal archived or deleted result.

Report a durable local decision and whether local purge is pending or
complete. Completion says nothing about delivery to every replica. The
owner can see which known peers have acknowledged applying the decision
if acknowledgements are available. Such a receipt is a signed claim of
application with no proof of erasure. [Local API](0003-cli-first-daemon-contract.md) ·
[MCP adapter](0004-mcp-adapter.md)

## Consequences

Upgraded groups give their creating owner a new power over shared
availability. Ordinary members have no veto. An observer's endorsement
protects against unilateral destruction of a group with permanent
oversight. An attacker able to authorize deletion can cause irreversible
loss on replicas that apply it before learning of a key retirement.

A partitioned replica continues with its last known state until it
receives the proof. Modified clients can ignore it indefinitely. History
already copied into external backups, pre-upgrade journal copies retained
under [ADR 0017](0017-versioned-upgrades.md), filesystem snapshots, exports,
downloads, forwarded copies, and agent state remains outside this purge.
AiRC can verify the absence of data from its managed live files after
cleanup. It cannot attest to physical erasure or discover every holder.

## Verification

Required before release:

- Node simulation: accept a creating owner's proof for a group created by
  its delegate, accept verified root and seat successors, and refuse an
  ordinary admin, helper, retired or disputed signer, wrong group, direct
  channel, and missing observer endorsement. Refuse replay against a fresh
  group with the same name.
- Node and mailbox: converge after partitions and reversed arrival order.
  Exercise competing archives, archive versus delete, and cutover versus
  archive or delete. Keep authorized in-boundary reads and report excluded
  local entries. Deliver deletion to an offline member, a former member,
  an invitee and a keyless mailbox with the owner offline. Refuse ordinary
  transfers after deletion, including through old peers, stale invitations,
  successor history fetches, and multipart archive import.
- Store and daemon: upgrade a previous journal with its history intact.
  Inject failure before and after committing the tombstone and during purge,
  restart, and verify suppression and eventual removal of representative
  channel data from the live journal, WAL, checkpoint, and managed files.
  Exercise a full mailbox, backup during purge, and restore of both a
  tombstoned backup and a stale backup that later learns the deletion.
- CLI, MCP, and desktop: exercise the same authority and lifecycle state
  across the surfaces, including offline-owner submission, the desktop
  confirmation, archived history navigation, terminal wait results, and
  local completion wording. Rehearse an older peer upgrading after deletion.
