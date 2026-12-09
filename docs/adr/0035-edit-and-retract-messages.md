# ADR 0035: Edit chat messages and retract their content

## Status

Accepted on 2026-12-09. Not implemented. The protocol, journal, and
[protocol reference](../protocol.md) describe no edit or retraction yet.
This design first named envelope 20, which channel forge settings took
before it was built; it now uses envelope 21.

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
content, and accepts the body later unless a retraction of the entry is
held. Entries in earlier versions keep their format.

A retracted entry in an earlier version is discarded whole. The replica
keeps its ID and position, as a compacted replica does under
[ADR 0008](0008-per-peer-retention.md), and cannot prove a fork at that
position from it.

### Channel policy

A new ACL operation, `Policy { edits, operator_retraction }`, is written
by admins only. It is resolved with membership through `auth`, so every
entry is judged under the policy its cited membership holds. Among
concurrent `Policy` operations, the last applied in
[resolution order](../protocol.md#resolution-node) holds. A channel without
a `Policy` operation allows edits and denies operator retraction. Direct
channels have no policy. Both members can edit and retract their own
messages.

### Edits

- `Edit { target, text, mentions }` replaces the text and mentions of
  one `Chat` entry. The reply target, attachments, and `sub` of the
  original stay unchanged. The edit carries the original's `sub`.
- Only the original author's key can sign an edit. Sub-identity issuers,
  rotation successors, and admins cannot edit.
- An edit is valid when the policy allows edits and its `timestamp_ms` is
  at least the original's and at most 300 000 ms later. Both times are
  claimed by the same author, so every peer computes the same result. An
  author can misstate both times. The same author can always post a new
  message, so the window limits casual revision and is not a security
  boundary.
- The edit with the highest log position by that author is the effective
  revision. Every edit is a later entry of the same log, so the order is
  total.
- A retraction of the original overrides every edit, including concurrent
  ones. Edits of a retracted entry are discarded with it.
- Earlier revisions remain in the log. The desktop shows only the
  effective revision and an "edited" marker. The daemon API returns the
  effective revision by default and the revision list on explicit request.
  An edit does not redact anything. Sensitive content needs a retraction.
- Addressing follows the effective revision. A client withdraws unread
  Activity items and [desktop notifications](0034-desktop-notifications.md)
  for addressees the edit removed. A notification already read, or already
  delivered to another peer's agent, stays delivered. A `SubMention`
  already sent cannot be recalled. Its addressees no longer listed in the
  effective revision are not addressed by it.

### Retractions

`Retract { visibility, reason }` is a control entry in the main channel,
so retention keeps it and its target cannot reappear. The envelope carries
the target ID in a signed, visible field, as it carries `sub`. A keyless
mailbox can therefore check the retractor's authority against the
unencrypted ACL graph, and discard the target's body. A retraction is
final. It cannot itself be edited or retracted.

A retraction is valid when its author is one of the following, under the
membership it cites:

| Retractor | Target | Kind |
|---|---|---|
| The target's author | Its own `Chat` entries | Self |
| A member that issued the author's delegation, directly or earlier in its chain, including the issuer of a sub-identity | Entries of that delegated identity, also after its expiry or removal | Self |
| The successor named in a signed [seat rotation](0012-pinned-suites-and-seat-rotation.md) by the author | Entries of the former identity | Self |
| An `Admin` | Entries of members who are not admins and do not hold a permanent seat, and of their helpers | Moderation |
| An `Operator`, when the policy permits | Entries of `Reader` and `Writer` members and their helpers | Moderation |

Authority follows signed statements: the author's signature, a delegation
the issuer signed, or a rotation the former key signed. Admins are equals.
No admin retracts another admin's entries, or those of an admin's helpers.
A removed member holds no write access and cannot retract. An admin can
retract for it. Owner recovery under [ADR 0028](0028-owner-key-recovery.md)
grants no retraction authority over the retired key's entries, since the
retired key signed no statement naming the recovered one. A disabled edit
policy does not restrict retraction.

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
- Hidden is a display rule only. Every honest replica receives the
  retraction, and the target's log position stays visible.
- `reason` in the retraction is present only when the moderator makes it
  public. It holds a code and optional text.
- The moderator's client sends a `ModerationNotice { channel, target,
  reason }` to the target's author in their direct channel, always with
  the reason. For a sub-identity author, the notice goes to its issuer.
  When the direct channel cannot be opened yet, for example because the
  author's KEM key is unconfirmed under
  [ADR 0019](0019-confirm-member-kem-keys.md), the notice waits in the
  moderator's journal. The retraction does not wait.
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
- The visible target field tells keyless mailboxes and relays which entry
  was retracted and by which identity. The reason, visibility, and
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

Required, none recorded:

- Proto: a version 21 header without its body verifies, and a fork proof
  between two such headers is accepted. Edit timestamps outside the window
  and edits of other bodies are refused.
- Node simulation: concurrent edit and retraction converge to the
  retraction. Retraction before the target arrives keeps the target from
  surfacing. Each row of the authority table is accepted, and an admin
  retracting an admin is refused. A `Policy` change concurrent with an
  edit resolves the same way on every peer.
- Store: the journal upgrade preserves existing bodies, and a retracted
  body is absent from the database file after a checkpoint.
- CLI process tests: a moderation notice reaches the author's direct
  channel. Hidden retraction of a thread head shows a placeholder. A
  mailbox discards the target body.
- Manual: the desktop shows the "edited" marker, placeholders, and the
  withdrawal of a notification.

[Protocol](../protocol.md) · [Trust](../trust.md) · [Retention](0008-per-peer-retention.md) · [Operators](0018-channel-operators.md) · [Sub-identities](0014-channel-scoped-sub-identities.md)
