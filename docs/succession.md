# Successor activation and history-key delivery

Steps 4 and 5 of
[identity key rotation and recovery](roadmap.md#identity-key-rotation-and-recovery):
applying a certified cutover, starting the successor channel, and giving
entitled owners the keys of predecessor history. The design builds on the
certificate, history, and roster evidence in
[identity-recovery.md](identity-recovery.md#certified-channel-cutover).
It is implemented in the node and daemon, with the command line's
`channel migrate` and `channel history`. Client surfaces are in
[Commands and client surfaces](identity-recovery.md#commands-and-client-surfaces).
[Application](../crates/node/src/node/succession.rs) ·
[Evidence exchange](../crates/node/src/node/cutover_exchange.rs) ·
[History keys](../crates/node/src/node/history_keys.rs) ·
[History archive](../crates/node/src/node/history_archive.rs)

## Compatibility

| Layer | Change | Effect on existing channels |
|---|---|---|
| Envelope | Version 19 adds the sealed control body `HistoryKeys`. A group successor's genesis is an ordinary `Create` | None. Entries of versions 15–18 stay readable and valid. Builds before 19 cannot read deliveries and receive an upgrade notice |
| Sync | None. Cutover evidence travels in a new frame family that earlier builds ignore. A node that applied a cutover also serves the source to entitled successor seats, with the existing messages. A node without the successor suite reports it from the evidence, with no new frame | None |
| Journal | Format 25 adds a record for an applied cutover, with an upgrade step that changes no row. Replica checkpoint 8 keeps applied cutovers. Imported archives add no record: their envelopes are ordinary envelope records. Format 30 adds the records of [abandoned proposals and unlocks](identity-recovery.md#split-votes), and checkpoint 13 keeps them; journals 17 to 29 and checkpoints up to 12 stay readable | None |
| Daemon state | `history/` keeps imported history archives: single files of format version 1, and the manifests (archive format version 2) and parts (part format version 1) of [multi-part archives](#multi-part-archives). Earlier builds ignore the directory, and refuse a manifest as an archive of another version | None |
| Detached files | A [successor activation](#activation-without-the-creator-seat), format version 1, carries a group successor's genesis and grants as ordinary signed entries | None |

The change is not breaking in the sense of the root `AGENTS.md`: no
existing entry becomes unreadable or invalid by the change of version.
A cutover itself withdraws validity from source entries outside its
boundary; that is the purpose of the certificate, which the source's
electorate signed.

## Step 4: applying a cutover

### Evidence

Cutover evidence is detached from both channels. It consists of the
certificate, the history evidence, the roster, and the bootstrap
evidence of the source's first policy when the applying replica holds
it. The canonical encoding of the four is at most 40 MiB.

A replica that pins a policy from bootstrap evidence keeps the bootstrap
with the pin, in the journal and the checkpoint. The cutover record it
writes carries that bootstrap, whether or not the caller supplied one,
and the evidence it serves to peers carries it too, so a replica without
a pin can authenticate the electorate. A cutover applied before the
bootstrap was kept is served with the kept bootstrap of its source.

`Node::apply_migration` verifies the certificate against the pinned
policy, or against the first policy that the bootstrap evidence
authenticates, which it then pins. A bootstrap supplied for a source with
a pin must name the pinned policy and verify; otherwise application is
refused. It checks the history against the replica and the roster
against the certified cut. A proposal for a successor this replica
started by an applied cutover must name that cutover in `previous`. The
contract rule of [the roster check](identity-recovery.md#successor-roster)
applies when a vote is cast, before the cut. Applying skips it: a contract
that changed after the cut cannot reopen a cutover the electorate
certified.

Applying accepts other changes made after the votes, so that every
replica reaches the cutover the electorate certified, whatever it learned
first:

- An owner that rotated or recovered its key after approving, voting, or
  being seated keeps those: an approval signer, a voting authority, and a
  seat's keys may be any key the owner's trusted active history held.
  Proposing, approving, and voting use the owner's active keys only.
- An author that forked its log at or below its certified head does not
  stop the cutover when the branch the replica holds is the certified
  one: the head ID and the chain of predecessor links from it match. A
  vote refuses such a log.

Building or decoding the largest evidence validates every key it names
and signs nothing (`cargo test --release -p airc-proto --test migration
benchmark_largest_migration_evidence -- --ignored --nocapture`; Apple M1
Pro, release profile; before is master `b4dbe4c`):

| Evidence | Bytes | Build, before / after | Decode, before / after |
|---|---|---|---|
| Classic history, 4,096 heads | 286,630 | 17 / 17 ms | 17 / 17 ms |
| Hybrid history, 4,096 heads | 8,552,358 | 270–603 / 2.8–3.7 ms | 269–404 / 3.6–4.0 ms |
| Classic roster, 4,096 seats | 434,244 | 177–231 / 179–180 ms | 177–186 / 178–179 ms |
| Hybrid roster, 2,048 seats | 10,909,764 | 275–464 / 8.4–8.5 ms | 276–368 / 10–11 ms |

A hybrid seat is about 5.3 KB, so `MAX_MIGRATION_ROSTER_BYTES` holds about
3,100 hybrid seats. The hybrid figures fell when key validation stopped
expanding the ML-DSA key ([costs](crypto.md#hybrid-suite)). Most of a
classic roster's cost is the X25519 multiplication that checks each KEM key
contributes; it was left as it is. Checking the cut against the replica
reads its log index and verifies no signature; it was not measured at
4,096 heads.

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
  source, or to a successor seat it
  [serves the source to](#source-ciphertext-for-successor-seats).
- A node pulls at most two cutovers at once, drops a pull after one
  minute without progress, and answers at most 8 pages per second to one
  peer.
- Evidence authenticates itself. A complete transfer is applied only if
  it verifies, so a page from any member serves as well as one from another.
- Earlier builds ignore the frame family and keep syncing the source.

### Successor suite missing

A node whose build lacks the successor's suite cannot decode the roster or
open the successor. It still verifies the certificate and the boundary,
which use the source suite, and records an
[unsupported successor](protocol.md#unsupported-successor-suites) that the
daemon reports in `status` as a `suite_notices` entry. It applies nothing:
the source stays open on that node until an update adds the suite, and
nodes that applied the cutover store its later source entries outside the
boundary. After the update, the next offer of the cutover is applied, and
the node joins the successor when one of its identities holds a seat.

### Durable application

`apply_migration` returns the records to journal: a policy pin with its
bootstrap (`Stored::MigrationBootstrapPin`) when the bootstrap evidence
supplied the policy or the pin kept none, and `Stored::MigrationCutover`.
The caller appends them and replays them with `Node::restore`, the same
commit protocol as policy pins and vote locks. Application is
idempotent: the same cutover applied twice writes once.

A second, different certified cutover for one source is evidence of a
split electorate. The node records it and marks the succession disputed:
the source stays closed at the first applied boundary, no successor is
activated, and the daemon reports the dispute. Both certificates agree
that the source ends; only the successor is in doubt.

Two valid certificates mean that more voting authorities than the policy's
fault bound signed two proposals: a restored or copied lock store, or a
compromised voting key. No node resolves the dispute by itself. The
operator procedure:

1. Stop proposing and voting for the source. `airc migration status
   CHANNEL` on each daemon shows the applied migration and
   `succession_disputed`.
2. Identify the voters whose positions appear in both certificates; they
   broke the one-vote rule. Treat their voting keys as compromised and
   recover their owners ([Owner key history](identity-recovery.md#owner-key-history)).
3. The source stays closed on every node that holds both certificates. Its
   history up to the first applied boundary stays readable.
4. Continue in a new channel created by the remaining owners, without
   certified continuity, and carry the history keys over with
   [history archives](#history-archive). A node that applied only one of
   the two certificates follows that successor until it learns the other.

Resolution by a later certificate is future work recorded in
[ADR 0028](adr/0028-owner-key-recovery.md#consequences); it is not
implemented.

### Source boundary

Once a cutover is applied to the source:

- An entry inside the certified heads stays valid, including one that
  arrives late. A replica holds every position inside the heads when it
  applies the cutover, so a late entry is one whose ciphertext retention
  discarded and a peer sends again after retention is lifted.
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

### Activation without the creator seat

A group successor's ID is the hash of the genesis its roster determines,
and that genesis names the creator seat, whose identity alone signs it
(`Create`, with the first epoch). Until that identity writes the genesis
and the member grants, nobody else can: after the cutover the source is
closed and the successor has not started. The creator seat's node can
write both once the migration is certified, before the cutover applies:

- `Node::prepare_successor_activation(me, certificate, roster)` verifies
  the certificate against the source's pinned policy, so that an
  uncertified or abandoned proposal starts nothing, checks that the roster
  matches the certified proposal and that `me` holds its creator seat,
  writes the genesis and one grant per member seat with the retry keys
  `activate_successor` uses for that migration, and returns them as a
  successor activation. The entries are ordinary local writes, journaled
  as any other. Once the cutover applies, `activate_successor` finds them
  by their retry keys and writes nothing more, so the creator seat never
  signs a second entry at a used position.
- `Node::import_successor_activation(bytes)` stores the entries on a node
  that applied an undisputed cutover naming that successor and migration,
  and joins the successor. The file must hold exactly the roster's
  genesis, signed by the creator seat, and one grant per member seat, by
  the creator seat, with that seat's identity, KEM key, role, and history
  access and no delegation chain; any other entry, such as a further grant,
  refuses the whole file. Sync then passes the successor to the other
  seats.

| Field | Content |
|---|---|
| `successor` | The group successor's ID |
| `migration` | The ID of the cutover whose roster determines it |
| `envelopes` | The genesis and the member grants, signed by the creator seat |

The format is detached, behind version byte 1, canonically encoded, and at
most 4 MiB, so that it travels in one local API request: about 800 member
grants of the hybrid suite, or about 10,000 of the classic one. A larger
roster needs the creator seat online. The daemon's operations are
`migration_activation` and `migration_activate`, and the command line's
`airc migration prepare-activation --certificate FILE --roster FILE --to
FILE` and `airc migration activate FILE`.

The successor ID stays derived from the roster and no format of a channel
changes. The activation does not help when the creator seat prepared none
before it became unavailable: a creator seat whose key was retired after
the votes, or whose node is lost, leaves the successor unstarted. Prepare
the activation as soon as the certificate exists, on the creator seat's
daemon, and hand the file to the other seats. From then on the successor
exists on the creator seat's node with its genesis and grants, and that
node tracks it once it applies the cutover. A certified cutover that no
node can apply, because its history does not verify there or a second
certificate disputes it, leaves that successor unused on the creator
seat's node; other nodes refuse its activation, since no undisputed
applied cutover names it.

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
and `missing_history`. Clients show source and successor as one
conversation: see [Conversation continuity](identity-recovery.md#conversation-continuity).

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
among those with a held entry the missing key would open, and the daemon
reports their number as `missing_history`. An epoch with no such entry,
such as one opened by a membership change after which nobody wrote, has
nothing to read on this replica; it counts once an entry arrives. A key is
checked only against entries held with their ciphertext: an entry whose
content retention discarded checks nothing.

After [source deletion](adr/0075-owner-channel-archive-and-deletion.md#delete-and-keep-a-tombstone),
`Node::missing_history` and `Node::deliver_history` return `DeletedChannel`.
The daemon omits the missing epoch count. The successor retains signed
deliveries, including ones that arrive after deletion. The recipient
skips key recovery for the deleted source.

### Source ciphertext for successor seats

A recipient checks delivered keys against source envelopes it holds. A
device whose only identity is a new key, after the loss of every source
key, holds none, and source peers sync the source only with its members.
A node that applied an undisputed cutover therefore also serves the source
to an endpoint bound to an identity that holds a seat of the successor
roster, when the seat's owner is
[entitled](#entitlement) to the source's history at the cut:

- It answers the endpoint's summaries of the source with the entries inside
  the boundary: every entry other than a content entry, and the content
  entries of the epochs the owner may read. Read access stays key
  possession: the endpoint receives ciphertext, and keys only as a
  delivery or from an archive.
- It offers the endpoint its cutovers and answers its reads of their
  evidence.
- Entries outside the boundary are passed to no one, member or seat.
- A disputed succession serves no seat.

The device tracks the source by its token, as `airc channel join`
does. A group replica starts awaiting its genesis; a direct replica that no
local identity is a party to starts with the first key operation it is
served, which names both parties, whose keys derive the channel. Once the
device holds the source up to the boundary, it applies the cutover it is
offered, provided it holds the source's migration policy pin or the
evidence carries the bootstrap. It then starts or joins the successor and
checks delivered keys as any recipient does.

The sync messages and their version are unchanged: a server decides from
its applied cutover which entries an endpoint is sent. A server of an
earlier build serves no seat.

### History archive

A history archive is the trusted local alternative to keys from a peer: an
entitled owner carries a copy of the epoch keys it holds to its new
identity. `Node::history_export(me, source, recipient)` writes one;
`Node::history_import(bytes)` reads one. The daemon's operations are
`history_export` and `history_import`, and the command line's
`airc channel history export CHANNEL --to FILE [--recipient CONTACT]` and
`airc channel history import --from FILE`.

#### Format

A detached format behind version byte 1, canonically encoded:

| Field | Content |
|---|---|
| `source` | The source channel ID |
| `recipient` | The KEM public key the keys are sealed to, of any built-in suite |
| `encapsulation` | A fresh KEM encapsulation to `recipient` |
| `keys` | AEAD ciphertext of the canonical list of `(epoch, keys)` pairs, strictly ascending by epoch, each with or without the content key |
| `envelopes` | Signed source envelopes, as replicas and mailboxes hold them |

The key that seals `keys` is derived from the KEM shared secret under the
context `airc history archive v1` and used once, with a zero nonce. The
associated data binds the version, the source, and the recipient. No key
appears in plaintext. The envelopes are ciphertext and the plaintext ACL
operations a mailbox stores: an archive reveals to its holder what a
mailbox of the source sees.

The exporter includes every ACL operation inside any cutover boundary,
which together admit the epochs, and for each epoch and chain whose key it
exports the smallest sealed entry it holds with its ciphertext. Without a
recipient the daemon seals to the successor seat of the exporting identity's
owner under the source's applied cutover.

#### Multi-part archives

An archive whose envelopes do not fit 4 MiB, or any archive exported with
a part size, is a manifest and ordered parts. The manifest is archive format
version 2, so a single file keeps version 1 and stays readable:

| Field | Content |
|---|---|
| `source` | The source channel ID |
| `boundary` | The ID of the cutover of the source the exporter applied, if any |
| `recipient` | The KEM public key the keys are sealed to |
| `encapsulation` | A fresh KEM encapsulation to `recipient` |
| `keys` | AEAD ciphertext of the canonical list of `(epoch, keys)` pairs, as in version 1 |
| `total` | The byte length of all parts together |
| `parts` | The ordered commitments of the parts: the source-suite hash of each part's bytes under the domain `airc/history-archive-part/v1` |

The key that seals `keys` is derived under `airc history archive v2`. The
associated data binds the version, the source, the boundary, the
recipient, the total, and every commitment in order, so that opening the
keys authenticates the whole manifest to the recipient. A part is its own
detached format behind version byte 1: the source, its index, and signed
source envelopes, at most 4 MiB. Each part is checked on its own: it must
decode, carry envelopes of the source signed by their authors, and hash to
the commitment at its index.

`Node::history_export` writes a single file when it fits and a manifest
with parts of at most 4 MiB otherwise; `Node::history_export_in` takes a
part size from 1,024 bytes to 4 MiB and always writes parts. An envelope
larger than the part size takes a part of its own. `Node::history_import`
reads a single file or a manifest: for a manifest it opens the keys and
keeps them in memory with the manifest. `Node::history_import_part` checks
a part against every manifest imported, stores its envelopes as a single
file's are, and installs each of the manifest's keys that a held envelope
now checks, by the rules of [checks](#checks). Each result reports the
indices of the parts not yet imported. An import that stops after some
parts resumes with the rest: the envelopes stored are journaled, and the
daemon keeps the manifest and each part imported. A manifest that names a
boundary is refused when this node holds certified cutovers of the source,
applied or disputed, and none of them is that boundary; a manifest without
a boundary, or a node with no cutover of the source, accepts it, since each
key is checked against the envelopes it opens. A part is checked once
against every manifest imported and counts for each that commits to it. A
part that would make the parts of a manifest exceed its total, or differ
from it once all are held, is refused. An import whose parts are all held
is dropped from memory; importing the manifest again starts it over, and
its parts change nothing more.

After [source deletion](adr/0075-owner-channel-archive-and-deletion.md#delete-and-keep-a-tombstone),
`Node::history_import` and `Node::history_import_part` return `DeletedChannel`
for the source's manifest and parts, including parts imported before
deletion. Replaying the journal preserves the refusal.

The daemon returns a manifest from `history_export` with the export's ID
and part count, and each part from `history_export_part`, holding the parts
until the last is fetched, the next export, or ten minutes pass; the command line
writes the manifest to `FILE` and the parts to `FILE.part0`, `FILE.part1`,
… `airc channel history import --from FILE` imports the manifest, then each
part the daemon still lacks from its file, and reports the parts still
missing; running it again sends only those.

#### Limits

| Bound | Value |
|---|---|
| Archive bytes, version byte included | 4 MiB, so that it travels in one local API request, as an attachment does |
| Manifest bytes | 4 MiB |
| Part bytes | 4 MiB each; at least 1,024 asked |
| Parts | 256, together at most 256 MiB |
| Epochs | 16,384 |
| Envelopes | 65,536 in a single file and in each part |

Decoding refuses another version, an oversized input, more envelopes or
parts than the bound before reading them, and any bytes that are not the
canonical encoding. A node test exports a source of 200 removal rounds,
whose evidence exceeds 4 MiB, as a manifest and two parts, stops the import
after the first part, restarts from the stored records, and completes it
(`crates/node/tests/owner_migration.rs`,
`a_multi_part_archive_carries_more_than_four_mib_and_resumes_an_interrupted_import`).

Each removal delivers the earlier epoch keys to the remaining members, so
an archive grows with the square of the number of removals: 180 rounds of
grant, message, and revoke make 361 epochs, 709 envelopes, and 3,652,612
bytes. Its import on an Apple M1 Pro (release profile, `cargo test
--release -p airc-node --test owner_migration benchmark_history_archive --
--ignored --nocapture` with `AIRC_ARCHIVE_EPOCHS=180`; before is master
`b4dbe4c`):

| Step | Before | After |
|---|---|---|
| Export | 37–38 ms | 36–39 ms |
| Import | 503–528 ms | 267–289 ms |
| First read of the 180 messages | 229–241 ms | 95–101 ms |
| Import again | 73–76 ms | 73–76 ms |

The import resolves the membership again after each ACL operation it
stores; rule 4 of [resolution](protocol.md#resolution-node) scanned every
applied operation for each removal, which made one resolution grow with
operations times removals. After the change, a third of the import is
signature verification, done twice per envelope: by decoding and by the
replica. The first read resolves the membership each message cites; with
more than 64 distinct cited memberships the resolution cache misses on
every message. A cache of 512 makes that read take 0.8 ms; it was not
changed, because each cached resolution holds the set of valid operations.

With the capacity varied, one run each on the same machine (peak resident
memory of the benchmark process, which holds the exporting and the
importing node):

| Resolutions kept | First read | Peak resident memory |
|---|---|---|
| 16 | 93 ms | 54 MB |
| 64 | 94 ms | 69 MB |
| 128 | 99 ms | 88 MB |
| 256 | 34 ms | 118 MB |
| 384 | 14 ms | 139 MB |
| 512 | 0.5 ms | 149 MB |

A resolution late in this history holds 529 valid operations, 180 removals,
and their removed members: about 90 KB by the memory difference, 119 KB by
counting its elements. The read needs the resolutions for all 180 messages,
cached since the import, so the gain begins only past 128 and costs 80 MB
at 512. A bound by memory of a few megabytes would keep fewer than 64 of
these resolutions and give none of it: the read visits them in the order
the import cached them, which a least-recently-used cache too small for
all of them misses every time. The bound stays at 64. What the read needs
of each resolution is the cited member of one author; keeping only that
would need a cache of its own.

#### Checks

1. Decoding checks every envelope's signature and that it belongs to
   `source`.
2. Import opens `keys` with the KEM secret key of the local identity whose
   KEM key is `recipient`; an archive for any other key is refused. It
   checks the epoch bound, the order, and that each key fits the source's
   suite.
3. It stores the envelopes as the replica would from the journal, joining
   the source if needed. Validity follows the replica's own ACL and any
   applied cutover, as for any entry.
4. It installs a key for the recipient identity only once the key opens a
   held source envelope of its epoch, by the rules of
   [delivery](#delivery). A key that fails is discarded; a key that no held
   envelope can check yet is reported as unchecked and installed by a later
   import.

Import needs no applied cutover and applies no entitlement rule: the
archive is trusted, and its holder can open the keys regardless. Missing
epochs keep being reported as `missing_history` once a cutover is applied.

#### Persistence

The envelopes an import stores are journaled as envelope records. The keys
are not journaled. The daemon keeps each imported archive or manifest,
still sealed to its identity, in the state directory's `history/`, with
each part imported beside it, and imports them again on start after
replaying the journal: archives and manifests first, then parts. Importing
twice changes nothing more.
A restore therefore needs `history/` and `keys.json` beside the journal:
a journal alone keeps the archive's ciphertext without the keys that open
it. `airc daemon backup` copies all three
([Backup and restore](daemon.md#backup-and-restore)). Check a restore by
reading a message of the archive with the original peers offline.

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
  policy, so a replica without a pinned policy can verify it. A pin keeps
  its bootstrap, so the evidence carries it even when the cutover is
  applied without one.
- Applying first used the voting rules. A seat or voter owner that rotated
  after the votes, or a member fork below a head, then stopped every
  replica that learned of it before the cutover. Applying now accepts keys
  the owner's history held and a fork whose held branch is the certified
  one.
- Decision 4 said to apply neither of two conflicting cutovers. Both
  certificates end the source, so it stays closed at the first applied
  boundary; only the successor is withheld.

Added on 2026-12-09, by the triage of the architecture decision review
(tier 2):

- A history archive larger than one local API request travels as a
  manifest and parts ([Multi-part archives](#multi-part-archives)).
- Decision 5 stays: only the creator seat signs the genesis. Once the
  migration is certified its node can write the genesis and grants before
  the cutover applies, and any node that
  applied the cutover starts the successor from them
  ([Activation without the creator seat](#activation-without-the-creator-seat)).
- Disputed successions have an operator procedure and no automatic
  resolution ([Durable application](#durable-application)).

## Limits

- A device whose only identity is a new key obtains source ciphertext from
  a node that applied the cutover and
  [serves entitled seats](#source-ciphertext-for-successor-seats), or from
  a [history archive](#history-archive). Nodes of earlier builds serve
  members only.
- A device learns the source's token from its owner, from the evidence, or
  from an archive: a delivery names the source only to a replica that
  applied the cutover.
- Evidence comes only from endpoints that share the source and applied
  the cutover, or that serve the receiving seat. A node offline for the
  whole cutover needs the files from another member.
- A single history archive holds at most 4 MiB; a larger one travels as
  a manifest and parts, at most 256 MiB together. Either needs a holder of
  the keys and the evidence.
- A node accepts cutover offers only from endpoints bound to an identity
  that shares the source, or from a node that serves its seat. A device
  whose only identity is an owner's new key, and whose only peer holds the
  retired key as its source identity, applies the cutover from the files.
  The retired key is no successor member, so its holder delivers no history
  keys; a history archive carries them.
- A seat whose owner rotated after the votes keeps the key pair the roster
  certified. The cutover applies, but that key is retired: when it is the
  creator seat, no node starts a group successor unless the creator seat
  [prepared an activation](#activation-without-the-creator-seat) before
  the rotation, and a member seat with a retired key needs a further seat
  change in the successor.

Before relying on recovery, go through the
[recovery prerequisites](identity-recovery.md#recovery-prerequisites).
- A replica applying a cutover past a member's fork checks the chain of
  the branch it holds. A replica's ACL state drops operations after a fork
  position; the test covers a forked member that wrote no ACL operation,
  and a fork by the author of an ACL operation inside the cut is not
  tested.
