# ADR 0075: Let the creating owner archive or delete a group channel

## Status

Proposed. Protocol verifies detached statements and the authority evidence
in portable lifecycle proofs. A node checks received proofs for tracked
groups against known owner histories and permanent-seat evidence. It can
also preview and check archive boundaries and durably record receipts.
A selected receipt closes authoring, admission, key updates, mailbox
registration, and migration votes across replay. Deletion also refuses
unapplied cutovers and isolates the source from ordinary reads, transfers,
history import and export, and decoded keys. Checkpoint and journal replay
preserve this isolation and the proof authority evidence. Archives enforce
their selected branch and the applied cutover, preserve locally known
restrictions, and keep excluded entries available to their local authors.
New proofs also commit to the structural positions the preview retains.
Bounded peer exchange delivers proofs on authenticated group routes and
records them before archived backfill. Deleted replicas retain proof-only
access after journal purge. The journal removes retired replica history
and restarts reclamation when interrupted. The daemon sweeps imported
archives, manifests and parts, helper records, and channel-indexed
preferences. Running and stopped backups check this reclamation before
copying. Activity reads are scoped by channel. The daemon purges local
desktop countdowns and legacy mutes. Full and compact invitations give
proof-only access after closure. The local API previews archives,
prepares deletion statements, submits detached proofs, and reports the
selected decision and local purge. The CLI and MCP use those operations
for drafts and signed proof submission. The stopped-state CLI supports
creating-owner and permanent-observer approval of an exact draft,
standalone approval files, and proof assembly. Stream waits return the
selected archive or deletion, and the desktop lists archives separately
with read-only history. The Channel window previews, prepares, and exports
drafts, confirms the exact group before submitting a signed proof, and
shows the local decision and purge. The desktop drops cached originals and
rechecks visible forwards when a source disappears or its archive proof
changes. SSH clients check cached countdowns and mute imports on reconnect.
The [writer locks](../daemon.md#state-directory) protect cleanup of new
staging files outside the history directory. Older generic temporary
files outside that directory have no reliable owner marker. The
[daemon check](../daemon.md#backup-and-restore) lists them for manual review.
The clients list authenticated peer reports of proof receipt and separate
signed claims of applying an archive or deletion. Further
[release checks](#verification) are outstanding.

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
available.

Validate a proof against the replica's latest verified owner history and
seat transfers. Each approval signs the statement digest and the authority
head under which the signer acts. A replica refuses a proof from a signer
it knows has been retired, replaced, or disputed. Claimed signing times
do not establish order relative to retirement. Once a replica durably
accepts the proof, it keeps the lifecycle decision across a later authority
change and across replay. Applying the same proof again is idempotent.

If a rotation, recovery, or seat transfer reaches one replica before the
lifecycle proof, that replica can refuse a proof another replica already
applied. This applies to ordinary rotation as well as compromise recovery.
The current authorities can sign the same statement again under their
current heads, including all required observer endorsements for deletion.
This renews the proof for the same archive boundary or deletion. Holders
can store and relay renewed proofs even after purge. Replicas converge on
that decision when they receive a proof they can accept. Delayed proofs
can leave replicas in different states while a required signer is
unavailable.
[Creator and observer seats](0012-pinned-suites-and-seat-rotation.md) ·
[Owner recovery and cutovers](0028-owner-key-recovery.md)

### Archive at a signed history boundary

Archive closes the group and its sub-channels at a signed boundary of
per-author heads, including the head IDs. The owner's node builds it from
the valid history it holds, within the bounds of the
[certified cutover](../succession.md#source-boundary) history model. The
boundary comprises contiguous author prefixes that together include all
causal dependencies, including signed sub-channel announcement and control
predecessor references. A position the owner replica never fetched can
exclude later entries it holds, including entries by other authors that
depend on the gap. Previously held content can still establish
continuity through its retained structural records. A voided position is
included only where a valid entry needs its structural record as part of
an author prefix or dependency. The owner's approval commits to those
structural positions as well as the heads. A recipient uses signed structural
positions for ancestry and keeps their bodies and ACL authority out of the
archive. Local evidence of revocation or forks keeps restricting the archive.
[Retention](../mailbox.md#choose-how-much-a-replica-keeps)

Before signing, preview the exact boundary. Report known gaps and the
count and ranges of already-held valid entries the cut would exclude.
Attempt catch-up from eligible peers when gaps prevent a complete cut of
known history. Require explicit acceptance of a partial boundary if
catch-up cannot fill the gaps. Refuse a boundary without the genesis.
The signature binds the previewed boundary. A preview covers the owner's
replica and cannot account for entries that only other replicas know.

The group stays readable under existing entitlements and replica
retention. Peers can backfill authorized history and existing key wraps
inside the boundary. Never show or serve a position whose membership in
that history has yet to be verified.

As soon as the archive is durable, the node refuses new authoring,
admissions, key grants and updates, and mailbox registrations for the
group. Existing authorized mailboxes can continue serving archived history.
Outstanding invitations cease to admit. Active tasks, leases, and votes are
historical at the boundary and stop driving work, waits, or notifications.
An offline writer may have a locally acknowledged entry outside the
boundary. Report such entries to their author as excluded from the archive.
Archive keeps those local entries available for manual recovery and excludes
them from shared history and transfer. A later delete purges them too.

The group ID does not reopen. A fresh group can use the same name.
A certified successor is governed by its own lifecycle. Archives with
signed structural ranges take precedence over heads-only archives.
Within each format, the lowest canonical statement digest wins.
Every resolved archive state is read-only.

### Preserve verified succession

Archive and delete preserve cutovers that a replica has already verified
and applied. Stop proposing and voting for cutovers of a closed group.
After archive, a later-arriving cutover can be applied if the normal
validator can check its source history and roster using retained evidence
and authorized archive backfill. The archive's signed boundary stays in
force. Where both an archive and a cutover apply, source history must
satisfy both boundaries.

Once deletion commits, the replica refuses to apply a cutover that it has
yet to verify and journal. It cannot use source history waiting for purge
or restore source history for that verification. Report certified
succession as unavailable when the replica receives such an offer. A
device can join an activated successor independently with a valid
invitation or admission there. Local activation from an already applied,
undisputed cutover can continue through the successor's creator seat or a
prepared activation, using the retained cutover evidence.
The deletion governs access to the source, including access through the
successor. [Cutover application](../succession.md#durable-application) ·
[Successor activation](../succession.md#activation-without-the-creator-seat)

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
learns the deletion. Remove envelopes and journal rows of the group,
including older formats, encrypted attachments, the group's key wraps,
installed epoch keys, locally imported history archives and parts,
staged exports, and queued work. Clear channel-specific client caches and
indexes, saved references, reminders, and notifications. A signed
reference in another channel remains in that channel's log and resolves
to deleted history. The same scope applies to sub-channels and to former
members' replicas holding the group.

Legacy `HistoryKeys` deliveries are sealed, signed entries in the
successor's log. The successor retains those entries, including their
sealed payloads and wrapped source keys. Keyless mailboxes cannot inspect
the source inside a delivery. A compliant daemon discards installed or
queued decoded source keys, refuses to author a new delivery for the
deleted source, and never unwraps or installs keys from legacy deliveries
for that source after learning the tombstone. Removing wraps from the
successor's signed log would require a separate, compatible delivery
format. [History-key delivery](../succession.md#delivery) ·
[Envelope versions](../protocol.md#encoding)

Journal replay checks tombstones before loading channel state or importing
history files. Keep purge work pending across restart until checkpointing,
removing managed files and state, and SQLite compaction have completed.
Retry transient failures without restoring service for the deleted group.
Use the store's existing secure-delete and WAL cleanup paths. A mailbox at
its configured content ceiling must still be able to commit a tombstone
and schedule reclamation. [Store erasure](../../crates/store/AGENTS.md) ·
[Mailbox storage ceiling](../mailbox.md#storage-ceiling)

Route backup of a running state directory through the daemon. Serialize
snapshot capture of the journal, saved state, and history files with
lifecycle commitment and purge. For backup of a stopped daemon, acquire
the state directory lock and check the same durable purge state. If a
purge is pending at snapshot admission, refuse the backup with a retryable
error before creating the destination. A successful snapshot admitted
after purge contains the tombstone and none of the purged live state.
Snapshots admitted before deletion can contain the history.
[Backups](../daemon.md#backup-and-restore)

Keep the group ID, the lifecycle proof and its required authority evidence,
and the minimal routing and verified cutover evidence. Retained evidence
can expose group metadata, including the genesis. It carries no source
chat, attachment pieces, or epoch-key wraps. A committed tombstone never
expires. Restoring an older backup can resurrect data offline if it omits
the tombstone. A restored replica that subsequently learns the tombstone
applies the same purge.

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

Keep offering the proof on authenticated channel routes after removing
ordinary sync state. Retain tombstone-only authorization for member
identities and former holders whose entitlement the replica verified, and
for previously authorized mailbox endpoint and peer authentication keys.
A recognized member identity can reconnect from a new endpoint by proving
its current transport binding under normal peer authentication policy.
A peer can obtain the proof from any holder that can authenticate and
authorize it under these rules, including a mailbox when the creating
owner is offline. Those credentials grant access to the lifecycle proof
alone.

An invitee before admission presents the existing bearer secret only to
the issuing daemon over the invitation's authenticated route. The issuer
retains a verifier bound to the channel ID and the original expiry for
each invitation that was usable when it closed the group. Store the
verifier without the bearer secret and expire it with the invitation.
The verifier permits a lifecycle reply and cannot admit anyone. Other
replicas cannot validate those invitations. If the issuer is unavailable,
the join can remain pending until it returns or the invitation expires.
[Invitation protocol](../protocol.md#invitations)

Keep this exchange off public discovery. Use existing version notices for
older peers. Such peers can continue among themselves until they upgrade
and learn the proof. A compliant replica applies its local archive
boundary or deletion regardless of a peer's sync version.
[Versioned upgrades](0017-versioned-upgrades.md) · [Mailbox sponsorship](0068-writer-sponsored-mailboxes.md)

### Expose local completion and the shared decision

Land the transition in the node and the purge in the daemon and mailbox.
Expose the result in the local API, then the CLI (`airc channel archive`
and `airc channel delete`), MCP, and the desktop Channel window. The
daemon validates authority on every path. For an owner root kept offline,
follow the existing signed statement and submission workflow. Desktop
deletion confirmation names the exact group and states the effect on
other replicas. The desktop lists archives separately, presents the
archive preview, and shows the read-only state. Waiters receive a terminal
archived or deleted result.

Report a durable local decision and whether local purge is pending or
complete. Completion says nothing about delivery to every replica. The
owner can see which known peers have acknowledged applying the decision
if acknowledgements are available. Such a receipt is a signed claim of
application with no proof of erasure. [Local API](0003-cli-first-daemon-contract.md) ·
[MCP adapter](0004-mcp-adapter.md)

## First implementation milestone

A detached statement commits to a group, a transition, and the archive
boundary when present. The statement digest remains stable across new
approvals. Archive reuses the cutover history representation, with
ordered author heads and exact envelope IDs. Its signature covers the
statement digest, approver, authority head, and signer.

The protocol checks bounded canonical encoding, signatures, and the
exact statement and boundary commitments. A genesis observer approval
must come from the named seat key. Observer successors must use the
channel suite and claim a detached seat transfer. Replica verification
must still establish the head and the signer's authority from the
genesis and the latest trusted evidence. It must verify that the
archive includes the genesis and has contiguous, causally closed
history.
[Encoding](../protocol.md#channel-lifecycle-statements) ·
[Protocol scenarios](../../crates/proto/tests/features/lifecycle/statement.feature)

The focused feature passed 18 scenarios and 58 steps. The full
Protocol suite and strict Clippy also passed. Temporarily ignoring the
signed statement allowed the three mismatched approvals and failed
their refusal checks. Ignoring the body of the archive commitment or
accepting another signer as the genesis observer each failed its
specific refusal check.
[Mutation patches](../../crates/proto/tests/mutations)

## Detached seat transfers

Both endpoint keys sign a versioned group, original seat, accepted
rotation ID, preceding transfer commitment, and the former and successor
keys. The codec bounds incoming data before decoding. The first transfer
starts with the original seat key. A continuation must name the preceding
commitment and preserve the group, seat, and key continuity.

The generated test exercises all three production suites. It changes a
signed group, seat, rotation, or predecessor and renews only one signature
at a time. It also checks canonical decoding and rejects a bad predecessor
after both endpoints have signed. The replica authority check compares
these transfers with the accepted permanent-seat rotations.
[Transfer codec](../../crates/proto/src/lifecycle/transfer.rs) ·
[Transfer test](../../crates/proto/tests/lifecycle_transfers.rs)

The Protocol suite and strict Clippy passed. The generated test failed
with each signature check removed independently.
[Transfer mutations](../../crates/proto/tests/mutations)

## Authority on a replica that holds the genesis

A replica checks the exact group, statement commitment, creating-owner
signature, and one approval per original observer seat for deletion.
The ACL resolver records permanent-seat rotations with their signed
entry IDs. A former seat key can later hold and rotate an ordinary
membership while the original permanent seat retains its lineage.
An approval by an observer successor requires the detached transfers
for that lineage.

The verifier derives the owner from the authenticated genesis, including
when a delegate created the group. It resolves pinned history from that
owner's key. A scoped creator-seat transfer can move active authority
while the original owner key stays active globally. If the accepted
seat is on the trusted owner path, its latest active root and history
head authorize the approval. A newer owner root on a different path
from the accepted seat leaves authority disputed.

The scenarios exercise both orders of conflicting detached transfers,
duplicate observer endorsements, reuse of a former seat key as an
ordinary member, journal replay, and planned rotation and recovery.
The verifier checks authority against the supplied proof and held
history. [Durable receipts](#durable-receipts-and-scoped-authority)
preserve conflicts and the selected decision across replay.
[Node authority scenarios](../../crates/node/tests/features/sim/lifecycle/authority.feature)

All 29 authority scenarios and their 262 steps passed. The Node and
Protocol suites and strict Clippy passed. Omitting a required observer,
ignoring conflicting recovery, or using an ordinary rotation for the
permanent seat each failed its corresponding feature observation.
[Authority mutation patches](../../crates/node/tests/mutations)

### Archive boundary preview and held-history verification

A replica previews exact author heads, known log gaps, missing dependency
IDs, and the count and ranges of held valid entries outside the cut.
The creating owner approves the resulting statement. A partial preview
requires explicit acceptance before it yields the unsigned statement
committing to its heads and structural ranges. Verification distinguishes missing history from
a mismatch with held history. Retained structural records establish
continuity after the replica prunes ciphertext.

The node filters shared streams and transfers to the selected branch and
the cutover, and retains exclusions established by its held ACL and fork
evidence. A preferred pending proof permits bounded backfill without
widening shared history before selection. A known voided legacy envelope
with no detachable header cannot be served as a structural record.

The portable boundary carries signed structural ranges. A replica applies
them even when it lacks the revocation or fork evidence held by the signer.
A heads-only receipt remains readable and relies on local evidence for
structural positions. The [daemon preview](../daemon.md#channel-lifecycle-requests)
can request catch-up and requires confirmation of a partial cut.
The preview reports missing IDs directly referenced by
valid excluded entries. Catch-up also needs to follow structural records
that those entries depend on.
Thirteen archive scenarios passed, along with the Node and Protocol suites
and strict Clippy. Eight mutation patches triggered their corresponding
feature observations.
[Node archive boundary scenarios](../../crates/node/tests/features/sim/lifecycle/archive.feature) ·
[Node mutation patches](../../crates/node/tests/mutations)

### Portable proof verification

A recipient with the expected group ID can verify a versioned proof from
public genesis, authority paths and approvals. The creating owner's
genesis key may occur after enrollment on its verified owner history.
Detached seat paths require fresh successors across all permanent seats.
The proof carries the archive's exact committed history heads when the
statement archives the group.

All 24 portable proof scenarios and their 125 steps passed, including
Hybrid signatures. The Protocol and Node suites and strict Clippy passed.
Seven mutation patches triggered their corresponding scenario checks.
[Portable proof scenarios](../../crates/proto/tests/features/lifecycle/proof.feature) ·
[Encoding](../protocol.md#portable-channel-lifecycle-proofs) ·
[Proof mutation patches](../../crates/proto/tests/mutations)

### Authority at receipt of a portable proof

The node checks proofs for tracked groups, including groups whose genesis
has yet to arrive. An enrolled creating owner's supplied path must agree
with the recipient's pin and be selected by the owner-history resolver.
A newer verified recovery can supersede conflicting ordinary rotations.
Held retirements of signing keys apply to every required approval.

Detached seat transfers can establish authority before the rotation
envelope arrives. Each transfer must agree with held permanent rotations.
A fork that voids a held fresh rotation or carries a competing fresh
rotation disputes the terminal seat. A fork confined to ordinary content
leaves seat authority in place.

All 18 receipt scenarios, the Node and Protocol suites, and strict Clippy
passed. Six new mutation patches and two updated patches triggered the
corresponding scenario checks.
[Receipt authority scenarios](../../crates/node/tests/features/sim/lifecycle/receipt.feature)

### Durable receipts and scoped authority

The journal commits a checked receipt before the node installs it. A
receipt can carry new owner history or seat evidence even when another
approval refuses the decision. Retained authority applies to that group.
Conflicting endorsements from the same seat position remain available
after a restart. They dispute new approvals while the selected proof
keeps the authority verified at its original receipt.

An archive whose history is missing can wait for backfill. The node
keeps the preferred pending archive under the same format and digest
ordering, accepts renewed approvals for it, and checks current authority
at promotion. Contradictory held
history clears that pending boundary. Once the archive checks its held
history, it competes with other verified archives under the same ordering.
A deletion receipt takes precedence over both verified and pending archives.

Journal version 33 and checkpoint version 15 carry receipts and conflict
evidence. Earlier journals and checkpoints are readable. The shared
runtime writer records queued node events and the receipt in one append
transaction. It preserves the forced checkpoint for queued retention.

Receipts close authoring and filter shared reads and transfers.
[Local operations](#local-archive-preparation-and-proof-submission)
expose the decision and purge status.

Twelve durable receipt scenarios passed. SQLite replay and checkpoint
tests passed, including a version-32 journal with a version-14 checkpoint.
The Node, Protocol, Runtime and Store suites, the CLI runtime cases, and
strict Clippy passed. Five mutation patches triggered scenario failures.
[Durable receipt scenarios](../../crates/node/tests/features/sim/lifecycle/durable-receipt.feature) ·
[Runtime journal](../../crates/runtime/src/journal.rs)

### Peer delivery and durable backfill

An authenticated current or former holder can receive a proof on an
existing group route. A sponsored mailbox still proves its registered
transport key. Held routing evidence permits proof exchange after
retirement and replay. A deleted holder keeps sponsored mailbox routes
when another live registration for that endpoint does not take precedence.
The exchange serves the selected proof, and its digest includes renewed
approvals. Heads-only archives remain readable locally. The peer exchange
requires portable signed ranges before serving archived history.

The recipient appends the receipt before acknowledging it. A durable
pending archive can acknowledge the proof to request history while the
replica verifies the boundary. Backfill, explicit history import, and
restart can recheck a pending boundary. The sender waits for the exact
receipt acknowledgement before ordinary archived history transfers.

The Node scenarios exercise authentication, former holders, durable
backfill acknowledgement and checkpoint promotion. The Runtime journal
test reopens a keyless mailbox and verifies that it delivers the deletion
with the owner offline in the in-memory transport.

In the [former member scenario](../../crates/node/tests/features/sim/lifecycle/exchange.feature),
a reader saw a writer join and then lose membership. The writer was
offline during revocation and deletion. With the creating owner offline,
the reader purged history and restarted. The former writer restored a
checkpoint at a new endpoint with the same identity and could still
read the earlier message. Before the new endpoint sent its transport
binding, the reader queued a sync request without any lifecycle frames.
After synchronization the former writer selected the same deletion
proof and refused history access. The reader saw a receipt from the
new endpoint and then a signed deletion claim after the former writer
purged history. This check uses simulated transport and node checkpoints.
Run `cargo xtask scenario node former_endpoint` to repeat it.

On loopback, a writer went offline before revocation and deletion.
A second member learned of the revocation, applied the deletion and
completed local purge. With both peers stopped, the writer restarted
at its original endpoint and read its earlier message. The creating
owner stayed offline. After the second member restarted and reconnected,
the writer applied the same proof, reported local purge complete and
refused reads with `deleted_channel`. The second member listed both a
receipt and a signed deletion claim for the writer's endpoint.

After both daemons stopped, a backup taken before revocation reopened
at the same writer endpoint on signing hold. The earlier message was
readable offline. The second member restarted and delivered the same
proof again. After local purge the signing hold listed no channels.
After another offline restart the restored writer retained the proof,
reported purge complete and refused reads with `deleted_channel`.
Run `cargo test --locked -p airc-cli --test cli restarted_member_delivers_deletion_to_a_former_writer`.

In six [partition scenarios](../../crates/node/tests/features/sim/lifecycle/partition.feature),
a member and a keyless mailbox held different proofs when the owner
went offline. When two portable archives competed, both holders chose
the lower statement commitment. When an archive competed with deletion,
both chose deletion even after the deletion holder purged retired history
and restarted before reconnection. Both cases covered each direction of
delivery and checkpoint replay. In the fifth case a member kept its
heads-only archive and a pending portable archive across restart.
It read the additional message only after fetching the missing history
from the mailbox and verifying the new boundary.

In the sixth case the member restarted with only a pending archive.
The mailbox had purged the missing message and restarted with the
deletion proof. After reconnection the member selected deletion,
cleared the pending archive and refused access to the earlier message.
All three results survived another checkpoint restart.
These checks use in-memory transport and node checkpoints.
Run `cargo xtask scenario node lifecycle_partition` to repeat them.

The [sponsored mailbox process test](../../crates/cli/tests/cli/mailbox.rs)
passed on loopback with required peer authentication. The writer
registered the mailbox and went offline. After local purge the owner
reconnected to the mailbox at its configured storage ceiling and saw
a proof receipt without a signed deletion claim. The mailbox removed
the test message ciphertext from its database and WAL and retained the
tombstone with no purge pending. With the owner offline, the writer
could still read the message until the mailbox restarted. The writer
then selected the same deletion proof, completed local purge and refused
reads. The test leaves disk space available for journal writes.
Run `cargo test --locked -p airc-cli --test cli sponsored_mailbox_at_its_ceiling`
to repeat it.

[Lifecycle exchange scenarios](../../crates/node/tests/features/sim/lifecycle/exchange.feature) ·
[Runtime journal](../../crates/runtime/src/journal.rs)

### Proof-only invitations

The [offline issuer scenarios](../../crates/daemon/tests/features/local-requests/lifecycle.feature)
use three loopback daemons. While the issuer was offline, the invitee
exchanged messages in a separate group with a member holding the deletion
proof. Both full and compact invitations remained pending. The other holder
went offline. When the issuer returned, the invitee received the exact
signed deletion, refused reads and removed the group from its channel
list. An unrelated join stayed pending across deletion and restart.
A stopped backup refused a journal with the earlier join progress
restored. Restart reclaimed that record and allowed backup. The scenarios
use the original issuer route throughout. They do not present an
invitation to another holder.

Saved state format 9 replaces an issuer's usable full invitation with
channel- and expiry-bound verifiers after a selected archive or deletion.
The authenticated sender of a matching invitation can fetch the selected
proof in bounded pages. The proof route grants no membership, history
access, or archive backfill. An unadmitted invitee can record an archive
as awaiting history and keep asking its issuer for the current decision
until the invitation expires. A later deletion can supersede that
pending archive. Running and stopped backups refuse to copy bearer
secrets for groups with selected closures.

The loopback fixture verifies retrieval after issuer restart, checks
original expiry and remaining uses, and exercises an archive followed by
a deletion.

Compact invitations negotiate `airc/compact/2` for a detached proof
reply. Earlier peers negotiate `airc/compact/1` and receive its existing
refusal for a closed group. The issuer keeps unexpired verifiers with a
use left and removes their roles, history policies, and redeemed grant
records. The invitee journals the independently verified decision
without joining the group. Its pending archive and invitation survive an
ordinary restart so it can retrieve a later deletion. After a selected
closure the invitee's token is reclaimed, with a durable journal marker
until SQLite compacts the replacement. Both backup paths check pending
compact reclamation. A restore from a copied journal still invalidates
issued compact invitations under ADR 0069.

The [compact expiry scenario](../../crates/daemon/tests/features/local-requests/lifecycle.feature)
checked two unused invitations to the same group on loopback. After
deletion and restart the issuer kept both verifiers. When the first
invitation expired, the issuer removed its verifier from the journal.
The invitee reported `invitation_expired` and held no proof. The second
invitation retrieved the exact signed deletion and group reads failed.
Shortening the lifetime by five seconds failed the retention check.
Disabling removal of expired verifiers failed the cleanup check.

The `archive_invitation_expiry` scenario checked the invitee on loopback.
The issuer went offline after the invitee received a signed archive.
The invitee kept the retry token in its compact journal record until
expiry, then removed it and listed the join as expired. After restart
the invitee still awaited history for the same archive without membership.
Resuming the join returned `compact_refused`. When the issuer returned
and deleted the group, the second invitation retrieved the signed
deletion and the invitee refused reads. Retaining the expired token
or reporting `invitation_required` failed the scenario.

The daemon fixture checks an exhausted invitation, refusal of stopped
backup before reclamation, proof-only retrieval across both peers'
restarts, and bearer removal from the invitee's journal and WAL. The
transport fixture transfers a proof larger than the request stream
limit, checks refusal under version 1, and revokes a transfer while the
proof stream is in progress.
[Daemon invitation tests](../../crates/daemon/tests/invitation_lifecycle.rs) ·
[Compact transport tests](../../crates/net/src/iroh/compact/tests.rs)

### Live journal purge

Journal format 34 writes checkpoint version 16. Version 15 checkpoints
and earlier journals remain readable. A deletion marks journal reclamation
pending before the checkpoint replaces the retired replica and its rows
with the tombstone and proof-only routing and authority evidence. The
checkpoint transaction also disposes of the tail it subsumes. Successful
SQLite compaction truncates the old WAL before the driver clears the
pending marker. A blocked reader delays reclamation while the deletion
continues to close the group. Reopen resumes work from the marker or an
unpurged retired replica.

A purged holder can verify renewal under updated trusted owner history and
previously recorded seat continuity. A new detached seat move whose source
log has already been removed requires a holder with that evidence.

The Runtime fixture opens a version 15 checkpoint with a pending deletion,
restarts before checkpoint replacement and before compaction, and holds a
SQLite reader across the checkpoint. It verifies that the marker survives
the blocked compaction, the live database and WAL lose the retired chat
ciphertext and genesis key wrap, and an unrelated group stays readable.
The mailbox fixture serves a deletion after journal purge and restart.

[Runtime purge and mailbox tests](../../crates/runtime/src/journal.rs)

The [power loss scenarios](../../crates/runtime/tests/features/journal/recording/power-loss.feature)
approximate a power cut at the file level. A reader holds the database
as it was before the deletion, so the write-ahead log keeps four
commits: the receipt, the reclamation marker, the purge checkpoint and
page reclamation. A second log holds the marker's removal after
compaction. The scenarios copy the database and a cut log, with no
shared-memory index, and reopen each copy through `Journal::open`.
SQLite replays frames up to the last commit frame whose salt and
chained checksum match and ignores the rest. A checkpoint syncs the
database before it truncates the log. The copies therefore take the
log cut at every frame boundary, inside every frame header and page,
and inside the log header, and with each page zeroed while later frames
remain. They also take the database with a prefix of pages from the
compacted file under the full log, the compacted database under the
uncompacted log (a lost truncation), and the compacted database under
each cut of the second log. Each copy opens and keeps the unrelated
group. Each copy either reads the group's message and accepts the
same proof again, or holds the tombstone, refuses reads and reports
cleanup pending. Each copy that `Journal::inspect_closures` reports
as deleted holds the tombstone. A copy reporting cleanup complete
holds no 16-byte sequence of the deleted ciphertext or genesis key
wrap. Resumed cleanup removes them from every copy. Clearing the marker
before compaction, or never writing it, made copies report completion
with the ciphertext present. Dropping tail receipts on open, or
checkpoint receipts on restore, left copies open that inspection
reported deleted. The copies do not model reordered or corrupted
sectors that keep a valid checksum, stale frames left past a shorter
log, or devices that acknowledge a sync before the data is durable.
On macOS the store sets `fullfsync`, so a sync also flushes the drive
cache ([#142](https://github.com/hugoferreira/airc/pull/142)). Repeat with `cargo xtask scenario runtime-journal power_loss`.

### Managed files and snapshot admission

The daemon identifies each kept history file by the source in its encoded
contents. An interrupted sweep can remove a surviving part without a
manifest. The same pass removes unpublished import stages and
channel-indexed preferences, clears deleted group positions from the
signing marker, and retries helper key removal. Saved state format 8 scopes
Activity reads by identity and channel. The sweep keeps legacy read marks
whose entries or certified decisions survive in a live channel. Marks with
no surviving source are discarded. A stopped backup cannot attribute unscoped marks and
requires a daemon sweep first. Stopped backup admission reads deletion and purge
metadata under the process lock without restoring replica rows. Running
backup admission holds the daemon core through the snapshot. When the
journal records a deletion, a damaged archive or part blocks backup until
its source can be identified or the file is removed. The sweep continues
with the remaining files.

Desktop settings format 14 records local tombstones and removes local
countdowns, global legacy mute rules naming the group, and local records
of handled mutes. The sweep retries when another process holds the
settings writer lock. Desktop countdown lookups stop a watch when the
daemon reports deletion. Backups check the exact desktop settings bytes
they write. SSH countdowns and SSH mute import records retain their
target scope. Format 15 remembers remote tombstones by pinned identity to
prevent stale countdown saves and repeated offers to import deleted mutes.
A [loopback test](../../crates/gui/src/app/tests/daemon_window.rs)
uses a socket forwarding fixture and two daemons to check deletion while
disconnected. The pinned session removes the stale countdown and handled
mute, preserving the other identity's records and the shared legacy rules.

The [desktop forward test](../../crates/gui/src/app/tests/commands.rs)
keeps the destination open while archiving the source. It checks originals
on both sides of the cut, a late response, and deletion of the archive.
The destination retains its own comments. A second daemon reports
holding the selected proof after the deletion.

The backup fixture verifies refusal before creating the destination,
retry after a failed sweep, and retention of the tombstone and unrelated
history in a running snapshot. With only live imports remaining after
cleanup, the test truncates a live part whose manifest is absent. Stopped
backup reports the exact malformed path, leaves the damaged bytes intact
and creates no destination. After repair, a retry at the same destination
copies the live part byte for byte.

To model an interrupted sweep, the test
leaves the second part of each of two exports without either manifest.
The live group’s part sorts first. Stopped backup still refuses the
snapshot because the second file belongs to the deleted group. The test
then adds a truncated part that sorts before both files. On restart the
daemon preserves the truncated part, removes the intact deleted part and
refuses backup with retryable `history_purge_pending` before creating the
destination. Restoring the missing bytes identifies the truncated part as
another part of the deleted group. A retry removes it. The source and both
running and stopped backups retain the live part byte for byte.
Run `cargo test --locked -p airc-daemon --test backup running_and_stopped_snapshots_gate_deleted_history` to repeat it.
[Daemon backup tests](../../crates/daemon/tests/backup.rs)

### Local archive preparation and proof submission

The primary identity can preview the archive cut on its replica and
request a catch-up window before accepting a partial cut. The draft
carries the exact group and canonical archive boundary for signing. A
deletion draft identifies the exact group and returns its public genesis
even when the selected or pending proof is the only local evidence.

The local API accepts portable proofs in bounded pages. A successful
final response distinguishes the selected receipt, an archive awaiting
history, and a valid submission that lost selection. Repeating a final
part uses the durable receipt or a bounded record of recent completions.
Local status includes selected proof identity and the deletion purge
state across restart. CLI application requires the exact group token as
confirmation. The primary MCP connection requires group-administration
permission to submit proof pages. A process test archives through the CLI,
submits the deletion through MCP, and reads the durable state after
restart. The stopped-state CLI collects signatures and assembles proofs.
The [Channel window](../gui.md#archive-or-delete-a-group) exports drafts,
confirms the group and submits signed proofs. The daemon, CLI, MCP and desktop list endpoints that reported
holding the selected proof in the last minute. These reports expire
with the peer exchange cache. A pending archive can generate a report
before its history arrives.

After installing an archive with signed structural ranges, a holder can
send a [signed archive claim](../protocol.md#signed-archive-claims).
The recipient checks its exact selected archive. The simulator checks
receipt alone while history is pending, then a claim after backfill
and checkpoint restart. A claim expires one minute after issue.

After journal and managed-state reclamation, a daemon with a holder
identity can send a [signed deletion claim](../protocol.md#signed-deletion-claims).
The receiving daemon checks the exact selected deletion, signer, live
endpoint binding and freshness. Clients list these endpoints separately
from proof receipts. The simulator checks receipt before a claim, followed
by a former holder's claim and expiry. Keyless mailboxes and peers with
only an invitation cannot issue a holder claim. Neither report establishes
erasure.

[Local API](../daemon.md#channel-lifecycle-requests) ·
[Daemon lifecycle scenarios](../../crates/daemon/tests/features/local-requests/lifecycle.feature)

## Consequences

Upgraded groups give their creating owner a new power over shared
availability. Ordinary members have no veto. An observer's endorsement
protects against unilateral destruction of a group with permanent
oversight. An attacker able to authorize deletion can cause irreversible
loss on replicas that apply it before learning of a key retirement.

A partitioned replica continues with its last known state until it
receives the proof. Modified clients can ignore it indefinitely. History
already copied into external backups, pre-upgrade journal, saved-state,
and desktop settings copies retained under [ADR 0017](0017-versioned-upgrades.md),
filesystem snapshots, exports, downloads, forwarded copies, and agent state
remains outside this purge.
Legacy wrapped keys retained in successor envelopes are also outside the
purge. AiRC can verify removal of the data in scope from its managed live
files after cleanup. It cannot attest to physical erasure or discover
every holder.

## Verification

The [node closing scenarios](../../crates/node/tests/features/sim/lifecycle/closing.feature)
exercise open writes while an archive awaits history, refusal after
receipt replay, normal cutover validation after archive, and independent
successor activation after deletion. The daemon's migration authority
test opens both a journal tail and a checkpoint for a stopped authority
and refuses to sign a cutover of a deleted group in each case.
The [deletion scenario](../../crates/node/tests/features/sim/lifecycle/deletion-isolation.feature)
exercises local reads, file imports and exports, and a previously queued
fetch reply. The journal test reopens a tombstone in a checkpoint and in
a tail, including a tail following a checkpoint of the live group.
The [archive enforcement scenarios](../../crates/node/tests/features/sim/lifecycle/archive-enforcement.feature)
exercise authorized in-bound sync, excluded edits and attachments, both
orders of boundary size, held revocations, and a competing fork branch.
Recovery verifies the original attachment bytes after checkpoint replay.
The scenarios also verify both receipt orders for legacy and portable
proofs and keep bodies out of the archive when a structural role grant
is their only authority. The protocol scenario checks that stripping
signed ranges invalidates the proof.

The Protocol, Node, Runtime, Daemon, and Mailbox suites and strict Clippy
passed. Two further mutations failed the checks for portable proof
precedence and structural role authority.

In the [Node key delivery scenarios](../../crates/node/tests/features/sim/recovery/history.feature),
a recovered device held an encrypted source message without its key.
The observer sent the key in the successor. The recovered owner and
the observer approved deletion. In one case the device recorded deletion
before the delivery arrived. In the other it received the delivery and
read the source message before recording deletion.

In both cases deletion closed source access immediately. Reads, fetches,
history archive exports, new key deliveries and missing epoch queries
returned `DeletedChannel`. Raw envelope export returned `None`. Removing
the shared deletion check made the query return `UnknownChannel`.

The simulator applied incremental checkpoint changes to saved rows across
purge. Only successor entries remained and the result matched a full
checkpoint. Omitting retired row removal failed both scenarios. After
restart the device held the same set of valid successor entry IDs as
before purge. It retained the deletion proof, still refused source access
and read the exact signed delivery in the successor. Its source, cutover
and recipient matched. The simulation cannot establish erasure
of decoded keys or count key unwrap operations. Repeat with
`cargo xtask scenario node deleted_source_delivery` and
`cargo xtask scenario node held_source_delivery`.

The [multipart import scenarios](../../crates/node/tests/features/sim/recovery/history.feature)
start with a recovered device that imported the manifest and the first
part. The journal contained each signed envelope from that part.
Without deletion the device resumed the import after journal replay
and read the message. After deletion the device retained the same
proof through replay. Attempts to import the manifest,
the first part and every remaining part returned `DeletedChannel` both
before and after journal replay. Skipping the manifest check or checking
deletion only for the first part failed the refusal step. These Node
scenarios use in-memory records and cannot verify managed file removal.
Repeat with `cargo xtask scenario node resume_history_archive` and
`cargo xtask scenario node deleted_source_archive`.

The node scenarios cover archive cuts and succession as follows. The
[archive scenarios](../../crates/node/tests/features/sim/lifecycle/archive.feature)
report never-fetched positions as gaps, exclude another author's reply to an
excluded entry, and verify a boundary after retention prunes a body. A
[closing scenario](../../crates/node/tests/features/sim/lifecycle/closing.feature)
leaves writes open while a recipient awaits history. In the
[archive enforcement scenarios](../../crates/node/tests/features/sim/lifecycle/archive-enforcement.feature)
late sends and edits stay outside the archive, and a writer that pruned a body
selects the archive without awaiting history. Its first history request for
the body prompts the owner to offer the proof. A second request returns the
body. The selection survives checkpoint restart. Requiring a signed entry at
every archive position fails this scenario and the boundary check after
pruning. Repeat with `cargo xtask scenario node archive_pruned_body`.

A reader that missed an entry inside a later cutover selects the archive. It
then refuses the cutover with "migration history has a missing log position",
also after reconnecting and synchronizing. The owner applies the same
cutover and keeps the archive. Skipping source history validation on a closed
group fails this scenario. Repeat with
`cargo xtask scenario node unverifiable_late_cutover`.

A deletion refuses a cutover that has yet to apply and keeps one already
applied. After deletion a second member follows the successor, writes in it,
and both members read the message. Source history delivery stays refused,
also after checkpoint restart. Closing a successor whose source is deleted
fails this scenario and the four other deletion scenarios. Repeat with
`cargo xtask scenario node successor_admission_after_deletion`.

A recovered device that recorded deletion before a legacy `HistoryKeys`
delivery arrived holds the signed delivery after journal replay before purge.
It still refuses source access. Repeat with
`cargo xtask scenario node deleted_source_journal_replay`. After a complete
replay, removing the suppression of key installation for a tombstone in the
journal tail makes no difference the node API shows, because the replayed
deletion discards the opened source history. A replay that stops before the
tombstone does show it, as follows.

The [journal replay scenarios](../../crates/node/tests/features/sim/lifecycle/deletion-isolation.feature)
replay a tail holding a group's genesis, one message and a later
deletion receipt. Replay reads the tail for deletions before the first
record, and ingests the group's envelopes without the local identities'
keys. After a complete replay the retired replica holds no keyring or
opened bodies, whatever earlier records installed, so the node API shows
no difference there. A replay stopped by a malformed record before the
receipt selected no proof and left the message unreadable. Ingesting
with the local keys let the owner read the message and failed the
scenario. Production callers drop a node whose replay failed; the check
stands in for the decoded keys held between the source records and the
tombstone, which the simulation cannot inspect. A tombstone earlier in
the tail refuses later envelopes of the group before ingest, and one in
the checkpoint retires the group before the tail. Repeat with
`cargo xtask scenario node deleted_group_journal_replay`.

The [CLI and MCP process test](../../crates/cli/tests/mcp/group_administration.rs)
runs archive and deletion through real commands. The creating owner
assembles an archive while a member is offline. On loopback the member
retrieves the missing message and selects the same proof. The owner's
CLI and MCP status show the member's signed archive claim separately
from receipt. The claim disappears on owner restart.

The test collects deletion approvals from the owner and
an independent offline observer, resumes an MCP upload from the CLI,
and checks the decision after a daemon restart.
The [local socket feature](../../crates/daemon/tests/features/local-requests/lifecycle.feature)
checks that a signed closure wakes pending group reads, including a
bound helper and a sub-channel outside the archive boundary.
The headless desktop test uses a real daemon and verifies that an open
sub-channel outside the cut falls back to the retained archive history
and that the selected group closes on deletion. A second desktop test
exports both draft formats, loads signed proofs, refuses another group
or daemon identity, and confirms closure and local purge in the Channel
window. A [two-daemon desktop test](../../crates/gui/src/app/tests/commands.rs)
expands the signed archive claims after refresh and checks the member's
endpoint. When a deletion supersedes the archive, the daemon stops
listing the archive claim without a restart.

The [restore scenario](../../crates/daemon/tests/features/local-requests/lifecycle.feature)
starts two loopback daemons from separate backups. The owner's stopped
backup taken after purge retains the deletion and refuses reads. The
member's running backup taken before deletion still supplies a message
and a desktop countdown offline. After reconnecting to the restored owner,
the member selects the same proof, refuses reads, completes local purge
and removes the countdown. While the desktop settings lock blocks cleanup,
the owner observes the member's proof receipt alone. After cleanup the
owner also observes a signed deletion claim. Reads remain closed after another restart.
Run `cargo xtask scenario daemon-lifecycle restore_deletion` to repeat it.
The [backup fixture](../../crates/daemon/tests/backup.rs) also checks that a
generic temporary file containing old desktop settings stays outside
both running and stopped snapshots.

The [CLI backup test](../../crates/cli/tests/cli/runtime.rs) starts
backup and deletion in separate processes against one running daemon.
The test holds the desktop settings lock throughout the race. Both
orders occurred on loopback. A backup admitted first restored the open
group. When deletion committed first, backup returned a retryable
`history_purge_pending` error. Running and stopped backups both refused
to create the destination while cleanup was pending.

After the writer released the lock and the daemon restarted, the retry
succeeded. The test checks the journal tombstone, saved messages and
desktop countdowns before opening the copy. The restored daemon reports
the same deletion proof, refuses reads of the deleted group and retains
unrelated history. Repeat with
`cargo test --locked -p airc-cli --test cli backup_racing_deletion`.
The scheduler determines which command reaches the daemon first.

The [CLI interruption tests](../../crates/cli/tests/cli/runtime.rs) stop a
loopback daemon without normal shutdown at three journal boundaries.
After an exit before the receipt append, the group reopened with its
messages and accepted the same deletion proof on retry. After an exit
immediately following the append or the purge checkpoint, the stopped
journal reported the tombstone and pending cleanup. Backup refused to
create its destination. On restart the daemon refused reads while a
desktop settings writer blocked cleanup. Recovery used the committed
proof without resubmission.

When the daemon reported cleanup complete, no 16-byte fragment of the
sampled chat ciphertext remained in the live database or WAL. Saved
messages and desktop countdowns for the deleted group were gone. The
exact proof and unrelated history survived another restart. Repeat with
`cargo test --locked -p airc-cli --test cli deletion_interrupted`.
These process exits do not simulate power loss during a SQLite write.

The [mixed-version process test](../../crates/cli/tests/cli/versions.rs)
passed on loopback with the daemon from `87bd1637` as the member and
then as the owner. That build supports deletion and proof receipts.
In both pairings the member received the exact deletion, reported
local purge complete and refused reads. The owner listed only a receipt.
Each peer reopened the proof offline on the current build. After
reconnection the owner listed a fresh receipt and a signed application
claim for the same member endpoint. This check does not cover a daemon
that predates lifecycle proofs.

To repeat, set `AIRC_TEST_BEFORE_CLAIMS` to the absolute path of the
`airc` executable built from `87bd1637` in a separate Cargo target
directory. From the current Git checkout, run
`cargo test --locked -p airc-cli --test cli deletion_across_claim_versions -- --ignored`.

With current loopback daemons, the owner deleted a group while a member
was offline. The member restarted with the owner still offline and read
its earlier message. After reconnection the member applied the exact
proof and reported local purge complete. The owner saw both a receipt
and a signed deletion claim for the member's endpoint. Reads failed
with `deleted_channel` even after another offline restart. Repeat with
`cargo test --locked -p airc-cli --test cli offline_member_learns_deletion_after_restart`.

The [offline member upgrade test](../../crates/cli/tests/cli/versions.rs)
passed on macOS loopback with the published 0.3.0 CLI and a 0.4.0
development build based on `8d9f44f7`. Both peers started on 0.3.0.
The owner upgraded and deleted the group while the member was offline.
After upgrading, the member retained its identity, endpoint, journal
upgrade copy and earlier message. On reconnection it applied the exact
proof, completed local purge and returned a receipt and signed deletion
claim. Reads still failed with `deleted_channel` after an offline restart.

To repeat, set `AIRC_TEST_BEFORE_LIFECYCLE` to the absolute path of the
0.3.0 executable and run
`cargo test --locked -p airc-cli --test cli offline_member_learns_deletion_after_lifecycle_upgrade -- --ignored`.

On 2026-12-22 the same test passed on macOS loopback with packaged
executables only: the published 0.3.0 universal CLI and the published
0.5.1 aarch64 CLI, each checked against the release's `SHA256SUMS.txt`.
The test ran from the `v0.5.1` tag with `CARGO_BIN_EXE_airc` set to the
packaged 0.5.1 executable. Since local API version 2 the current client
refuses a 0.3.0 daemon, so each party now sends its commands with the
client of the build that started its daemon. Before that change the test
failed at the first command with `api_version`.

The [node authority scenarios](../../crates/node/tests/features/sim/lifecycle/authority.feature)
refuse a helper of the creating owner that approves as the creating
owner. After the creator deletes a group and creates a fresh group with
the same name, the deletion proof checked for the fresh group is refused
as naming another group, and the deleted group keeps its selected proof.
The [receipt scenarios](../../crates/node/tests/features/sim/lifecycle/receipt.feature)
refuse a group proof checked against a direct channel, and the direct
channel has no lifecycle status. In the
[durable receipt scenarios](../../crates/node/tests/features/sim/lifecycle/durable-receipt.feature)
the owner rotates or recovers after the deletion receipt is committed.
After checkpoint replay the replica still selects the original proof.
A fresh check of that proof refuses the retired signer, and retrying
its receipt prepares no record. An observer seat transfer cannot be
delivered after the proof: a replica that has recorded the deletion does
not learn the rotation by synchronization, so that case is not
exercised. Four mutation patches failed these checks. They accept an
approval signed by another key, ignore the proof's group, report
lifecycle status for a direct channel, and recheck an already selected
proof. The signer mutation also fails the existing delegate and
rotation scenarios. Repeat with `cargo xtask scenario node lifecycle_authority`,
`lifecycle_receipt` and `durable_lifecycle_receipt`.

Verify these cases before release.

- In the node simulation, accept a creating owner's proof for a group
  created by its delegate and accept verified root and seat successors.
  Refuse an ordinary admin, helper, retired or disputed signer, wrong group, direct
  channel, and missing observer endorsement. Refuse replay against a fresh
  group with the same name. Deliver ordinary rotation, recovery, and
  observer replacement before and after the lifecycle proof. Check that
  accepted decisions persist and that a renewed proof brings other
  replicas to the same decision without changing the archive boundary.
- Deliver proofs to an offline member, a recognized former holder at a
  new endpoint, and a keyless mailbox with the creating owner offline.
  Return a proof to an invitee through the issuer, and exercise expiry,
  issuer unavailability, and refusal by other holders. Refuse ordinary
  transfers after deletion, including older peers, stale invitations,
  successor history fetches, and multipart archive import.
- Upgrade a previous journal with its history intact.
  Inject failure before and after committing the tombstone and during purge,
  restart, and verify suppression and eventual removal of representative
  channel data from the live journal, WAL, checkpoint, and managed files.
  Exercise a full mailbox.
- In CLI, MCP, and desktop, exercise the same authority and lifecycle state
  across the surfaces, including offline-owner submission, the desktop
  confirmation, archived history navigation, terminal wait results, and
  local completion wording. Rehearse an older peer upgrading after deletion.
