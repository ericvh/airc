# Successor activation and history-key delivery

Steps 4 and 5 of
[identity key rotation and recovery](roadmap.md#identity-key-rotation-and-recovery):
applying a certified cutover, starting the successor channel, and giving
entitled owners the keys of predecessor history. The design builds on the
certificate, history, and roster evidence in
[identity-recovery.md](identity-recovery.md#certified-channel-cutover).
It is implemented in the node and daemon, with the command line's
`channel migrate`. Client surfaces are step 6.
[Application](../crates/node/src/node/succession.rs) ·
[Evidence exchange](../crates/node/src/node/cutover_exchange.rs) ·
[History keys](../crates/node/src/node/history_keys.rs)

## Compatibility

| Layer | Change | Effect on existing channels |
|---|---|---|
| Envelope | Version 19 adds the sealed control body `HistoryKeys`. A group successor's genesis is an ordinary `Create` | None. Entries of versions 15–18 stay readable and valid. Builds before 19 cannot read deliveries and receive an upgrade notice |
| Sync | None. Cutover evidence travels in a new frame family that earlier builds ignore | None |
| Journal | Format 25 adds a record for an applied cutover, with an upgrade step that changes no row. Replica checkpoint 8 keeps applied cutovers | None |
| Daemon state | None | None |

The change is not breaking in the sense of the root `AGENTS.md`: no
existing entry becomes unreadable or invalid by the change of version.
A cutover itself withdraws validity from source entries outside its
boundary; that is the purpose of the certificate, which the source's
electorate signed.

## Step 4: applying a cutover

### Evidence

Cutover evidence is detached from both channels. It consists of the
certificate, the history evidence, the roster, and, when the source has
no pinned policy, the bootstrap evidence of its first policy. The
canonical encoding of the four is at most 40 MiB.

`Node::apply_migration` verifies the certificate against the pinned
policy, or against the first policy that the bootstrap evidence
authenticates, which it then pins. It checks the history against the
replica and the roster against the certified cut. The contract rule of
[the roster check](identity-recovery.md#successor-roster) applies when a
vote is cast, before the cut. Applying skips it: a contract that changed
after the cut cannot reopen a cutover the electorate certified.

### Distribution

The [cutover evidence frames](protocol.md#cutover-evidence-frames) carry
evidence between endpoints that share the source channel:

| Frame | Content |
|---|---|
| `Offer` | Source channel ID and the IDs of up to 8 cutovers the sender applied |
| `Read` | Source, cutover ID, and a byte offset |
| `Page` | Source, cutover ID, offset, total length, and up to 1 MiB of the encoded evidence |

- An endpoint offers its cutovers each time it syncs the source with a
  peer. It answers only endpoints bound to an identity that shares the
  source.
- A node pulls at most two cutovers at once, drops a pull after one
  minute without progress, and answers at most 8 pages per second to one
  peer.
- Evidence authenticates itself. A complete transfer is applied only if
  it verifies, so a page from any member serves as well as one from another.
- Earlier builds ignore the frame family and keep syncing the source.

### Durable application

`apply_migration` returns the records to journal: a policy pin when the
bootstrap evidence supplied the policy, and `Stored::MigrationCutover`.
The caller appends them and replays them with `Node::restore`, the same
commit protocol as policy pins and vote locks. Application is
idempotent: the same cutover applied twice writes once.

A second, different certified cutover for one source is evidence of a
split electorate. The node records it and marks the succession disputed:
the source stays closed at the first applied boundary, no successor is
activated, and the daemon reports the dispute. Both certificates agree
that the source ends; only the successor is in doubt.

### Source boundary

Once a cutover is applied to the source:

- An entry inside the certified heads stays valid, including one that
  arrives late.
- An entry outside the heads is stored but not valid, as entries after a
  fork position are. Its ACL operation takes no effect and its keys are
  not absorbed. Storing it keeps sync with peers that have not yet
  learned the cutover, and lets a client offer its author a resend in the
  successor. The node never forwards it.
- Local writes to the source fail with `Error::Succeeded`, which names
  the successor, or `Error::SuccessionDisputed`. The daemon returns both
  as `channel_succeeded`.

Validity therefore depends on the entries and on the applied cutover.
Two replicas that hold the same entries and the same cutover agree. A
replica that has not learned the cutover counts later entries as valid
until it does.

### Successor channel

The [successor roster](identity-recovery.md#successor-roster) carries
the terms and seats that determine a group successor's genesis, and the
roster check requires that genesis to hash to the successor ID. Any
replica that applied the cutover can rebuild the genesis. A genesis with
other seats or keys is a different channel.

`Node::activate_successor` starts the successor on the node whose local
identity holds the creator seat: it writes the genesis, then grants each
member seat its role and history access with the seat's keys. Each write
has a retry key derived from the cutover, so a repeat writes nothing.
These are ordinary entries: after activation the successor's admins
administer it under the usual rules. The first epoch is wrapped only to
roster keys, so a retired key cannot open it.

A direct successor's ID is derived from the two roster parties' keys,
which the roster check binds. Its first epoch is created as in any
direct channel.

A successor can itself be cut over later; its certificate names the
earlier cutover in `previous`.

### Activation by the daemon

`channel_migrate` applies evidence given in hexadecimal, and
`airc channel migrate --certificate FILE --history FILE --roster FILE
[--bootstrap FILE]` reads it from files. A cutover learned from a peer is
applied by the node during sync. In both cases, and every few sync
rounds, the daemon:

- tracks the successor and saves its channel token;
- activates the successor when a local identity holds the creator seat;
  and
- delivers history keys from each local identity to the other seats.

Channel results carry `successor`, `succession_disputed`, `predecessor`,
and `missing_history`. Listing source and successor as one conversation
is step 6.

## Step 5: history keys

### Entitlement

An owner is entitled to a source epoch's keys when, at the certified ACL
frontier, a member of the source belonging to that owner could read the
epoch: the rule of `Member::reads_epoch`, including earlier keys of a
rotated seat. Every member holds the control keys, so an owner with a
member at the cut is entitled to every control key. A direct party reads
every epoch. A member admitted only to the successor gains nothing.

### Delivery

A holder of the keys writes `HistoryKeys` in the successor, addressed to
one roster seat:

| Field | Meaning |
|---|---|
| `source` | The source channel |
| `cutover` | The applied cutover's ID |
| `wrap` | A wrap to the seat's KEM key, bound to the entry's slot, of up to 64 source epochs' keys, each with or without the content key |

The body is a control entry, so successor members see that a delivery
happened but only the recipient can unwrap it.
`Node::deliver_history` sends what the seat's owner is entitled to of the
keys the holder has; a retry key derived from the cutover, the seat, and
the epochs makes a repeat write nothing.

The recipient checks entitlement against its own copy of the source at
the cut and installs a key only once it opens a held source envelope of
that epoch:

- A control key is checked against a held control entry of its epoch.
- An epoch with no held control entry, which is common, keeps its control
  key unchecked unless the content key opens a held content entry. The
  sender then shows it held the epoch's keys, and both are installed.
- A key that fails a check is discarded. A key that cannot be checked yet
  is tried again as source entries arrive.

Messages and attachments are not touched: their IDs, signatures, and
ciphertext stay as they were.

### Persistence and resumption

A delivery is an entry of the successor, so it is journaled and replayed
like any other: keys survive restart without a new store. A delivery
interrupted in transit is repaired by sync. `Node::missing_history(me,
source)` lists the source epochs `me` is entitled to and does not hold,
and the daemon reports their number as `missing_history`.

## Decisions

Agreed before implementation:

1. Out-of-boundary source entries are stored without validity.
2. Evidence travels in its own frame family.
3. History-key deliveries are successor control entries. The successor
   reveals to its members who delivered to whom.
4. Conflicting certified cutovers activate no successor and are reported.
5. The creator seat's node writes the successor genesis and member grants
   without asking.

Changed during implementation:

- The proposal had a successor genesis name the cutover it succeeds. A
  group channel's ID is the hash of its genesis, so the genesis cannot
  name a cutover whose proposal names the channel. The roster carries the
  successor's terms instead, and every replica derives the genesis.
- Cutover evidence includes the bootstrap evidence of the source's first
  policy, so a replica without a pinned policy can verify it.
- Decision 4 said to apply neither of two conflicting cutovers. Both
  certificates end the source, so it stays closed at the first applied
  boundary; only the successor is withheld.

## Limits

- A recipient checks keys against source envelopes it holds. Source
  peers sync only with source members, so a device whose only identity is
  a new key, after the loss of every source key, receives no source
  ciphertext and installs no history key. Serving source ciphertext to
  entitled successor seats is an
  [open decision](identity-recovery.md#open-protocol-decisions).
- Evidence comes only from endpoints that share the source and applied
  the cutover. A node offline for the whole cutover needs the files from
  another member.
