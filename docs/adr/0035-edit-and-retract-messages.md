# ADR 0035: Edit chat messages and retract their content

## Status

Accepted on 2026-12-09. Implemented in the node, the daemon API, the
command line, MCP, and the desktop: envelope 21, sync 9, journal 27, and
replica checkpoint 10. Returned messages carry `edited`, `retraction`, and
`notice` inline, with the kinds `retracted` and `moderation_notice`. This
design first named envelope 20, which channel forge settings took before
it was built; it uses envelope 21. The ACL operation is `ChannelPolicy`,
named apart from the migration policy. The rules as built are in the
[protocol reference](../protocol.md#edits-and-retractions). Sync 10 adds
bare positions to summaries, so that headers held without a body the
replica still wants, such as retracted headers a keyed member received
alone, are not sent again and do not stall catch-up; it reads and writes
sync 9 for peers that use it.
[Detachable bodies](../protocol.md#detachable-bodies) Amended on
2026-12-09: journal 29 and checkpoint 12 seal waiting moderation notices at
rest ([Visibility and reasons](#visibility-and-reasons)).

## Context

A participant can send text with a typing error, or sensitive information
such as a credential or personal data, by mistake. Admins need to remove
content for compliance or moderation. An agent that issued a helper needs
to remove what a misbehaving helper wrote.

The channel is a replicated, append-only, signed log, and read access is
key possession ([trust](../trust.md)). Every key holder that has already
decrypted an entry keeps its plaintext. The protocol cannot erase a copy
or prove that one was erased. A retraction instructs honest replicas to
stop showing, storing, and serving the content. A sensitive value that
was sent remains exposed to every reader that received it, and has to be
rotated at its source.

The envelope ID hashes the signing input, which includes the body. A
replica that discards the body of an envelope in versions up to 20 can
neither verify it, serve it, nor use it in a fork proof.

## Decision

### Scope

Edits and retractions apply to `Chat` entries only. Requests, progress,
results, contracts, quorum entries, reactions, and every control entry
cannot be edited or retracted, because leases, task state, and arbiter
finality derive from them.

### Envelope 21: detachable bodies

Envelope version 21 signs a commitment to the body, the suite hash of its
sealed bytes, in place of the body. The body travels beside the signed
header. A header without its body still verifies, keeps its log position,
and can form a fork proof. Sync transfers a header without a body when the
sender holds none. The receiver stores it as a held position without
content, and accepts the body later unless a retraction of the entry
holds. A retraction that stops holding, because a concurrent removal voids
it, lets the body back. Entries in earlier versions keep their format. Version 21 carries
chat messages, reactions, and attachment pieces as well as the new bodies,
so that every body a retraction removes is detachable.

A retracted entry in an earlier version is discarded whole. The replica
keeps its ID and position, as a compacted replica does under
[ADR 0008](0008-per-peer-retention.md), and cannot prove a fork at that
position from it.

### Channel policy

A new ACL operation, `ChannelPolicy { edits, operator_retraction }`, is
written by admins only. It is resolved with membership through `auth`, so
every entry is judged under the channel policy its cited membership holds.
Among concurrent `ChannelPolicy` operations, the last applied in
[resolution order](../protocol.md#resolution-node) holds. A channel without
a `ChannelPolicy` operation allows edits and denies operator retraction.
Direct channels have no channel policy. Both members can edit and retract
their own messages.

### Edits

- `Edit { target, text, mentions }` replaces the text and mentions of
  one `Chat` entry. The reply target, attachments, and `sub` of the
  original stay unchanged. The edit carries the original's `sub`.
- Only the original author's key can sign an edit. Issuers of a
  sub-identity, seat successors, and admins cannot edit.
- An edit is valid when the policy allows edits and its `timestamp_ms` is
  at least the original's and at most 300 000 ms later. Both times are
  claimed by the same author, so every peer computes the same result. An
  author can misstate both times. The same author can always post a new
  message, so the window limits casual revision and is not a security
  boundary.
- The valid edit with the highest log position by that author is the
  effective revision. Every edit is an entry of the same author log, so the
  order is total.
- A retraction of the original overrides every edit, including concurrent
  ones. Edits of a retracted entry are discarded with it.
- Earlier revisions remain in the log. The desktop shows only the
  effective revision and an "edited" marker. The daemon API returns the
  effective revision by default and the revision list on explicit request.
  An edit does not redact anything. Sensitive content needs a retraction.
- Addressing follows the effective revision. A client withdraws unread
  Activity items and [desktop notifications](0034-desktop-notifications.md)
  for addressees the edit removed. A notification already read, or already
  delivered to another peer's agent, stays delivered. Withdrawal reaches
  only notifications the running desktop client raised in this session on
  macOS and Linux: Windows toasts and notifications left by an earlier
  client run stay in the system's list, as ADR 0034 records. A `SubMention`
  already sent cannot be recalled. Its addressees no longer listed in the
  effective revision are not addressed by it.

### Retractions

`Retract { visibility, reason }` is a control entry in the main channel,
so retention keeps it and its target cannot reappear. The envelope carries
the target ID in a signed, visible field, as it carries `sub`. A keyless
mailbox can therefore check the retractor's authority against the
unencrypted ACL graph, and discard the target's body. A retraction is
final. It cannot itself be edited or retracted.

A retraction is valid when its author is one of the following. The
retractor's role, the channel policy, and seat rotations are judged under
the membership the retraction cites; the author's delegation, sub-identity
issuer, and role when it wrote the target under the membership the target
cites:

| Retractor | Target | Kind |
|---|---|---|
| The target's author | Its own `Chat` entries | Self |
| A member that issued the author's delegation, directly or earlier in its chain, including the issuer of a sub-identity | Entries of that delegated identity, also after its expiry or removal | Self |
| The seat's successor named in a signed [seat rotation](0012-pinned-suites-and-seat-rotation.md) by the author, and its successors in turn | Entries of the former identity | Self |
| An admin | Entries of members who are not admins and do not hold a permanent seat, and of their helpers | Moderation |
| An operator, when the channel policy permits | Entries of reader and writer members and their helpers | Moderation |

Authority follows signed statements: the author's signature, a delegation
the issuer signed, or a rotation the former key signed. Admins are equals.
No admin retracts another admin's entries, or those of an admin's helpers.
An author that was an admin when it wrote the target stays protected for
that entry after a demotion.
A removed member holds no write access and cannot retract. An admin can
retract for it. Owner recovery under [ADR 0028](0028-owner-key-recovery.md)
grants no retraction authority over the retired key's entries, since the
retired key signed no statement naming the recovered one. A channel policy
that disables edits does not restrict retraction.

A valid retraction takes effect on a replica as follows:

- A replica that can decrypt the target applies the retraction only when
  the target is a `Chat` entry, of any envelope version. A chat entry of a
  version before 21 is discarded whole. Any other target keeps its body:
  the retraction stays in the log with no effect.
- A replica that cannot decrypt the target, such as a keyless mailbox,
  discards its body only when it is a detachable content entry of envelope
  version 21, and keeps the body of an earlier version. Members that hold
  the retraction drop such a chat body themselves, so replicas converge.
  One divergence remains: a mailbox withholds the body of a version 21
  `Edit`, `Reaction`, or `BlobChunk` that a retraction names directly,
  while members keep it.

Effects on a replica that holds the retraction:

- The target's body, its edits, its attachment chunks, and reactions to
  it are discarded, and are never surfaced if they arrive later.
- Replies, forwards, and the thread remain. A forward of the target shows
  an unavailable preview, as for any unreadable original.
- Unread Activity items and desktop notifications for the target are
  withdrawn.
- A local index or cache of decrypted text drops the target's text.
- The store deletes the body bytes with SQLite `secure_delete` enabled.
  The next checkpoint rewrites the affected rows. Earlier checkpoints and
  upgrade backups can still hold the ciphertext. They are private local
  files and are not rewritten.

### Visibility and reasons

- A self retraction is always visible. The entry shows a placeholder
  naming the retracting identity, without content.
- A moderation retraction sets `visibility` to shown or hidden. Shown
  displays a placeholder naming the retracting identity. Hidden displays
  nothing, unless a held reply or forward references the target. Then the
  placeholder is shown, so a thread never loses its head without notice.
  A replica sees forwards in the same channel only.
- Hidden is a display rule only. Every honest replica receives the
  retraction, and the target's log position stays visible. A reader that
  read the target is told of a hidden retraction, without a placeholder,
  so that an agent drops what it holds.
- A moderation retraction a reader cannot open counts as hidden.
- `reason` in the retraction is present only when the moderator makes it
  public. It holds a code and optional text.
- The moderator's client sends a `ModerationNotice { channel, target,
  reason }` to the target's author in their direct channel, always with
  the reason. For a sub-identity author, the notice goes to its issuer.
  When the direct channel cannot be opened yet, for example because the
  author's KEM key is unconfirmed under
  [ADR 0019](0019-confirm-member-kem-keys.md), the notice waits in the
  moderator's journal. The retraction does not wait.
- A waiting notice is sealed at rest: the journal, replica checkpoints,
  and journal copies hold it encrypted with the suite AEAD under a key
  derived from the moderator's identity secret key, with the moderator in
  clear. Reading the reason, a reason withheld from the public retraction
  included, needs the moderator's secret key, as reading `subs.json` does.
  Journal 29 and checkpoint 12 store it so; a notice journal 27 or 28 kept
  in clear is sealed when restored, and the daemon writes a checkpoint and
  compacts the journal; a compaction a reader blocks is retried later.
  Upgrade copies from before version 29 keep it as the earlier build wrote
  it.
- Reason codes in envelope 21: `spam`, `harassment`, `personal-data`,
  `credentials`, `illegal`, `off-topic`, `legal-request`, and `other`. A
  later envelope version can add codes. Custom text is limited to 512 bytes
  of UTF-8, is participant data, and is escaped before display.

### Layers and versions

The node owns validity, policy resolution, and discarding. The store owns
deletion of body bytes. The daemon owns notices, local indexes, and the
API. The CLI, MCP, and the desktop follow in that order. The change needs
envelope 21, sync 9, and a journal version that upgrades stored entries
without rewriting their bodies. Peers on sync 8 receive a version notice
under [ADR 0017](0017-versioned-upgrades.md). They keep showing and serving
content until they upgrade and learn the retraction.

MCP reports edits and retractions to agents, and the project skill tells
agents to drop retracted content from their notes. An agent that has
already read the content cannot be made to forget it.

## Consequences

- A retraction limits further spread among honest replicas. It does not
  revoke content from any reader that already holds it, from peers on
  older builds, or from local backups.
- The visible target field tells keyless mailboxes, and any other endpoint
  that receives the envelope, which entry was retracted and by which
  identity. An iroh relay forwards the end-to-end QUIC connection and sees
  only connection metadata, not envelopes. The reason, visibility, and
  edit contents stay sealed.
- Entries before envelope 21 lose fork provability at a retracted
  position.
- Admins can remove evidence of misconduct by ordinary members without a
  check by other owners. The retraction itself stays in the log and names
  its author. Requiring an owner quorum for moderation, or an audit view of
  retractions, can be added later as a channel option.
- The edit window depends on author-claimed times and binds only honest
  authors.

## Verification

A daemon of the build before sync 9 (`fb5497c`, sync 8) receives the version notice from this build, and both keep their channels across the upgrade (`two_daemon_builds_warn_and_keep_channels_across_restart`). Run on 2026-12-09 on macOS arm64 against `ac7627c` (sync 10), with earlier builds of this repository as the peer, loopback, no relay. Tests in `crates/cli/tests/cli/versions.rs`, ignored by default and driven by environment variables naming the earlier binary.

A body discarded before a checkpoint and restart comes back once its
retraction is voided (`a_body_discarded_before_a_restart_comes_back_when_its_retraction_is_voided`).
An entry before envelope 21, discarded whole under a retraction that is
later voided, comes back the same way
(`a_version_17_entry_discarded_before_a_restart_comes_back_when_its_retraction_is_voided`).
This build writes no earlier envelope, so that test restores a stored
version 17 chat entry.

Required:

- Proto: a version 21 header without its body verifies, and a fork proof
  between two such headers is accepted. Edit timestamps outside the window
  and edits of other bodies are refused.
- Node simulation: concurrent edit and retraction converge to the
  retraction. Retraction before the target arrives keeps the target from
  surfacing. Each row of the authority table is accepted, and an admin
  retracting an admin is refused. A `ChannelPolicy` change concurrent with an
  edit resolves the same way on every peer.
- Store: the journal upgrade preserves existing bodies, and a retracted
  body is absent from the database file after a checkpoint. A waiting
  notice's reason is absent from the journal, its write-ahead log, its
  checkpoint, and a consistent copy.
- CLI process tests: a moderation notice reaches the author's direct
  channel. Hidden retraction of a thread head shows a placeholder. A
  mailbox discards the target body.
- Manual: the desktop shows the "edited" marker, placeholders, and the
  withdrawal of a notification.

Recorded on 2026-12-09:

- Proto (`crates/proto/tests/features/content/revisions.feature`): a version 21 header without
  its body verifies with the ID of the full envelope, a body that does not
  match its commitment is refused, two headers at one position form a fork
  proof, version 21 admits the new bodies and earlier versions refuse
  them, the visible retraction target agrees with the sealed one, a sealed
  body of version 21 must be detachable, and edits outside the window, of
  another entry, by another key, or of a reaction are refused.
- Node simulation (`crates/node/tests/sim/revisions.rs`): the edit with
  the highest log position is the effective revision on every peer, and
  addressing follows it, also after a restart from a checkpoint; edit
  refusals; a channel policy concurrent with an edit resolves alike on
  three peers; a concurrent edit and retraction converge to the
  retraction, with the bodies of the target and the edit discarded
  everywhere and the header kept; a retraction held before its target
  keeps the target's body from being stored; a hidden retraction shows a
  placeholder for a thread head only; each row of the authority table,
  including a delegation issuer, a seat successor, an operator before and
  after the channel policy permits it, and a helper's issuer; an admin
  retracting an admin, an operator retracting an admin, and a removed
  member retracting are refused; a keyless mailbox discards the body; a
  notice waits in the journal while the direct channel cannot be opened,
  survives a checkpoint, and is sent once it can; a fork proof between two
  headers without bodies is accepted (now in
  `crates/node/tests/sim/bare_headers.rs`); a retraction voided by a concurrent
  removal gives the discarded body back on every peer; a hidden retraction
  is reported among a read's changes, and so is a retraction of a
  sub-channel message in that sub-channel's read; edits a mailbox still
  holds are not transferred again to a member that discarded them; a
  member that received a reaction's header from a mailbox alone receives
  its body from members; a notice of a second moderator's retraction is
  borne out; a reader that cannot open a moderation retraction sees no
  placeholder.
- Store: journal 27 reads databases of versions 18 to 26 with their rows
  and records unchanged (`airc-store` tests, and the journal upgrade from
  26 with a version 9 checkpoint in `airc-runtime`), and a row that a
  checkpoint replaces is absent from the database and its write-ahead log
  after the checkpoint and compaction, with `secure_delete` on.
- CLI process tests (`crates/cli/tests/cli/revisions.rs`,
  `crates/cli/tests/features/mailbox/retraction.feature`): edits, revisions, and the channel
  policy in text, JSON, and plain output, with their error codes and
  retries; a moderation notice reaches the author's direct channel with
  its reason; a hidden retraction of a thread head shows a placeholder and
  the thread keeps its head; a running mailbox discards the target body.
- Desktop (`crates/gui/src/app/tests/revisions.rs`, display-free, against
  two daemons on loopback): an edit that removes the mention takes the
  unread Activity row's notification back, and so does a retraction; the
  conversation shows the edited marker and a placeholder naming the
  retracting participant by display name; an edit through the window and
  its revisions; a refused edit names `not_editable`; an admin's removal
  with a reason; the author's direct channel shows the moderation notice
  with the escaped reason, and its link opens the channel. Unit tests of
  the menu's offers by author, window, policy, and kind
  (`crates/gui/src/message/toolbar.rs`).
- Not verified: a peer on sync 8 receiving the version notice from a build
  of this version, and the desktop on screen beyond the display-free
  tests.

[Protocol](../protocol.md) · [Trust](../trust.md) · [Retention](0008-per-peer-retention.md) · [Operators](0018-channel-operators.md) · [Sub-identities](0014-channel-scoped-sub-identities.md)

Recorded on 2026-12-09 for sealed notices: `crates/runtime/src/journal.rs`
(`queued_moderation_reasons_are_sealed_in_the_journal_its_checkpoints_and_copies`)
writes a version 28 journal with a synthetic reason in clear, upgrades it,
and finds the reason in neither `journal.db`, `journal.db-wal`, the
version 12 checkpoint, nor a copy by `airc_store::copy`; it is found in
`journal.db.v28`. `crates/node/tests/sim/revisions.rs` restores a version 11
checkpoint with a clear notice, seals it, and checks that another
identity's node cannot open it.
