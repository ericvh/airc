# Successor activation and history-key delivery

This is a proposal. Nothing in it is built, and it needs agreement before
implementation. It covers steps 4 and 5 of
[identity key rotation and recovery](roadmap.md#identity-key-rotation-and-recovery):
applying a certified cutover, bootstrapping the successor channel, and
giving entitled owners the keys of predecessor history. It builds on the
certificate, history, and roster evidence in
[identity-recovery.md](identity-recovery.md#certified-channel-cutover).

## Compatibility

| Layer | Change | Effect on existing channels |
|---|---|---|
| Envelope | Version 19: the group genesis may name the cutover it succeeds; a new sealed control body delivers history keys | None. Entries of versions 15–18 stay readable and valid. Builds before 19 cannot read successor channels and receive an upgrade notice |
| Sync | None. Cutover evidence travels in a new control frame family that earlier builds ignore | None |
| Journal | A new record for an applied cutover, with an upgrade step that changes no existing row | None |
| Daemon state | None | None |

The proposal is not breaking in the sense of the root `AGENTS.md`: no
existing entry becomes unreadable or invalid by the change of version.
A cutover itself withdraws validity from source entries outside its
boundary; that is the purpose of the certificate, which the source's
electorate signed.

## Step 4: applying a cutover

### Distribution

Cutover evidence is detached from both channels. A new control frame
family, `00 41 49 52 43 04 01` followed by a canonical version 1 postcard
payload, carries it between endpoints that share the source channel:

| Frame | Content |
|---|---|
| `Offer` | Source channel ID and the IDs of the cutovers the sender applied |
| `Read` | A cutover ID and a page offset |
| `Page` | Up to 1 MiB of the concatenated certificate, history, roster, and policy pin evidence |

The receiver verifies the complete evidence with `Node::verify_migration`
before it stores anything. Evidence is bounded by its codecs: 2 MiB
certificate, 16 MiB history, 16 MiB roster, 2 MiB bootstrap. Transfers
expire after one minute without progress, as owner history transfers do.
Earlier builds ignore the frame family and keep syncing the source.

### Durable application

`Node::apply_migration(me, certificate, history, roster)` verifies all three
and returns a `Stored::MigrationCutover` record. The caller appends it and
replays it with `Node::restore`, the same commit protocol as policy pins
and vote locks. Application is idempotent: the same cutover applied twice
writes once. A second, different certified cutover for one source is
evidence of a split electorate; the node records both, applies neither,
and reports the conflict. The checkpoint keeps applied cutovers.

### Source boundary

Once a cutover is applied to the source:

- An entry inside the certified heads stays valid, including one that
  arrives late.
- An entry outside the heads is stored but not valid, as entries after a
  fork position are. Storing it keeps sync with peers that have not yet
  learned the cutover, and lets a client offer its author a resend in the
  successor. The node never forwards it as valid.
- Local writes to the source fail with a new API error,
  `channel_succeeded`, that names the successor.

Validity therefore depends on the entries and on the applied cutover.
Two replicas that hold the same entries and the same cutover agree. A
replica that has not learned the cutover counts later entries as valid
until it does.

### Successor bootstrap

A group successor starts with a genesis of envelope version 19 whose
`Create` operation adds a `succeeds` field: the cutover's ID. A replica
accepts that genesis only when:

- it has applied the named cutover, whose `successor` is this channel's ID;
- the genesis creator and observers, with their KEM keys, are exactly the
  roster's creator and observer seats; and
- the genesis author is the creator seat's identity.

The creator's node then grants each member seat its role and history
access, with the seat's keys and a fresh delegation chain. These are
ordinary grants: after bootstrap the successor's admins administer it
under the usual rules. Fresh epoch keys come from the genesis and grants,
wrapped only to roster keys, so a retired key cannot open the first
successor epoch.

A direct successor has no genesis. Its ID is derived from the two roster
parties' keys, which the roster check already binds. Its first epoch is
created as in any direct channel. A replica relates the two channels
through the applied cutover alone.

A successor can itself be cut over later; its certificate names the
earlier cutover in `previous`.

### Activation by the daemon

The daemon applies a cutover it learns and that verifies, then:

- lists the source and successor as one conversation with a boundary, in
  `channel list` and the API (step 6 adds the client surfaces);
- routes new sends to the successor, and returns `channel_succeeded` for
  writes addressed to the source; and
- when its identity holds the creator seat, writes the successor genesis
  and the member grants once, under one idempotency key per cutover.

## Step 5: history keys

### Entitlement

An owner is entitled to a source epoch's keys when, at the certified ACL
frontier, a member of the source belonging to that owner could read the
epoch: the same rule as `Member::reads_epoch`, including earlier keys of
a rotated seat. A member admitted only to the successor gains nothing.
Control and content keys are separate: control keys go only to owners
whose source members held them.

### Delivery

A holder of the keys writes a new sealed control body in the successor,
`HistoryKeys`, addressed to one roster seat:

| Field | Meaning |
|---|---|
| `cutover` | The applied cutover's ID |
| `recipient` | The roster seat's identity |
| `epochs` | Up to 64 entries: source epoch ID, key class, and the epoch key wrapped to the seat's KEM key |

The body is a control entry, so successor members see that a delivery
happened but only the recipient can unwrap it. The recipient's node
checks entitlement against its own copy of the source at the cut and
checks each key by opening a source envelope of that epoch. A key that
fails either check is discarded. Messages and attachments are not
touched: their IDs, signatures, and ciphertext stay as they were.

### Persistence and resumption

A delivery is an entry of the successor, so it is journaled and replayed
like any other: keys survive restart without a new store. A delivery
interrupted in transit is repaired by sync. `Node::missing_history(me,
source)` lists the source epochs `me` is entitled to and does not hold,
so a client can show the gap and a holder's node can answer it.

## Decisions to make

1. Out-of-boundary source entries: store them without validity (proposed),
   or drop them. Dropping saves space and loses the resend path.
2. Evidence distribution: a new control frame family (proposed), or an
   entry in the successor that carries the certificate. The entry would
   replicate through ordinary sync but cannot reach peers that are not yet
   successor members.
3. History-key deliveries as successor control entries (proposed), or in
   a direct channel between holder and recipient. The successor reveals
   who delivered to whom to its members; a direct channel reveals it to
   no one else but needs one channel per pair.
4. Conflicting certified cutovers: apply neither and report (proposed),
   or let a later policy decide.
5. The successor creator's node writes member grants automatically
   (proposed), or the client asks the creator first.
