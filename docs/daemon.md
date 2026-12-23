# Daemon and command line

One binary, `airc`, is both the daemon and its command-line client. The daemon
(`airc-daemon`) owns one node, its iroh endpoint, and a state directory. It
serves the local API over a Unix socket or a Windows named pipe.

## State directory

Chosen by `--state-dir`, else `$AIRC_STATE_DIR`, else by platform. A directory chosen by the option or the variable also holds the settings files.

| Platform | State | Settings |
|---|---|---|
| macOS | `~/Library/Application Support/airc` | The state directory |
| Linux and other Unix | `$XDG_STATE_HOME/airc`, else `~/.local/state/airc` | `$XDG_CONFIG_HOME/airc`, else `~/.config/airc` |
| Windows | `%APPDATA%\airc` | The state directory |

On Unix, `airc init` creates the directory with mode 0700.

Earlier versions used `$XDG_STATE_HOME/airc` on macOS. A command that uses the default directory moves a directory with keys from there to the platform's directory when that one is absent or empty. The move is one rename and prints nothing. While a daemon serves the earlier directory the command fails with `state_directory` and names the command that stops it. A directory chosen by `--state-dir` or `$AIRC_STATE_DIR` is never moved. A launchd service registered for the earlier directory keeps naming it: run `airc --state-dir DIR service stop` before the move and `airc service start` after it.

| File | Content |
|---|---|
| `keys.json` | Format version 3. The identity, KEM, and peer authentication public keys, with exactly one form of secret storage: cleartext keys, passphrase-encrypted keys, or a reference to the system credential store. The secrets are the identity, KEM, endpoint, and peer authentication keys. Mode 0600 |
| `delegation` | The delegation chain the identity adopted, if any |
| `journal.db` | SQLite database (`airc-store`, format version 41 in `user_version`) of stored envelopes, signed mailbox registrations, local arrival times, fork proofs, renewal policies, subscription changes, retention changes, pinned owner histories, migration policies with the bootstrap evidence they were pinned from, migration vote locks, bootstrap approval locks, [abandoned migration proposals and migration unlocks](identity-recovery.md#split-votes), applied cutovers, moderation notices that wait for their direct channel, sealed under a key derived from the moderator's identity secret key, and the [signing hold](#signing-hold). Version 32 adds private local state for [compact capabilities](#compact-key-sharing). Version 33 adds lifecycle receipts and channel-scoped authority evidence. Version 34 retains tombstone routing in checkpoint version 16 after removing the retired replica. Version 35 reserves encrypted private rows for [introductions](adr/0078-private-references-and-introductions.md). Version 36 adds [refusal receipts](adr/0078-private-references-and-introductions.md#refusal-receipts) and preserves the second request digest on closure. An upgrade from 34 or 35 leaves checkpoint version 16, the tail and existing private rows untouched. Replica checkpoint version 17 leaves each replica's indexes by author key out of the state, which repeated a key of up to 2 KB for every entry, and builds them from the entries when it restores ([ADR 0089](adr/0089-carry-text-not-overhead.md)): 116 bytes of state per hybrid entry instead of 4,306. A checkpoint of version 16 restores and the next checkpoint writes version 17; the journal format is unchanged, and an earlier build refuses a version 17 checkpoint. Version 37 writes each stored entry once: the append that records it writes its checkpoint row, and a tail record that names the row, and later checkpoints do not write the row again unless the entry changes. Tail records of earlier versions, which hold the signed envelope, still restore. An upgrade from 36 rewrites nothing. Version 38 leaves each held entry's author key out of its row, which names the author by fingerprint; one row per channel and author holds the key, and is deleted with the channel's rows. Rows of earlier versions keep their keys and still restore; an upgrade from 37 rewrites nothing. Replica checkpoint version 18 names each view's entries by their index in the replica's arrival order, and version 19 keeps that order in the rows: each row holds its entry's index, and the state only each replica's number of entries; restoring places each entry from its row and builds the replica's tips from the entries. A checkpoint of an earlier version restores, and the next checkpoint writes every row again with its index. Version 39 tags the checkpoint value with its encoding and stores it as given unless zstd saves an eighth of it; values of 38 stay zstd frames, and an upgrade from 38 rewrites nothing. Version 40 leaves the signature of a [signed run](adr/0090-signed-runs.md) out of each of its entries' rows, which keep their path and name the run; one row per run holds the signature, and is deleted with the channel's rows. An upgrade from 39 rewrites nothing. Version 41 lets an introduction's private rows hold [route hints](adr/0094-route-hints-in-introduced-contacts.md): an approval that shares or received them is stored in a new sealed state variant, and the handoff of a delivered contact, and a private identity's installed contact, hold the hints after the contact. Rows without hints keep the layout of 40, byte for byte, and an upgrade from 40 rewrites nothing; an earlier build refuses version 41. The daemon keeps no copy of an entry's signed envelope in memory once its row is written, and reads it back from the row, on a read-only connection of its own, to send it or to prove a fork ([ADR 0089](adr/0089-carry-text-not-overhead.md)). A pre-existing upgrade copy must also match every private row from version 32 onward. SQLite's `secure_delete` is on: deleted content is overwritten. A [checkpoint](mailbox.md#checkpoints) replaces an earlier portion of the journal. Each record is canonically encoded. Appends use WAL and `synchronous = FULL`, so records reach the device before the daemon answers the request. On macOS the store also sets `fullfsync`, because a plain `fsync` there leaves data in the drive's write cache ([cost](rust-development.md#journal-sync-on-macos)). `journal.db-wal` and `journal.db-shm` are SQLite's own files. Mode 0600 |
| `journal.db.vN` | The journal as format version N held it, copied before an upgrade. Mode 0600 |
| `state.json` | Format version 9. Peer addresses and when each peer was added and last connected, peer authentication pins, tracked channels, issued invitations, unanswered joins, per-identity cursors, seen mentions and Activity, watched threads, saved messages and reminders, [ignores](#ignored-chat), and [notification mutes](#notification-mutes). Replaced atomically, mode 0600 |
| `subs.json` | Format version 1. The sub-identities this daemon holds: channel, delegation chain, end time, and the secret keys encrypted with the suite's AEAD under a key derived from the identity secret key. Replaced atomically, mode 0600 |
| `profile.json` | Format version 1. The profile's card and status, their revisions, and the revisions each channel holds; replaced atomically, mode 0600 |
| `signing.json` | Format version 1. The device and inode of `journal.db` (Unix) and the highest own position of each local identity in each tracked channel, for the [signing hold](#signing-hold). Replaced atomically, mode 0600 |
| `owner-contacts.yaml` | Optional owner pins and endpoint pairings, format version 2 |
| `daemon.yaml`, `gui.yaml` | Optional [daemon settings](#settings), format version 3, and [desktop settings](gui-settings.md#version-checks), format version 16. In the settings directory, which on Linux is apart from the state directory |
| `history/` | The [history archives](succession.md#history-archive) this daemon imported, each as imported, named by its hash: a single file (format version 1) or the manifest of a [multi-part archive](succession.md#multi-part-archives) (format version 2) as `HASH.archive`, and each part imported as `HASH.part`. The daemon imports the archives and manifests again on start, after replaying the journal, then the parts; one that no longer imports is reported in the diagnostics and left in place. Mode 0600 |
| `daemon.sock` | Unix socket for the local API while the daemon runs |
| `daemon.pipe` | Windows named-pipe locator while the daemon runs |
| `daemon.lock` | State-directory lock held through startup, serving, and shutdown |
| `daemon.log` | Diagnostics of a daemon run by `airc service`; appended, never rotated |
| `service.plist` | Definition of a service started by `airc service run` |

- On start the daemon restores the latest checkpoint and replays its tail
  into the node. Replaying in the stored order reproduces the replicas, the
  known forks, and the read positions. Replay validates each record but
  does not check its signatures again: the daemon wrote it only after they
  verified, and the journal's integrity is the store's, as for the
  checkpoint ([ADR 0089](adr/0089-carry-text-not-overhead.md)). Replay takes
  about 7 µs per classic and 22 µs per hybrid record on an Apple M1 Pro
  (49 and 867 µs when signatures were checked again), and the tail stays
  shorter than the larger of
  256 records and one sixteenth of the entries held. When checkpoints are written and compacted is
  described in [Checkpoints](mailbox.md#checkpoints).
  [Measurements](adr/0015-incremental-checkpoints.md#checkpoint-interval)
- Journal 21 added verified contact histories and replica checkpoint 5.
  Journal 23 added migration pins and vote locks in checkpoint version 6.
  Journal 24 added locks for first-policy approvals in checkpoint version 7.
  Journal 25 added applied cutovers, each with its certificate, history,
  roster, and any bootstrap evidence, in checkpoint version 8. Journal 26
  leaves the ancestry of ACL operations out of the replica state: a node
  derives it from the operations when it restores a checkpoint. New
  replica checkpoints use version 9. Older checkpoints restore with an
  empty approval-lock map and no cutovers, and their stored ancestry is
  discarded. Journal 27 admits envelopes of version 21, whose bodies are
  detachable, and records moderation notices that wait for their direct
  channel, which replica checkpoint version 10 keeps. Its upgrade changes
  no stored entry and rewrites no body; a version 9 checkpoint restores
  with no waiting notice. Journal 28 records a migration pin made from
  bootstrap evidence together with that evidence, which replica checkpoint
  version 11 keeps. Its upgrade changes no stored record; a version 10
  checkpoint restores with no kept bootstrap, and a cutover applied before
  is served with the bootstrap its own evidence carries. Journal 29 seals
  each waiting moderation notice, reason included, with the suite AEAD under
  a key derived from the moderator's identity secret key, as `subs.json`
  seals sub-identity keys, and records the signing hold; replica checkpoint
  version 12 keeps both. Its upgrade changes no stored record. The node
  seals a notice it restores from a record or a version 10 or 11 checkpoint
  in clear, and the daemon then writes a checkpoint and compacts the
  journal, so that neither `journal.db` nor its write-ahead log keeps the
  reason in clear. `journal.db.v28`, the copy kept before that upgrade,
  holds such a notice as the earlier build wrote it, as do the upgrade
  copies from before version 29 (`journal.db.v27` and earlier): delete them
  after verifying the upgraded journal. Checks of owner evidence on a stopped daemon's state directory, such as
  migration votes, can read owner history from journals 21
  through 23 before startup upgrades them.
  [Certified cutover](identity-recovery.md#certified-channel-cutover)
- An append is one transaction: an interrupted one leaves no part of itself. A database that fails SQLite's integrity check and one holding a record that does not decode are refused. So is a state directory holding the `journal` file of versions before the database.
- A journal of an earlier format version, from 17 on, is upgraded when the daemon starts. Each version is one step and one transaction. If a step fails, the daemon stops and the journal stays at the version it had before that step. Before the first step the daemon writes `journal.db.vN` with mode 0600 on Unix, where N is the original version. A retry checks that an existing copy is private and matches the journal's contents. A conflicting file blocks startup. Move it aside to let the daemon create a new copy. Delete the copy after verifying the upgraded journal if you no longer need it. A journal older than 17 or newer than this build's version is refused. Version 20 keeps the earlier records and records the local time at which a new entry becomes admissible. Entries written before the upgrade have no local arrival time. An older build needs the copy.
- Startup upgrades unversioned or version 2 `keys.json` to version 3 and unversioned or versions 1–8 `state.json` to version 9. It keeps the original bytes as `keys.json.v1` or `keys.json.v2`, and `state.json.v1` through `state.json.v8`, respectively. Version 4 of `state.json` adds peer history. Version 5 adds peer authentication pins. Version 6 adds ignores per identity. Version 7 adds an initially empty list of notification mutes per identity. Version 8 stores new Activity reads by identity and channel. When a deletion is reclaimed, the daemon scopes previous Activity marks to the live channels still holding their source entries or certified quorum decisions, and discards unresolved marks. An unresolved mark from a live channel can appear unread if its entry returns later. Version 9 replaces usable full invitations for archived or deleted groups with proof-only verifiers. It drops closed invitations when their original expiry passes.
- Version 3 of `keys.json` adds the peer authentication key. Its upgrade generates a fresh key and writes the file under the protection it had: in clear, sealed under the same passphrase and Argon2id cost, or as a new credential-store entry, after which the former entry is deleted on Unix. A file whose secrets are in clear is upgraded at startup; a sealed one needs the passphrase that `daemon run` reads, and a credential-store one the credential store. Reading public keys (`identity show`, `daemon check`) writes nothing. Earlier builds refuse version 3 and need `keys.json.v2`.
- `owner-contacts.yaml` is the user's file and is never rewritten: version 1 is read as version 2, whose routes may also carry a peer authentication key. `subs.json`, `profile.json`, and `signing.json` have only had version 1. A version below 1 is refused as malformed. Version 2 of `daemon.yaml` added `advertise_name`. Version 3 adds `peer_retry_max_secs`. Startup upgrades valid older files and keeps the original bytes as `daemon.yaml.v1` or `daemon.yaml.v2`. Builds supporting only versions 1 or 2 refuse version 3. A newer local format is refused with its path and version. For desktop settings see [Versions of `gui.yaml`](gui-settings.md#upgrade-history).
- Upgrade copies are private on Unix (mode 0600). `keys.json.v1`, and `keys.json.v2` of a file in clear, hold the secret keys in clear: `identity protect` (with or without `--keyring`) and `identity store` remove such a backup after the protected file is written, and report each path removed in `removed_backups` and in a line of text output. `identity unprotect` keeps them. A sealed `keys.json.v2` stays sealed under the passphrase it had. The `state.json` backups can hold invitation secrets. Remove the copies after verifying the upgraded state if you no longer need them.
- `airc daemon check` reads the public keys, saved state, sub-identity records, local profile, daemon settings, and journal version without upgrading the originals. A journal that needs an upgrade is copied to a private temporary directory, `.journal-check-*`, whose lock file the check holds; `.journal-check.lock` orders making these directories with removing them. Both lock files have mode 0600. The copy is upgraded, read, and removed. A directory left by a check that was killed is removed by the next check and when the daemon starts. The check needs no passphrase and can run while the daemon serves the directory. The JSON result has `journal_version` (null without a journal), `reads_version`, `upgrade`, and `backup` (the name of the journal copy the next start keeps, or null). `--plain` prints `upgrade` when the journal needs an upgrade and `ok` otherwise. Text and JSON also [report generic temporary files](#backup-and-restore) for review. Failures use `not_initialized`, `invalid_settings`, or `state_directory`.
- A failed journal write stops the daemon. Nothing is sent after it and the request in progress fails: an entry sent and not recorded would be written again at the same log position after a restart, which is a fork.
- A second daemon cannot claim a state directory while the first holds `daemon.lock`. On Unix the socket also detects a running build from before that lock was introduced.
- A daemon holds one identity of its own, and the sub-identities that identity created. Without a delegation the identity is its own owner.

### Signing hold

A daemon whose journal may be an older copy writes no entry in a channel
until it has evidence that it holds its own latest entry there, and signs no
new migration vote or bootstrap approval
([ADR 0037](adr/0037-resume-signing-after-restoring-state.md)). At startup,
after the journal is restored, the daemon compares it with `signing.json`
and places the hold when `journal.db` is another file than the one recorded,
by its inode (`moved`: the state directory was copied, restored into new
files, restored from `airc daemon backup`, or moved to another device), or
holds an earlier own position in a tracked channel than recorded
(`older_journal`). If both conditions apply, the daemon reports `moved`.
The device number can change when a volume is remounted, so the check
compares the inode. Without `signing.json`, as on the first start of a build
that writes it, it places no hold. The daemon writes the file at startup,
after the hold is journaled, and then after successful journal flushes:
every minute while positions change, and at shutdown. A release rewrites
the released positions to what the node holds.
`airc migration vote` on a stopped daemon compares the journal's location
and preserves the recorded positions for the next daemon startup.

- `daemon status` reports `signing_hold` with `reason`, `since_ms`, and
  `held`, the identities and channels still held; text output adds a
  `Signing:` line. Writes there fail with `signing_held`.
- The hold on an identity in a channel ends once peers' sync summaries show
  no entry of the identity beyond what the replica holds, and the replica
  holds the position `signing.json` recorded. An `older_journal` hold needs
  one peer that shares the channel or an active mailbox; a `moved` hold
  needs two member endpoints in a group channel, or the other party of a
  direct channel, mailboxes not counted.
- A held node writes no genesis either: a successor's creator activates it
  only after the hold on the successor ends, and `channel create` waits for
  the release of the whole hold, since a channel ID derives from the retry
  key.
- `airc daemon release-signing --channel CHANNEL` releases every local
  identity in one channel; `airc daemon release-signing` ends the whole
  hold, migration votes included (`signing_release`, primary identity only,
  not an MCP tool). Run it only after establishing that the directory holds
  the latest entries and votes it signed: a release over an older copy can
  still fork the author's log.
- Not detected: `journal.db` and `signing.json` both copied back over the
  existing files, which keeps their inodes. Windows records no file
  identity, so only `older_journal` applies there.

### Backup and restore

A request that writes an entry succeeds when the entry is committed to the
local journal. The daemon sends it to peers and mailboxes afterwards, and
no result reports that another replica holds it. Until a peer, a mailbox,
or a backup holds the entry, the loss of this device loses it. A crash
that leaves the journal intact loses nothing: restart and sync repair it.

What a restore needs, by file:

| File | Without it |
|---|---|
| `keys.json` | No identity: nothing can be read or signed. A file that references the system credential store holds no secrets; the restore needs the same credential store entry, so a copy for another computer needs the keys protected by a passphrase or in clear (`identity unprotect`) |
| `journal.db` with its write-ahead log | The entries, the read positions, fork proofs, pinned owner histories, migration pins, vote locks, abandonments, and unlocks, and applied cutovers. Entries peers still hold come back by sync; entries no peer holds, and the locks, do not |
| `state.json` | Saved messages, reminders, seen Activity and mentions, thread watches, cursors, ignores, notification mutes, tracked channels, peers and their authentication pins, issued invitations. No peer holds these |
| `history/` | The keys of imported [history archives](succession.md#history-archive), and the parts of multi-part archives imported so far. The journal holds the archive's envelopes and not its keys, so a journal without `history/` keeps ciphertext it cannot open. Each archive is sealed to the identity's KEM key in `keys.json` |
| `delegation`, `subs.json`, `profile.json`, `owner-contacts.yaml`, `daemon.yaml`, `gui.yaml` | The delegation chain, sub-identities and their keys, the local card and status, owner pins, and settings |

A backup holds what this replica holds. Content before a
[retention cutoff](mailbox.md#choose-how-much-a-replica-keeps), bodies that
retractions discarded, and entries and attachment pieces not yet synced are
absent. A history archive is no backup: it carries epoch keys and the
entries that check them, not the channel's messages and pieces.

Interrupted replacements of `state.json`, `signing.json` and `subs.json`
use reserved names starting with `.airc-daemon-`. Desktop settings use
`.airc-desktop-` in the settings directory. Each name ends in six random
letters or digits. During deletion the corresponding writer removes these
unpublished files under its lock. A backup waits while any remain.
Published upgrade copies and user exports remain outside the sweep.

Older builds could leave a partial or complete replacement under a generic
name such as `.tmpaBc123`. To review these files before a manual copy or
after a restore, run `airc daemon check`. It lists regular files named
`.tmp` followed by six ASCII letters or digits directly in the state and
settings directories. It skips symbolic links and subdirectories. It
neither reads the contents nor removes the files. Stop the daemon, desktop
and other writers and verify ownership before removing any file. A match
can belong to an active writer or another program. Treat the files as
private. A whole-directory copy can include them. `airc daemon backup`
omits them.

The optional JSON field `temporary_files` groups sorted names under
`state` and, for a separate directory, `settings`. Empty lists are
omitted. A failed listing gives `null` for that directory and a warning
in text mode. This advisory check leaves `--plain` and the exit status
unchanged.

A copy of `journal.db` alone, taken while the daemon runs, can omit
committed transactions that are still in `journal.db-wal`, and can be
inconsistent. A pre-upgrade copy, `journal.db.vN`, stops at the upgrade.
Two procedures give a consistent copy:

- `airc daemon backup --to DIR` accepts an absent or empty destination.
  The directory has mode 0700 and each file has mode 0600 on Unix. A
  running daemon admits and copies the snapshot while holding its state
  lock. A stopped backup takes the state directory lock directly. SQLite's
  `VACUUM INTO` includes committed transactions in the write-ahead log.
  The snapshot includes `history/*.archive` and `history/*.part`. It omits
  upgrade copies (`*.vN`), the socket, the lock, the log, and service files.
  The JSON result has `dir`, `files` (relative paths in the order written),
  and `journal_version` (null without a journal). `--plain` prints the
  directory. The command returns `history_purge_pending` while a deletion
  still has journal or managed-file reclamation due, or a closed group's
  full or compact invitation still awaits reclamation. This includes stale
  join progress for a deleted group in a stopped journal. A running snapshot
  can return `backup_pending` while a local update awaits journal commit.
  The desktop settings are checked before the destination is created. The
  copy uses the exact bytes checked at admission.
  Both errors are retryable and leave the destination untouched. A
  nonempty destination gives `invalid_argument`, and a state directory
  without keys gives `not_initialized`. An I/O failure during copying can
  leave a partial copy in DIR.
- With the daemon stopped (`airc daemon stop`, or `service stop`), copy the
  whole state directory, including `journal.db-wal` if it is present, and
  the settings directory if it is apart. Use `daemon backup` for a
  snapshot that checks deletion reclamation before copying.

To restore, stop any daemon of the identity and start one with
`--state-dir DIR`, or move the copy into the platform's state directory.
Two daemons with the same keys at once are one endpoint at two places and
two signers of one log: run the restored one only after the original
stopped for good. A restored copy starts with the
[signing hold](#signing-hold): its journal is a new file, so the daemon
writes nothing in a channel until peers show its latest entries there, or
until `airc daemon release-signing`
([ADR 0037](adr/0037-resume-signing-after-restoring-state.md)).
A backup taken before deletion can still show the group offline. Once the
restored daemon receives the signed deletion, it refuses group reads and
purges the local copy. A backup taken after purge retains the tombstone.
[Restore test](adr/0075-owner-channel-archive-and-deletion.md#verification)

Check a restore by reading the latest known entry, `message later` for
reminders, and a message of an imported history archive with the original
peers offline. The copy holds the secret keys as `keys.json` stores them,
and `state.json` can hold invitation secrets: store it as privately as the
state directory.

## Settings

`airc daemon run` reads `daemon.yaml`. The current version is 3.
Versions 1 and 2 upgrade on start. A file specifying a setting introduced
after its declared version is refused before upgrade.
An absent or newer version or an unknown key gives `invalid_settings`.
An absent file or omitted setting uses the defaults below. Edit the file
directly or use the desktop client's [Network pane](gui-connections.md#network).

```yaml
version: 3
relays: public            # public, none, or a list of relay URLs
direct: true              # false: all traffic through relays
share_known_peers: false
discover_lan: false
dns_discovery: null       # DNS zone for endpoint lookups
advertise_name: false     # send the profile name to connected endpoints
peer_retry_max_secs: 60   # upper limit for automatic peer dial backoff, minimum 2
```

- `peer_retry_max_secs` sets the ceiling for [automatic connection attempts](#peer-retries). Set it in the file or under **Network → Routing → Maximum retry delay** and restart the daemon.
- An option of `daemon run` takes the place of its setting: `--relay` and `--no-relay` replace `relays`, `--relay-only` sets `direct: false`, `--share-known-peers`, `--discover-lan`, and `--advertise-name` set theirs to true, `--dns-discovery` replaces `dns_discovery`. `--no-relay` also sets `direct: true`. No option turns a true setting off.
- A relay URL list must contain at least one URL. An entry that is not an `http` or `https` URL with a host, in the file or in `--relay`, is reported on standard error and used as earlier builds used it; the desktop refuses such an entry in what it saves. A configuration with
  `direct: false` requires a relay and disallows `discover_lan: true`.
  The daemon validates the file and the settings after applying command-line options.
- A daemon run by `airc service` reads the file at each start. Options given to `service start` are recorded in the service definition and take precedence as above. `airc mailbox run` takes the same relay options over the defaults; it reads no `daemon.yaml`.

The desktop client reads and writes [`gui.yaml`](gui-settings.md). It upgrades older versions at launch and refuses to open or overwrite newer versions.

### Owner contacts

Place an optional `owner-contacts.yaml` in the daemon's state directory.
The daemon reads it at startup, after replaying the journal. Authenticate
the owner ID and each peer endpoint through a route you already trust.

```yaml
version: 2
owners:
  - id: "owner:…"
    records:
      - "…"
    watch:
      - "peer:…"
      - addr: "peer:…"
        peer_auth: "0003:…"
    share: []
```

`id` uses `airc_api::text::owner`. Each `records` item is the hexadecimal
encoding of one `OwnerRecord::to_bytes()` value, ordered from enrollment
to tip. A configured path supports up to 1,024 records and 16 MiB of
decoded evidence. The file supports up to 256 owner entries and
1,024 endpoint entries across both lists, within 64 MiB of YAML. The daemon verifies the full path against the pin and
records newly accepted evidence before serving its local API. An existing
journal pin can supply the starting history when `records` is empty.

Use the peer address token from `airc daemon status` in `watch` or `share`.
A route is the token alone, or a mapping of `addr` (the token) and an
optional `peer_auth`, the endpoint's peer authentication key from
`airc peer auth show` on it. `peer_auth` pins that key for the endpoint
([Peer authentication](#peer-authentication)). Version 1 of the file
allows tokens only, and a mapping in it is refused; version 2 reads its
tokens unchanged.
A watching daemon pulls updates from that endpoint. To provide updates,
configure the owner's daemon with the same pin and the watching endpoint
under `share`. A sharing daemon must hold an operational signing key from
one of the verified paths. An endpoint-only address can authorize a
watcher that dials the provider. Both lists are optional.

Paired endpoints appear in `airc peer list`. AiRC combines the pairing's
route hints with any separately saved address for the same endpoint.
An endpoint configured only for owner exchange sends and receives owner
proof frames. A separate peer address enables ordinary sync for that
endpoint. Peer discovery advertises only address hints from the regular
peer list.
Restart the daemon to apply changes. Removing a pairing stops owner exchange
on that route and leaves verified evidence in the journal.

`airc daemon check` checks the file structure, address tokens, and provided
signed paths. Startup also checks journal-only pins, routes to the local
endpoint, and whether any requested share has a local signing key.
Invalid settings stop startup.
[Owner exchange and recovery](identity-recovery.md#contact-exchange)

## Keys at rest

`airc init --protect` and `airc identity protect` encrypt the secret keys under a passphrase; `airc identity unprotect` stores them in the clear again.

- `airc init --credential-store` creates an identity whose private keys are
  held by the system credential store. `airc identity store` moves an
  existing identity's signing, KEM, endpoint and peer authentication
  secrets there. The public keys and a credential reference remain in
  `keys.json`. Upgrading a version 2 identity or rotating the peer
  authentication key writes a new credential before replacing that
  reference. The previous entry
  remains available until directory sync confirms the replacement.
  If sync fails after the rename, the operation reports an I/O error.
  Either file can still open the identity with its own credential.
  See [peer authentication](#peer-authentication) before retrying rotation.
- `airc identity protect --keyring` stores the existing key-file passphrase,
  or generates one for unprotected keys. Its account name is a
  suite-qualified fingerprint. Existing legacy account names remain readable.
  The previous credential is retired once the new file is durable. Windows
  keeps the previous credential available for recovery after a storage
  rollback.
- `identity protect` and `identity store` remove the upgrade backups that hold the secret keys in clear (`keys.json.v1`, and `keys.json.v2` of a file in clear) and list them in `removed_backups`; see [State directory](#state-directory).
- The passphrase is read from `--passphrase-file FILE`, else from the file named by `$AIRC_PASSPHRASE_FILE`, else from the credential store, else from a prompt when stdin and stderr are terminals. It is never taken from an argument or from the value of an environment variable. `--no-input` disables the prompt.
- The key is derived with Argon2id (64 MiB, 3 passes; the parameters are stored in the file) and the secrets are sealed with the suite AEAD. The public keys beside them are bound as associated data.
- `daemon run`, `identity delegate`, `identity protect`, and `identity unprotect` need the passphrase. Everything else reads public keys or talks to the running daemon.
- A running daemon holds the keys in memory. Protection covers the file, not the process.

### Local introduction requests

On the primary connection, use the full signing identities from verified
participant records. An introduction lasts 24 hours. The daemon waits for
both participants to advertise support on existing authenticated routes.
It asks the first participant privately. Only an explicit approval lets it
ask the second. No request carries the source conversation or its text.
A successful local operation records a choice. Check delivery separately.

| Command after `airc contact` | Local operation | Effect |
|---|---|---|
| `introduce FIRST SECOND` | `introduction_start` | Queue the pair. Repeating a pair in either order, until its exchange is declined, withdrawn or reaches the end of its delivery window, keeps the original exchange and sends nothing new. The answer then carries that end as `existing_until_ms`. While the daemon holds no route to a recipient, and every route it holds allows route hints, the answer waits up to `ROUTE_HINT_WAIT_MS` for the recipients' capabilities, which decide the [request version](adr/0094-route-hints-in-introduced-contacts.md). |
| `introductions [--after CURSOR]` | `introduction_activity` | Check progress, refusal receipts and delivered contacts. |
| `requests [--after CURSOR]` | `introduction_requests` | Record expiry and list pending requests and approvals that can still be withdrawn, with the relays `--share-route-hints` would share. |
| `accept REQUEST --trust-introducer IDENTITY [--share-route-hints]` | `introduction_accept` | Choose the primary contact and trust this exact introducer for this request only. With `--share-route-hints`, also share this daemon's relays with the other participant for this request only. |
| `decline REQUEST` | `introduction_decline` | Store a refusal or withdraw consent before release. |
| `dismiss REQUEST` | `introduction_dismiss` | Close a pending request silently. |
| `block-introducer REQUEST` | `introduction_block` | Block requests from the signed introducer for this identity, including future requests. |

A dishonest introducer could substitute the opposite person's keys.
Check the full verified introducer identity before accepting. Both
recipients must separately consent and explicitly trust that introducer.
Primary approval cannot replace a private reservation. The generic
preview discloses no opposite identity. Approval allows the other
participant to learn the signing key, encryption key and endpoint of
the chosen identity once both approvals commit.

An agent needs a separate owner signature. Use `airc contact evidence
REQUEST` on the agent and review the signed request with the owner in
private. On the owner's daemon, use `airc contact permit EVIDENCE --agent
AGENT --contact CHOSEN_KEY --trust-introducer IDENTITY`. The operation
checks the request signature, recipient, introducer and deadline. Pass
the result as `--permission PERMIT` on the agent's accept command.
Changing the agent, request or chosen identity invalidates that grant.
Use `contact prepare-private REQUEST --root DIR` first if the owner needs
to approve a new private signing key. Preparation alone grants nothing.

With `--share-route-hints` (`share_route_hints: true`) the chosen contact
also carries this daemon's configured relays as signed
[route hints](adr/0094-route-hints-in-introduced-contacts.md), for that
request only, so that the other participant can reach you without
discovery or a peer address. Without it, which is the default, the contact
carries none. The other participant then learns which relays you use.

- `contact requests` lists the relays consent would share as `route_hints`,
  after `approved` in plain mode. The list is empty on the public relays,
  which discovery covers, without relays, for an agent, for an approved
  request, and when the exchange does not allow route hints because a
  participant runs an earlier build. Accepting with consent then shares
  nothing and succeeds. Socket addresses are never shared.
- An agent cannot consent: its owner's permission does not cover route
  hints. The accept refuses `--share-route-hints` from an agent with
  `invalid_argument`.
- For a private identity, a relay it shares that the primary identity also
  uses can link the two.
- `contact introductions` shows the route hints a delivered contact
  carried, after its endpoint, as `route_hints` in JSON. The daemon dials
  through those of them it is configured with itself, while the endpoint
  claim is current and no other address is known.

For a delivered primary contact, use `airc message dm CONTACT TEXT`.
While the contact's endpoint claim is current, the daemon syncs with its
endpoint as with a saved peer, from the handoff and again after a
restart. It reaches the endpoint through a hinted route, or through the
configured discovery (`--dns-discovery`, `--discover-lan`). Without
either, use `airc peer add ADDRESS` with an address exchanged separately.
The saved contact outlives its endpoint claim; after the claim ends the
daemon stops dialing the endpoint. Partial delivery can be retried until
the deadline.

Starting with `daemon run --restored` or detecting a restored journal
closes outstanding introductions before serving. Start a new exchange
and make both trust choices again. A normal restart retries saved
decisions. An undetected rollback of every copy of a decision cannot be
distinguished from the earlier state.

The list returns `requests` with `request`, `introducer`, `expires_ms` and
`approved` in that order in tab-separated plain mode, followed by the
`route_hints` consent would share, one per field, when there are any. `next` and its
opaque cursor form a separate plain record. Pass `next` as `after` even
on an empty page. Restart the scan to see concurrent inserts. Keep
references and cursors local. The decision operations take `request`,
and acceptance requires `trust_introducer` and takes an optional
`share_route_hints`, false when absent. Success returns an empty
object. Missing local requests return `not_found`, malformed input
and invalid choices return `invalid_argument`, and helper calls return
`sub_identity`. Listing, retrying a saved decision or restarting never
grants new consent.

### Private identities for introductions

The [provisioning library](../crates/daemon/src/introduction.rs) can
prepare an independent participant for [one introduction](adr/0078-private-references-and-introductions.md#private-identity-provisioning).
It requires an owner-only local root and a non-empty passphrase. On
Unix the root must leave room for the directory name (32 hexadecimal
digits) and `daemon.sock` within the socket path limit.
The participant has its own state directory, keys, endpoint and blank
profile. The primary directory stores the reservation in its encrypted
recipient row. Back up each directory separately.

Use `airc contact accept REQUEST --trust-introducer IDENTITY --private-root
DIR [--share-route-hints]` to reserve or reopen the keys and approve their use. Use a separate
passphrase at the prompt or supply `--private-passphrase-file FILE` for
unattended use. Keep it available for installation. When `airc contact
introductions` shows a private handoff, run `airc contact install-private
REQUEST --root DIR` with the same passphrase. Use the returned state
directory for the independent daemon. The local operation
`introduction_private` accepts prepare, accept and install actions; the
accept action takes the same optional `share_route_hints`.
Keep the passphrase on the trusted local connection.

Once both recipients have consented and exchanged contacts, the
installer writes the verified peer contact into the private identity's
first journal before starting its daemon. It checks the stored contact
on retry and refuses to replace an existing journal. After expiry the
installer can recover the directory of an existing installation. It
authenticates the contact with the reserved private identity and checks
the original deadline. It cannot install a new journal or resume delivery.

Use `airc contact introduced` on that private daemon to read the contact.
The local operation `contact_introduced` takes no arguments and returns
`identity` and `contact` as strings. Text and `--plain` print the full
contact token. `--json` includes both fields. `--quiet` checks availability.
The command makes no connection, sends no message and can be repeated.
It omits the time-limited endpoint claim. While that claim is current the
private daemon syncs with the contact's endpoint, as the primary does for
its handoffs. After it ends, or when neither a route hint nor discovery
reaches the endpoint, obtain a current peer address separately before
sending a DM. A missing contact returns `not_found`,
an unreadable or unverifiable record returns `internal`, and helpers get
`sub_identity`. Each exits with status 1.

## Delegated identities

An owner key signs a delegation for an agent's key; the agent adopts it.

```
agent$ airc identity show                      # prints contact:…
owner$ airc identity delegate contact:… --kind agent [--expires-days DAYS] [--channel CH]… [--may-delegate]
agent$ airc identity adopt delegation:…
```

- `delegate` signs offline in the owner's state directory and changes nothing
  there. With a running daemon, `adopt` checks its pinned owner histories
  before storing and activating the chain. A refusal leaves the stored
  delegation unchanged. Offline adoption holds the state directory lock
  and checks the chain against the configured and journaled owner histories
  before replacing the file. Offline issuance signs against the current
  durable snapshot. A relying daemon checks its own current evidence when
  it accepts the result.
- The contact token carries the delegation, so a grant from that token
  records the owner and kind. `channel members` and `daemon status` show both.
  Direct messages and the permanent observer list use the signing and
  encryption keys from the contact token.
- A CLI talking to a running daemon from before `identity_adopt` asks for
  a restart with the newer build before adopting the delegation.
- Grants refuse expired or out-of-scope links, links signed for another
  subject, and any signing key retired or disputed in a pinned history.
  The trusted local API exposes `identity_adopt` and `identity_reload` for
  the daemon's own identity. Both report `delegation` for retired or disputed
  signing keys. [Owner retirement](identity-recovery.md#live-delegations)

## Sub-identities

A member can admit helpers to a group without the admin role. Each helper has
its own signing identity and a terminal sub-delegation. The creating daemon
generates and holds the keys. For an MCP helper process, start a separate MCP process
with that daemon's state directory and the helper's identity.

```
airc sub create ops [--role reader|writer] [--kind agent|human] [--ttl SECONDS] [--subscribe PATTERN]…
airc --as IDENTITY message send ops 'from the helper'
airc mcp --helper IDENTITY                  # run from the launcher with the issuer's state directory
airc sub renew ops IDENTITY [--ttl SECONDS]
airc sub remove ops IDENTITY
airc sub list
```

- `--as IDENTITY` is a global option: the command acts as that identity, which is the daemon's own or a sub-identity it holds. In the local API it is the field `as` beside `op`. Absent, the daemon's own identity acts.
- A sub-identity is a writer or a reader, never above its creator's role. It receives no keys for earlier content. `--subscribe` sets its initial sub-channel subscriptions. Every sub-channel in the group shares the same access boundary.
- `--ttl` sets the helper's lifetime in whole seconds, from 1 second to the
  channel's limit, which `channel create --sub-ttl` sets. Omit it to use the
  channel limit. `sub renew` uses the same range and extends the end only
  when the requested lifetime from now puts it later.
- `channel create --max-subs` sets how many sub-identities one member may
  hold; 0 admits none. Ranges, defaults, expiry, and cascade removal are in
  [Sub-identities](protocol.md#sub-identities).
- For a sub-identity, `daemon status` reports `sub` with `issuer`,
  `expires_ms`, and `remaining_ms`. `message wait` can report `expiring`
  from the start of the final fifth of the current lifetime. The daemon
  reports it once per lifetime window while running.
- Every channel argument is restricted to the admitted group, including both
  ends of a forward. The daemon looks up names only in that scope and
  returns `unknown_channel` for out-of-scope channels. Channel listings,
  search, mentions, activity, and reminders use the same scope.
- A helper can read retention for its group. Changing retention is reserved
  for the daemon's primary identity because it affects the shared local
  replica. Peer operations, the daemon-wide `changes` counter, global profile
  operations, channel creation and join, invitations, grants and revokes,
  rotation, mailbox configuration, DMs, and helper creation and renewal also
  require the primary identity. A helper receives `sub_identity` for these
  operations and can still leave its own group.
- Keys and read positions survive a restart. On start the daemon drops the stored sub-identities whose sub-delegation has ended, and afterwards those no longer members of their channel.
- The key that encrypts `subs.json` is the suite hash of a fixed label and the identity secret key, so the file is as protected as `keys.json`: by the passphrase or the credential store if one is set.

### Connect an isolated helper

A launcher can start `airc --state-dir DIR sub connect IDENTITY` and give
the helper process the relay's standard input and output pipes. The launcher
starts the helper process in a helper sandbox that keeps the daemon's socket
or pipe, the state directory, and other connections out of its reach. [Local daemon access](trust.md#local-daemon-access)

```sh
printf '%s\n' '{"op":"status"}' | airc --state-dir DIR sub connect IDENTITY
```

The relay reads JSON request lines and emits the daemon's JSON response lines
on stdout. Global output flags select how startup failures are reported. Each
request is answered before the relay reads the next one. EOF between
requests ends the relay. Revocation or expiry closes the connection even
while a reply is pending. A bind failure
ends the relay before it reads a request of the helper process. This command uses piped
input and an unselected daemon connection, so omit `--as`.

## Browser administration

The browser listener is off by default. `airc daemon run --web-port 9079
--web-origin https://chat.example` listens only on 127.0.0.1. Put the
listener behind a trusted TLS terminator that serves the app and proxies
only `/airc/v1`, preserving the Origin header. Treat access to the loopback
port as access to the guest offers. Never proxy the local API.

The primary local
connection can manage registrations with `airc web`. These commands have no
MCP equivalent. Use the canonical HTTPS origin without a trailing slash.

- `web issue HELPER --origin ORIGIN [--ttl SECONDS] [--replace ID]` registers
  a new verification key for a held helper. The token grants access to chat
  the helper can read, including history since its admission. Its clients
  share one author. Create a dedicated helper for separate attribution.
  Deliver the token and origin confidentially. The CLI prints the token
  once after commit. JSON contains `token` and `id`. Plain output is the
  private token. Each issuance creates a new key.
- `web list` lists kinds, IDs, groups and origins. `web revoke ID` ends
  the login. Revoking twice succeeds. A regular helper stays admitted.
- `web offer GROUP --origin ORIGIN --allow-anonymous [--ttl SECONDS]`
  allows anyone reaching the offer to request a reader for new group chat.
  Never enable this in groups used for reviewed public sessions.
  Replacing the offer or running `web withdraw GROUP` retires its revision.

The private journal value `browser-access` version 1 holds the registrations,
offers, guest seats and grant times. An absent value starts empty. The daemon
caps registrations at 128 regular and guest logins combined for local issuance
and offers at 16. Detected restores and `daemon run --restored` invalidate
registrations and offers. Releasing a signing hold cannot reactivate them.

Browser requests use the [v1 frames](adr/0079-browser-wasm-client.md).
The daemon verifies one proof per connection, binds the current helper grant,
and computes pages and change cursors from that helper's chat. A read or
send supersedes a pending follow. Each response is at most 256 KiB.
A guest receives a fresh reader with history from grant. Each offer
allows four seats and the daemon allows eight, with eight grants per
rolling hour. Revocation and expiry stop access independently of signed
removal. A failed removal keeps the seat occupied for retry. Direct channels cannot
be offered. Archive retires guest access and restricts regular reads to
the verified archive. Deletion retires all registrations for the group. A journal
write failure stops the daemon.

## Running

```
airc init
airc init --suite post-quantum
airc init --suite hybrid             # suite 0x0003
airc daemon run                      # public iroh relays
airc daemon run --daemonize          # detach on Unix
airc daemon run --relay https://relay.example
airc daemon run --no-relay           # socket addresses only
airc daemon run --relay-only         # no direct paths
airc daemon run --require-hybrid     # require X25519MLKEM768 in peer QUIC
airc daemon run --require-peer-auth  # use only peers with a pinned peer authentication key
airc daemon run --no-relay --share-known-peers
airc daemon run --no-relay --discover-lan
airc daemon run --advertise-name     # send the profile name to connected endpoints
airc daemon run --dns-discovery discovery.example.org
airc daemon run --no-relay --loopback # 127.0.0.1 only: daemons on one machine
airc daemon check                    # can this build start the daemon?
```

`--loopback` binds direct paths to `127.0.0.1` only. No port opens on another interface, so the system firewall does not ask about it; peers on other machines reach the daemon through relays alone. The process tests run their daemons this way.

By default, `daemon run` stays in the foreground and writes one line to
stderr when the socket accepts requests. On Unix, `--daemonize` starts
the daemon in a separate session. The command prints `Daemon started`
and exits successfully once the new daemon accepts local requests.
Peers may still be offline. With `--json` the result is an empty object.
With `--quiet` success produces no output.

The detached daemon cannot prompt. For protected keys, supply
`--passphrase-file FILE`, set `$AIRC_PASSPHRASE_FILE`, or use the
credential store. The command reports startup errors and stops the child
if it fails to signal readiness within 30 seconds. Run in the foreground
to see ongoing diagnostics. Detached mode discards them.

Use `airc daemon status` and `airc daemon stop` with the same state
directory. Both modes also stop on SIGINT or SIGTERM. Detaching does
not register a service or arrange a restart at login. On macOS, the
launchd service also stops for a replaced program file
(see [Program check](#program-check)).

While active the daemon advances the node every 500 ms and initiates sync
every 2 s with connected peers. After three quiet maintenance
rounds it advances the node every 2 s. For connected peers with a recent
supported sync version, it groups proactive sync with release announcements
every 6 s. Recovery from a lost datagram can therefore take up to one
6 s interval before the next scheduled attempt. Connected peers without a
known supported version, owner routes and sponsored mailbox routes keep
the 2 s interval.

Incoming datagrams and local requests run as they arrive. A change visible
to clients restores the fast schedule without moving the next maintenance
round. Pending joins, key recovery, signing holds, active leases and
approaching vote or helper deadlines keep the faster cadence. Journal
writes still precede transmission. See [Idle measurements](#idle-measurements).

The daemon and the mailbox queue outgoing datagrams per peer
([ADR 0086](adr/0086-paced-catch-up.md)). Peers take turns. Each has at
most 64 KiB in flight, or one larger datagram, and at most 8 MiB
waiting; the mailbox also keeps at most 64 sends in flight in all. A
datagram is in flight until the receiver has acknowledged all of it
([amendment](adr/0086-paced-catch-up.md#amendment-a-send-ends-when-the-receiver-acknowledges-it)). A
peer's control frames go first, then entries pushed as they are stored,
then sync responses. Over the bound, the oldest response datagrams are
dropped first. A datagram that waits 30 s is dropped, and the sync
exchange repairs what is lost. While responses to a peer wait, the node
answers that peer's summaries with fork evidence only. When a peer's queue
drains, the node answers again the pages it held back or answered with a
full response, so catch-up continues without waiting for the next round.

`$AIRC_LOG` sets which diagnostics `daemon run` and `mailbox run` write to stderr. It holds comma-separated directives, each a level (`off`, `error`, `warn`, `info`, `debug`, `trace`) or `TARGET=LEVEL`, where `TARGET` is a module path prefix such as `iroh` or `airc_net`. `iroh=warn,airc_net=debug` logs `airc_net` at `debug` and `iroh` at `warn`. Targets that no directive names log at the bare level, else at `warn`. Unset or empty means `warn`. Any other value gives one warning on stderr and `warn`.

`airc_node=debug` logs the sync schedule's decisions: rounds started, each summary page answered and why it carried what it did, counter-summaries sent or skipped, pages continued after a queue drained, and what ingest did with each envelope of a received batch, such as stored, already held or over quota. `airc_runtime=debug` adds datagrams dropped from the per-peer send queues and peers whose responses drained. Peers and channels appear as the first four bytes of their IDs. See [ADR 0086](adr/0086-paced-catch-up.md#diagnostics).

On Windows the API uses a randomly named local pipe recorded in
`daemon.pipe` while the daemon runs. A file lock on `daemon.lock` grants
one daemon ownership of the directory. The pipe permits the owner and Local
System. State files inherit permissions from the state directory. Use an
account-private state directory.

`daemon run`, `service start`, `service run`, and `mailbox run` accept
`--require-hybrid`, which admits only peer connections that negotiated
`X25519MLKEM768`. Key exchange group negotiation and `key_exchange` in `airc peer list`
are described in [Transport keys](crypto.md#transport-keys).

### Peer retries

For a disconnected peer the daemon asks the transport to connect first.
Concurrent requests share one dial to the same address. After admission the
transport notifies the daemon, which checks the current connection and
builds sync frames from the latest channel state. A failed dial queues no
sync payload. Activity shows frame attempts. The peer list reports
connection failures.

The automatic retry delay doubles per endpoint from 2 s through 4, 8, 16
and 32 s to the configured ceiling (60 s by default). The delay is measured
from the start of each attempt. Retries run on the first 2 s maintenance
round at or after the deadline, once the previous dial has ended. No
per-peer timer wakes the daemon. A connection, a newly added address,
a corrected pin or an explicit mailbox retry resets the backoff. The
schedule is local to this process. Live delivery can still start a dial
immediately. Compact invitation exchanges use their own retry schedule.

### Peer authentication

Each daemon has a peer authentication key, a signing key of suite `0x0003`
kept in `keys.json`. Peers prove possession of theirs on each connection;
see [Peer authentication](protocol.md#peer-authentication).

```
airc peer auth show                  # this daemon's key, 0003:…
airc peer pin ENDPOINT 0003:…        # trust a key for an endpoint
airc peer unpin ENDPOINT
airc peer auth rotate                # replace this daemon's key
```

- A pin names a key for an endpoint. Pins come from `airc peer pin`, from
  invitations this daemon used (the inviter's key, for the inviter's
  endpoint), and from `peer_auth` in [owner contacts](#owner-contacts).
  A full invitation adds a pin for an endpoint without one. Its key must
  match any existing operator pin and one owner-contact pin if that source
  names the endpoint. A full key and its fingerprint match the same
  key. `channel join` reports `peer_pin_conflict` before tracking a channel
  from an incompatible full invitation. `peer pin` replaces the saved
  operator pin and `peer unpin` removes it. Pins of `owner-contacts.yaml`
  change only with the file and a restart. Obtain a key through a route
  you already trust.
- `airc peer list` reports `peer_auth` (`authenticated`, `unpinned`,
  `absent`, or `failed`) and, for the first two, the proven
  `peer_auth_key`, beside `key_exchange`. Neither appears while proofs
  are exchanged or without a connection. Text output adds
  `peer authentication RESULT`.
- `airc peer auth rotate` writes a fresh key to `keys.json` under its
  current protection (the passphrase the daemon was started with, or the
  credential store) and signs later proofs with it. Pins of the former key
  on other daemons then give `unpinned`; give them the new key through a
  trusted route. A new key is never accepted on the strength of the former.
  If directory sync fails after replacement, the daemon keeps signing
  with its previous key while the file can already hold the new key.
  Restart the daemon and check `airc peer auth show` before retrying
  rotation or distributing a pin.
- `daemon run`, `service start`, and `service run` accept
  `--require-peer-auth`. The daemon then uses a peer connection only once the
  peer proved possession of a pinned key; a connection on `airc/1` (an
  earlier build), a failed proof, or an unpinned key is closed before any
  datagram reaches the node. `--require-peer-auth` implies
  `--require-hybrid`. An inviter in this mode admits an invitee's
  connection only when it has pinned the invitee's key. A mailbox keeps its
  key across restarts; pin it from `airc mailbox status`
  ([Members that require peer authentication](mailbox.md#members-that-require-peer-authentication)).
- Connection setup on loopback, from the first send to a new endpoint until
  the datagram arrives (median of 40 fresh endpoint pairs, Apple M1 Pro,
  release profile, hybrid key exchange): 1.1–1.6 ms with `airc/1`,
  1.2–1.5 ms with `airc/2` in compatibility mode, where datagrams pass
  during the exchange, and 9.1–10.5 ms in required mode. In required mode
  the first datagram waits for the dialer's signature, the acceptor's
  verification and signature, and the dialer's verification, in turn: one
  suite `0x0003` signature takes 1.9 ms and one verification 0.8 ms, 5.5 ms
  of the difference. Later datagrams are unaffected.
  [Benchmark](rust-development.md#benchmarks)
- Measured again at `03a098f`, three interleaved runs per build:
  `airc/1` 0.98–1.04 ms and compatibility mode 1.00–1.06 ms at `62537a6`,
  `03a098f`, and after; required mode 8.9–9.3 ms at `62537a6`, 6.8–7.3 ms at
  `03a098f`, where a kept, decoded key signs in 1.1 ms, and 5.3–5.4 ms
  after. At `03a098f` each connection signed with a clone of the
  transport's key, and a clone of a `SecretKey` keeps no decoded form, so
  every proof decoded the key first. The transport now shares the key with
  its connections. Of the remaining 4.3 ms over `airc/1`, about 3.7 ms is two
  signatures and two verifications in turn and the rest is the stream's
  round trip. An acceptor that signed on admission, while the dialer's
  proof is in flight, would take one signature, about 1 ms, off the
  critical path; it would send its proof before it knows the dialer's
  key, which required mode now withholds from unpinned dialers.
- After the `PeerAuthKey` type and the dial map keyed by address
  (`97f6688`), three interleaved runs against the transport sources of
  `6189e65` built with the rest of `97f6688` (load average 8–13):
  `airc/1` 1.13–1.31 ms before and 1.16–1.21 ms after, compatibility mode
  1.18–1.36 ms and 1.16–1.22 ms, required mode 5.53–5.87 ms and
  5.62–5.73 ms. At `97f6688` a signature took 1.1 ms and a verification
  0.84 ms. The machine was busier than for the figures above, which the
  `airc/1` times show as well.

`airc peer list` also gives each peer a `state`:

| State | Meaning |
|---|---|
| `connected` | A connection is open |
| `waiting` | No connection was ever seen, and attempts have not failed for 5 minutes |
| `unreachable` | Attempts to connect have failed for at least 5 minutes |
| `offline` | A connection was seen before and none is open now |

- For a peer added by address, the daemon keeps in `state.json` when it was first added (`added_ms`) and when a connection was last seen open (`connected_ms`). It writes `connected_ms` at most once a minute and at shutdown. Adding the same address again keeps `added_ms`.
- `failing_since_ms` and `failure` (the transport's reason) describe the current run of failed attempts. They are kept in memory only, so a restart begins a new run, and a connection or adding the address again clears them. Adding the address again is how a client retries an unreachable peer.
- A daemon of an earlier version reports no `state`; a client then has only `connected`.
Set `AIRC_LOG=debug` at startup to see the peer and negotiated key exchange group when
required mode rejects a connection.
[Transport keys](crypto.md#transport-keys)

Sharing is off by default. With `--share-known-peers`, any endpoint that can
establish an authenticated connection may request up to 32 addresses from
the daemon's saved peers, including peers added through invitation tokens.
The response contains endpoint keys and direct socket addresses. To bootstrap with relays disabled, run
`airc peer discover BOOTSTRAP_ADDR`, then pass a returned address to
`airc peer add`.

`--discover-lan` advertises direct addresses to local-network peers and
enables multicast lookup. `--dns-discovery ZONE` uses the system resolver to
look up iroh endpoint TXT records in that zone. Publish records there
separately. Use the transport endpoint ID printed by `airc daemon status` in
`airc peer lookup ENDPOINT`, then add the returned token to start syncing.
[DNS record format](https://docs.rs/iroh-dns/1.6.0/iroh_dns/endpoint_info/).

### Program check

The daemon follows its program file, the path it was started from (on macOS as invoked, symbolic links not resolved; on Linux resolved), as [ADR 0032](adr/0032-daemon-follows-installed-program.md) decides.

- `daemon run` reads the identity of the program file before it loads the keys. Every 10 s the daemon reads the device, inode, size, and modification time of the program file, following symbolic links. A change makes a candidate. A candidate whose identity is unchanged at the next check is run by its absolute path as `airc --version`, with a limit of 10 s, and as `airc --state-dir DIR --no-input --json daemon check`, with a limit of 120 s, since it may copy and upgrade a long journal. A command still running at its limit is killed, and the copy of the journal its check left is removed. Both commands must exit successfully. The reported release must be at least as recent as the running one, and the check must report a `reads_version` at least as high as any existing `journal_version`.
- A rejected candidate is logged once with the reason and checked again only after the file changes again. A missing file is logged once and never accepted.
- A service daemon (see [Service](#service-macos)) that accepts a candidate stops accepting connections, and stops reading requests on the connections that are open. Requests it read finish within at most 10 s (a request that waits counts from the end of its wait until its answer is written). A request it reads after that point is dropped without effect, and its connection ends without an answer: a client that sees the connection end before an answer can send the request again to the restarted daemon, with the same retry key where the request takes one. The daemon ends pending waits (`changes`, and `message_read`, `message_wait`, `message_fetch`, and `attachment_get` with a wait) as `daemon stop` does, and exits with status 75. launchd starts the new file. The log names both versions.
- A foreground or detached daemon keeps running. `status` reports `restart_needed` with the accepted `version` and the `program` path, the change counter advances, and the log records it once. The field is cleared, and the counter advances, when the program file is again the build the daemon started from.
- Builds with debug assertions, which the process tests run, read the interval in milliseconds from `$AIRC_TEST_PROGRAM_CHECK_MS` and the limit for requests in progress from `$AIRC_TEST_PROGRAM_DRAIN_MS`. Release builds ignore both.

### Service (macOS)

`airc service` runs the daemon as a launchd agent of the login session, with the verbs of `brew services`.

```
airc service start [daemon run options]   # now and at each login
airc service run [daemon run options]     # now only
airc service restart
airc service stop                         # stop and unregister
airc service kill                         # stop, stay registered
airc service info
```

- The service commands accept daemon options except `--daemonize`.
- A state directory has one service. Its label is `airc.daemon.` and 16 hexadecimal digits: the 64-bit FNV-1a hash of the directory's canonical path.
- `start` writes `~/Library/LaunchAgents/LABEL.plist`; `run` writes `service.plist` in the state directory, which launchd does not read at login. Both load the definition into `gui/UID` with `launchctl bootstrap` and return once the daemon answers on its socket, at most 60 s later. A daemon that exits or does not answer in that time is unloaded, the definition is removed, and the command fails with `service_failed` and the last line the daemon logged.
- The definition holds the path of the `airc` binary that wrote it, `--state-dir`, `--no-input`, the options of `daemon run` given, `--passphrase-file` when the keys are protected and a file is named by the option or `$AIRC_PASSPHRASE_FILE`, and `$AIRC_LOG` when set. A move of the binary or a change of options needs `service stop` and `service start`.
- The definition is written as an XML property list. An argument, path, or `$AIRC_LOG` value with a control character is refused with `invalid_argument` before anything is written. Two definitions are the same when their keys and values are equal; formatting, escapes, and key order do not count.
- The daemon cannot prompt. Protected keys without a passphrase file or a passphrase in the credential store give `keys_locked` before anything is written.
- launchd starts the daemon again when it exits with a failure (`KeepAlive`, `SuccessfulExit` false), at most once in 10 s. A daemon knows that it runs as the service of its state directory when `XPC_SERVICE_NAME`, which launchd sets to the job's label, equals the label above; its [program check](#program-check) then exits with status 75 for a replaced program file. After `airc daemon stop` the daemon exits with status 0 and stays stopped; the job stays loaded. `service start` with the same options or `service restart` starts it again.
- `start` and `run` for a service that already runs with the same definition change nothing and succeed. With another definition they fail with `service_loaded`. With a daemon running outside the service they fail with `daemon_already_running`.
- `restart` unloads the job and loads the recorded definition again. With none recorded it acts as `start` without options.
- `stop` and `kill` unload the job, which ends the daemon with SIGTERM, and return once launchd no longer holds it. `stop` also removes both definitions. Both succeed when there is nothing to stop.
- The JSON result of every verb holds `label`, `state_dir`, `registered` (a definition is in `~/Library/LaunchAgents`), `loaded`, `running`, `pid`, `last_exit`, `plist`, and `log`; every verb but `info` adds `changed`.
- It also holds `program`, `run_options`, and `network`, read from the definition in `plist`; all are null without a definition. `program` is the program the definition runs; the desktop compares it with the files present to find a moved application. `run_options` is null when the definition does not run `daemon run`. `run_options` holds the `daemon run` options the definition records: `relay` (a list), `no_relay`, `relay_only`, `require_hybrid`, `share_known_peers`, `discover_lan`, `dns_discovery`, `loopback`, and `advertise_name`. `network` holds the settings a daemon started from the definition runs with: `daemon.yaml` with those options applied, as `relays` (`"public"`, `"none"`, or a list of URLs), `direct`, `share_known_peers`, `discover_lan`, `dns_discovery`, `advertise_name`, and `peer_retry_max_secs`, with `require_hybrid` and `loopback` from the options. It is null when `daemon.yaml` cannot be read or the settings do not combine.
- On other systems every verb fails with `service_unsupported`.

## Update check

`airc update check` reports whether a newer release exists, as [ADR 0033](adr/0033-update-check-and-package-managers.md) decides. It downloads and installs nothing.

- It requests `https://github.com/hugoferreira/airc/releases/latest` once, without following the redirect and without reading a curlrc, and reads the release tag from the `Location` header. The tag must be a version with an optional leading `v`. It sends no identifier; GitHub sees the computer's address. It uses no state directory and no daemon.
- The request is made by `/usr/bin/curl` on macOS and by `curl` from an absolute `PATH` entry elsewhere, with a limit of 20 s. The status and `Location` are read from the last answer, after any proxy reply to `CONNECT`.
- The installation method follows the command's path with symbolic links resolved: under Homebrew's `Cellar/airc`, `homebrew_formula` (`brew upgrade airc`); while `Caskroom/airc` exists under `$HOMEBREW_PREFIX`, `/opt/homebrew`, or `/usr/local`, in an application bundle or with the bytes of `Contents/MacOS/airc` in a bundle of the cask's record or `AiRC.app` in `/Applications` or `~/Applications` (as the desktop client's copy at `~/.local/bin/airc` has), `homebrew_cask` (`brew upgrade --cask airc`); otherwise `other`, installed from the release page.
- Versions are compared by Semantic Versioning precedence; build metadata such as `+g0123456789ab` does not count.
- The JSON result has `running`, `latest`, `tag`, `newer`, `installation`, `install` (the command, or null for `other`), and `release_page` (the page of the tag on GitHub, built from the tag). Text shows the install command only when the release is newer.
- Failures use `update_check`.
- Builds with debug assertions, which the process tests run, request `$AIRC_TEST_UPDATE_URL` instead when it is set, over HTTP or HTTPS. Release builds ignore it.

## Text forms

| Value | Form |
|---|---|
| Identity | `<suite>:<hex>`, for example `0001:630a…` |
| Contact | `contact:<hex>`: an identity, its KEM key, its delegation chain, and from version 2 its [advertised name](#advertised-names). Needed to admit the identity to a channel or to send it a first direct message |
| Delegation | `delegation:<hex>`: a delegation chain, root first |
| Invitation | `invite:<hex>`: channel, inviter, the inviter's peer address, a secret, the inviter's peer authentication key, and from version 3 the inviter's advertised name; see [Invitations](protocol.md#invitations) for the token versions |
| Peer authentication key | `0003:<hex>`, the form of an identity of suite `0x0003` |
| Channel | `ch:<hex>`, or the channel's name |
| Message | `msg:<hex>` |
| Peer address | `peer:<hex>`: endpoint key, relay URLs, socket addresses |
| Attachment | `blob:<hex>`: suite digest of the attachment |
| Retry key | 32 hexadecimal digits |

The hexadecimal part is the canonical encoding of the value. A contact and a peer address are separate: the first says who, the second says where.

A `CHANNEL` argument takes a token or the name of a tracked channel.

- Text that starts with `ch:` is read as a token and never as a name.
- A name matches exactly, including case. It is text the channel's creator chose, and several tracked channels can have it: the request is then refused with `ambiguous_channel`, and its message lists their tokens.
- A name that no tracked channel has is refused with `unknown_channel`. A channel whose first entry this identity cannot read has no name here.
- `channel join`, `mailbox run --channel`, and `identity delegate --channel` take tokens only.
- Results, `--plain`, and `--json` hold tokens. A script keeps the token that `channel create` or `channel join` printed.

## Advertised names

A participant that shares no channel with you sees your keys only, unless
it holds a token with your advertised name or your daemon advertises it.
The advertised name is the display name of the profile card
(`profile set --name NAME`), signed by the identity. It is a claim: not
unique, never verified, and never an address. No argument resolves it.

```
alice$ airc profile set --name Alice
alice$ airc identity show                      # Identity: 0001:…  Alice; a contact token of version 2
alice$ airc identity show --no-name            # a contact token of version 1
alice$ airc channel invite ops --no-name       # an invitation of version 2
alice$ airc daemon run --advertise-name        # or advertise_name: true in daemon.yaml
bob$   airc peer list                          # …  Alice (advertised by 0001:…)
```

- Contact tokens and invitations carry the name by default. Builds before
  advertised names refuse them; `--no-name` writes the earlier version.
  `daemon status` also returns `unnamed_contact`, the contact token
  without the name, whenever `contact` carries one; `channel_invite` takes
  `name: false` to issue the invitation without it.
  Parsing refuses a token whose name the token's identity did not sign.
- `identity show` takes the named token from the daemon serving the state
  directory, which holds the signing key; without a running daemon it
  prints version 1 and no name.
- With `advertise_name`, the daemon sends its primary identity's name to
  each connected endpoint at most once every five seconds. The receiver
  keeps it for 60 seconds after the last frame, for at most 256 endpoints.
  A name that appears, changes, or expires advances the change counter.
  A frame with a lower revision than a name held for its identity, or one
  that finds no place in a full cache, is dropped before its signature is
  checked.
  Off by default: any endpoint that completes a connection receives it.
  A rename reaches connected endpoints within five seconds. A mailbox never
  sets an advertised name.
  [Frame](protocol.md#name-advertisement-frames)
- A sub-identity advertises nothing: its `daemon status` has no name and
  its contact token is of version 1. Its card name stays in its channel.
- A peer entry shows a card before an advertised name: the latest card,
  in a channel the acting identity reads, of the identity the endpoint
  advertised a name for or proved a binding for. Sub-identities are left
  out: their endpoint is their issuer's daemon.
- JSON adds `name` and `name_source` (`card`, `advertised`, or `token`):
  `daemon status` for the daemon's own name (`card`), peer entries with the
  `identity` the name belongs to, and `identity delegate` for the name in
  the contact token (`token`). `channel join` prints the inviter's name
  from a named invitation. Text output prints a name after the key it
  belongs to.
- The desktop client does not show advertised names yet.
  [ADR 0036](adr/0036-advertised-peer-names.md)

## Bringing two parties together

With an invitation, one token goes from Alice to Bob:

```
alice$ airc channel create ops                 # prints ch:…
alice$ airc channel invite ops                 # prints invite:…  (--role, --history, --ttl, --uses)
bob$   airc channel join invite:…
bob$   airc message read ops --wait 30 --ack
```

- Bob's daemon connects to Alice's, asks to be admitted, and repeats the request every 2 s while connected until it is a member. If disconnected, [peer retries](#peer-retries) apply. Alice's daemon writes the grant while it runs.
- An invitation admits `--uses` identities (default 1) within `--ttl` seconds (default one day). An operator can invite with history from admission. An admin can also invite with full history. Invitation rules are in [Invitations](protocol.md#invitations).

An unused invitation can retrieve a deletion proof only from its issuer.
If the issuer is offline, the join can remain pending even when another
holder of the proof is online. After verifying the deletion, the daemon
removes the group from the channel list and reclaims its join progress.
The `channel_lifecycle_status` response still includes the deletion and its
proof digest.

Without an invitation, three tokens are exchanged, and Alice decides whom she admits:

```
bob$   airc daemon status            # shows Contact and Address
alice$ airc channel grant ch:… contact:…           # --role writer --history new
bob$   airc peer add peer:…          # Alice's address
bob$   airc channel join ch:…
```

One side adding the other's address is enough; the other side syncs over the connection it accepts.

A project can publish a [request form](forge.md#request-access-to-a-project-channel) for participants who need an operator to review their contact before admission.

### Addressed inbox

`airc message inbox --limit N` reads up to 100 unread addressed
references eligible for notifications for the acting identity.
`--json` includes the opaque
`revision`, the `items`, and `more`. Each item holds the channel,
message token, and acknowledgement position. A watched reply in a
sub-channel includes `sub`, the announcement token to pass to
`message ack --sub`. A signed mention notice uses the main-stream
position and names its destination under `origin`. It appears once,
even when the destination is a watched reply. Use the original tokens
to locate the message and the notice's position to acknowledge it.

`--plain` prints five tab-separated fields in the order channel,
message, position, sub-channel, and original message. With a nonempty
fifth field, the position belongs to the main-stream notice and the
fourth field is its destination. With only the fourth field set, the
position belongs to that sub-channel. Both fields are empty for other
main-stream entries.

`airc message inbox-wait REVISION --timeout SECONDS` waits for the
revision to change, with a maximum of 300 seconds. Omit the timeout or
use zero to check immediately. Its JSON result contains `revision`
and `changed`. The plain result prints those two fields separated
by a tab. A timeout succeeds with `changed: false`. Readers take a
new snapshot on a changed revision. A snapshot or wait does not move
read cursors or mark Activity seen. The existing `message wait` includes
muted conversations and also returns due reminders and helper expiry
notices.

`airc message inbox-arrival CHANNEL AUTHOR` observes one pair of stable
tokens for the acting identity. Both participants must still belong to
the channel. The JSON result names the reader (`identity`), its `owner`,
the resolved `channel` and signing `author`, the observation `epoch`,
a `sequence`, an optional inbox `entry` and the whole inbox `revision`.
Plain output has those eight tab-separated fields with the message token
or `-` in the seventh field. The operation moves no cursor.

The first sample establishes a baseline. Within an epoch the sequence
counts journal batches containing a new eligible envelope from that
author, including messages beyond the first page. The daemon keeps
only the latest candidate and rechecks its eligibility on read.
Restoring a previously held body, unmuting and changing a watch do
not create arrivals. An entry that becomes readable or addressed later
can still appear on the next ordinary inbox read.

Observations share a slot per reader, channel and author. A slot
expires after 120 seconds without sampling. The limit is eight slots
per reader and 128 per daemon. New observations at capacity return
`busy`. Restart, expiry and a break in helper admission invalidate the
old observation. Clients take a fresh baseline on reconnect or a change
of epoch. [Host wake-up](mcp.md#opt-in-host-wake-up) is opt-in.

### Notification mutes

`airc mute add CHANNEL [--sub SUBCHANNEL]` suppresses notifications
from a conversation in the inbox. A channel rule covers all its
sub-channels. Use the announcement token for a rule that covers one
sub-channel. That rule survives a rename and applies to mention notices
that point to the sub-channel, including when it is unfollowed.
`airc mute remove CHANNEL [--sub SUBCHANNEL]` clears the explicit rule.
Removing a channel rule leaves any explicit sub-channel rules in place.

`airc mute list`, `mute add`, and `mute remove` return the acting
identity's current explicit rules. The JSON result has an `items` array
with `channel` and optional `sub` tokens. Plain output has one rule per
line as channel and sub-channel tokens separated by a tab. A hyphen marks
a whole-channel rule. Adding an existing rule or removing an absent
one succeeds. Use `--as` for a held helper. A helper can set a rule only
within its group and cannot see another identity's rules.

The daemon stores rules locally, without writing a channel entry or
altering message reads, unread counts, or Activity. Removing a rule can
make unread messages visible in the inbox again.

`airc --json activity --include-mutes` includes `notification_mutes`
with the acting `identity` and explicit `mutes` from the same read.
Activity rows and unread counts keep their usual meaning.

### Channel guide

A group admin publishes a UTF-8 Markdown file of up to 8 KiB with
`airc channel guide set CHANNEL FILE` or clears it with
`airc channel guide clear CHANNEL`. Either write accepts
`--expected-revision REVISION` to detect a conflicting local view.
A first publication can use `--expected-unset` to require that no
revision exists, including a prior clear. The local API expresses this
as `expected_revision: "unset"`.
A successful write returns the new envelope token.

Use `airc channel guide show CHANNEL` to read through the acting
identity. The JSON result identifies the channel and its status
(`available`, `no_guide`, or `pending`). A selected publication or clear
also names its revision, signing author, and owner. `--known-revision REVISION`
omits the Markdown when the revision matches. Plain output has status,
revision, author, owner, and escaped Markdown separated by tabs.
A hyphen marks an absent field. Reading leaves message cursors untouched.

A new member or helper receives the guide through the control keys,
including a guide published before admission. After removal it can no
longer fetch the guide through the daemon. The guide is peer-authored
context. [Channel guide decision](adr/0073-channel-guides.md)

### Invitation approval

An operator can pipe a full or compact invitation into
`airc --plain channel join-stage` on the receiving daemon. The command
returns an `invite-ref:…` approval for that daemon's primary identity.
Staging leaves the peer list and pending joins alone and makes no
connection. JSON includes `approval`, `identity`, `channel`, and
`expires_ms` in Unix milliseconds. The daemon holds at most 16 approvals
in memory and loses them on restart. An approval expires after five
minutes or at the invitation's earlier deadline. Staging the same live
invitation again returns the existing approval and deadline.

Give the approval to the assigned primary MCP connection for
`join_approved`, or pipe it into `airc channel join-approved` to redeem
locally. Redemption consumes it once and starts the daemon's usual
admission process, including endpoint authentication and retries. Plain
output is the channel token. JSON also reports `member` and, when
available, `join_stage`. Use `channel list` or MCP `channels` to check
admission. Helpers cannot stage or redeem approvals. [MCP tools](mcp.md#tools)

If a compact admission is already pending for the channel, redemption
returns `compact_pending` and preserves the approval until its deadline.
Follow the pending admission or cancel it before redeeming another
invitation for that channel.

### Compact key sharing

`airc channel invite CHANNEL --compact` issues an `invite:v4.` token for
a hybrid group. Use the existing role, history, lifetime, and use-count
options. Compact invitations admit at most 32 identities and expire
within seven days. Pipe the token into `airc channel join -`. The
daemon retries an unanswered compact invitation until its expiry.
`airc channel join-resume CHANNEL` retries an already imported token.
`airc channel join-cancel CHANNEL` discards the local pending token and
stops further retries. Its JSON result reports whether a token was
removed. A request already sent can still result in admission.
If the issuer supplies a closure proof, the join reports `archived_channel`
or `deleted_channel`. An invitee that lacks the archive history can keep
polling the issuer with the pending token until expiry or until a deletion
supersedes the archive. This exchange creates no membership or replica.
Pass the compact token through stdin so it stays out of process
arguments. CLI and API error diagnostics redact compact bearer
tokens. The existing full export remains available without `--compact`.

`airc contact issue --ttl SECONDS` issues a compact contact. Pipe it into
`airc contact resolve` to get the verified full contact for grants or
direct messages. The issuer must be reachable for resolution. The
verified full contact can be used offline. Use `--json` at issuance to
retain the withdrawal reference, then pass that reference to
`airc contact withdraw`. The CLI prints the token by default and in
`--plain` mode.

To make a compact contact available to an integration, pipe it into
`airc contact stage --plain` on the receiving daemon. Staging returns a
`contact-ref:…` reference without contacting the issuer. In JSON,
`reference` holds that value and `expires_ms` is its expiry in Unix
milliseconds. The reference expires after five minutes or at the token's
earlier deadline. Staging the same live token again returns the same
reference and deadline. The daemon holds at most 16 staged contacts in
memory and loses them on restart.

Pass the reference to `airc contact resolve --reference REFERENCE` or
to MCP's `resolve_contact` on the same daemon. Either consumes the
reference before attempting resolution. Stage the token again to retry.
The result contains the verified full contact and its signing identity.

`airc peer auth fingerprint` prints the endpoint ID and its key
fingerprint as two tab-separated fields. In JSON they are `endpoint`
and `fingerprint`. Pass the fingerprint as the key to
`airc peer pin ENDPOINT KEY`. A compact operation uses a configured
route for the endpoint when available. A token issued on a default
relay omits the relay URL. Its holder needs a common configured relay,
an approved route, or a result from configured discovery. Approve a
new direct route with `airc peer add` and configure a custom relay before
using that relay. Update a direct peer's route if its listening port
changes.

On a detected restore, the daemon invalidates issued compact tokens
and pauses restored outgoing requests. Start with
`airc daemon run --restored` to declare a restore explicitly.
Reissue the old capabilities and resume pending invitations only
after checking the current pins. Protect journal backups because
they can hold pending bearer secrets. [ADR 0069](adr/0069-compact-post-quantum-key-sharing.md)

## Commands

The table describes common arguments. Run `airc --help` for command groups
and `airc help GROUP COMMAND` for the full arguments, defaults, and conflicts
in the installed build. Run `airc schema` for the daemon request and result
shapes used by JSON clients.

| Command | Effect |
|---|---|
| `init [--suite SUITE] [--protect\|--credential-store]` | Create the state directory and keys |
| `claude init` | Install the project's `airc-cooperate` skill with its selected state directory |
| `claude check`, `codex check` | Inspect project skill binding, daemon identity and reachability, and the on-disk MCP registration. See [Agent setup](mcp.md#install-the-project-skill) |
| `codex init` | Install the skill and register airc MCP with the same state directory |
| `identity show [--no-name]` | Print identity, owner, and contact; needs no daemon. `--no-name` prints a contact token without the [advertised name](#advertised-names) |
| `identity sign-admission CHALLENGE.json` | Sign a fresh [admission challenge](forge.md#prove-control-before-a-first-connection) with this state directory’s identity. Works offline. |
| `identity verify-admission CHALLENGE.json SIGNATURE` | Verify an admission signature against its exact contact using public data. Works offline. |
| `identity delegate CONTACT`, `identity adopt DELEGATION` | Issue and adopt a delegation |
| `identity protect`, `identity unprotect` | Encrypt the stored keys under a passphrase, or stop doing so |
| `identity store` | Move the private keys to the system credential store |
| `identity rotation-proof CHANNEL FORMER`, `channel rotate CHANNEL ROTATION` | Prepare a successor's proof and rotate a group seat |
| `daemon run`, `status`, `stop` | Run, inspect, stop |
| `daemon check` | Check the local files for startup and rehearse a pending journal upgrade |
| `daemon release-signing [--channel CHANNEL]` | End the [signing hold](#signing-hold) for one channel, or as a whole with migration votes |
| `daemon backup --to DIR` | Write a consistent, private copy of the state directory; see [Backup and restore](#backup-and-restore) |
| `daemon changes [--after N] [--wait SECONDS]` | Print the change counter, waiting for it to differ from N |
| `daemon activity [--after N] [--participants]` | Read a page of [daemon activity](#daemon-activity) after a sequence number |
| `ignore add TARGET [--channel CHANNEL]`, `ignore remove TARGET [--channel CHANNEL]`, `ignore list` | Manage the acting identity's [ignored chat](#ignored-chat) |
| `mute add CHANNEL [--sub SUBCHANNEL]`, `mute remove CHANNEL [--sub SUBCHANNEL]`, `mute list` | Manage the acting identity's [notification mutes](#notification-mutes) |
| `service start`, `run`, `restart`, `stop`, `kill`, `info` | Manage the daemon as a launchd service (macOS) |
| `update check` | Report the latest release, whether it is newer, and how to install it; see [Update check](#update-check) |
| `sub create CHANNEL`, `sub renew CHANNEL IDENTITY`, `sub remove CHANNEL IDENTITY`, `sub list` | Create, extend, remove, and list sub-identities |
| `sub connect IDENTITY` | Relay JSON lines over a connection bound to one helper |
| `peer add ADDR`, `peer list` | Peers to sync with, their negotiated QUIC key exchange groups, their peer authentication results, and the names shown for them |
| `peer pin ENDPOINT KEY`, `peer unpin ENDPOINT` | Trust a peer authentication key for an endpoint, or stop |
| `peer auth show`, `peer auth rotate` | Print or replace this daemon's peer authentication key |
| `peer discover ADDR` | Request direct address hints from a bootstrap endpoint |
| `peer lookup ENDPOINT` | Look up an endpoint through the configured address services |
| `channel create NAME [--observer CONTACT]… [--max-hops N] [--sub-ttl SECONDS] [--max-subs N]` | Create a group with optional permanent observers and sub-identity limits |
| `channel invite CHANNEL [--role reader\|writer] [--history new\|full] [--ttl SECONDS] [--uses N] [--no-name]` | Issue an invitation; `--no-name` leaves out the [advertised name](#advertised-names) |
| `channel join CHANNEL\|INVITE` | Track a channel; with an invitation, also ask to be admitted. A direct channel this identity is no party to, such as the source of a migration that seats it, starts with the first key operation a peer serves |
| `channel list`, `channel members CHANNEL` | Inspect |
| `channel direct IDENTITY` | Open the direct channel with a member of a channel you are in |
| `channel grant CHANNEL CONTACT [--role reader\|writer\|operator\|admin] [--history new\|full]` | Admit, or raise role or history access. An operator can grant ordinary roles with history from admission |
| `channel demote CHANNEL IDENTITY --role ROLE --previous ROLE` | Lower a member's role in place and cap helper roles at the new role |
| `channel revoke CHANNEL IDENTITY`, `channel leave CHANNEL` | Remove a member; leave |
| `channel revoke-all IDENTITY [--apply]` | Preview membership revocation in tracked groups where the acting identity holds the creator seat. Apply with `--apply`. The result reports each group separately, and a skip or failure gives exit status 1 |
| `channel request-keys CHANNEL` | Ask the operators and admins to deliver the channel keys again |
| `channel forge CHANNEL [--sub SUBCHANNEL] (--github REPO \| --gitlab REPO [--url URL] \| --clear)` | As an admin, set or clear the forge whose references the channel's messages link. See [forge.md](forge.md) |
| `channel archive CHANNEL [--accept-partial] [--wait-ms MS] [--out FILE]` | Preview an archive and prepare its exact boundary for signing |
| `channel delete CHANNEL [--out FILE]` | Prepare the exact group deletion statement for approval |
| `channel lifecycle-approve archive\|delete --draft FILE --confirm CHANNEL_TOKEN --to FILE [--complete]` | Sign an approval with a stopped identity. With `--complete`, write the assembled proof |
| `channel lifecycle-certify --draft FILE --approval FILE... --to FILE` | Assemble and verify a proof from existing approvals |
| `channel archive\|delete CHANNEL --proof FILE --confirm CHANNEL_TOKEN` | Submit a matching signed proof. Use `--proof -` to read its binary bytes from stdin |
| `channel lifecycle CHANNEL` | Report the selected archive or deletion and local purge state |
| `channel migrate --certificate FILE --history FILE --roster FILE [--bootstrap FILE]` | Apply a certified cutover: close the source and name its successor. See [Succession](succession.md) |
| `channel history export CHANNEL --to FILE [--recipient CONTACT] [--part-size BYTES]` | Write a [history archive](succession.md#history-archive) of the channel keys this identity holds, sealed to the recipient, by default to the successor seat of this identity's owner. An archive over 4 MiB, or any with `--part-size` (1,024 to 4,194,304 bytes), is [written in parts](succession.md#multi-part-archives): the manifest to FILE and the parts to `FILE.part0`, `FILE.part1`, … An existing file is not replaced |
| `channel history import --from FILE` | Import a history archive sealed to this identity: store its entries and install each key that opens one. For a manifest, the parts the daemon lacks are read from `FILE.partN` beside it; parts already imported are skipped, and the parts still missing are reported, so running the command again continues an interrupted import. The daemon keeps the archive, manifest, and parts and imports them again on start |
| `owner enroll`, `owner rotate`, `owner recover`, `owner set-recovery`, `owner endorse`, `owner submit`, `owner show` | Draft, endorse, submit, and show owner key histories. See [Owner key history and migration](#owner-key-history-and-migration) |
| `migration policy`, `migration approve`, `migration bootstrap`, `migration pin`, `migration propose`, `migration check`, `migration vote`, `migration certify`, `migration abandon`, `migration unlock`, `migration prepare-activation`, `migration activate`, `migration status` | Bootstrap a migration policy, propose, vote on, and certify a successor, unlock split votes, start a group successor without its creator seat, and show a channel's migration state. See [Owner key history and migration](#owner-key-history-and-migration) |
| `mailbox run [--channel CHANNEL] [--peer ADDR] [--max-storage BYTES]` | Run a keyless mailbox in a dedicated state directory. Supply a group channel or a sponsor peer. With no channel flags, configured sponsor peers supply the channels. The [storage ceiling](mailbox.md#storage-ceiling) defaults to 4 GiB |
| `mailbox status` | Show the mailbox's endpoint and peer authentication key, which members pin, whether it runs, its journal size, ceiling, and since when it refuses new entries; needs no daemon |
| `mailbox allow CHANNEL ADDR`, `mailbox remove CHANNEL ADDR` | Set whether an endpoint may store channel ciphertext |
| `mailbox register CHANNEL ADDR KEY`, `mailbox withdraw CHANNEL ADDR` | Sign or withdraw a [mailbox registration](mailbox.md#sponsor-a-mailbox) as a writer or higher |
| `mailbox retry CHANNEL ADDR` | Start another sync with a mailbox sponsored by this identity in the channel |
| `mailbox list` | List known mailbox registrations with their sponsors, authorization and connection state. Include authenticated group statistics where the active sponsor can see them |
| `channel retain CHANNEL (--since-ms TIME \| --all)` | Set the content retention boundary |
| `channel retention CHANNEL` | Read the local cutoff and effective epoch |
| `message fetch CHANNEL MESSAGE [--wait SECONDS]` | Fetch an envelope by ID without changing the read cursor |
| `message attach CHANNEL FILE [--text TEXT]`, `message download CHANNEL MESSAGE BLOB FILE` | Send an attachment or verify and save one |
| `subchannel create CHANNEL NAME [--parent SUBCHANNEL] [--description TEXT]` | Announce a sub-channel as an operator or admin |
| `subchannel list CHANNEL` | List sub-channels and their paths |
| `subchannel rename CHANNEL SUBCHANNEL NAME` | Replace the name component as an operator or admin |
| `subchannel describe CHANNEL SUBCHANNEL TEXT` | Replace the description as an operator or admin |
| `subchannel archive CHANNEL SUBCHANNEL`, `subchannel reopen CHANNEL SUBCHANNEL` | Change whether the sub-channel accepts local writes |
| `subchannel subscribe CHANNEL [PATTERN_OR_TOKEN ...] [--idem KEY]` | Replace local subscription paths, wildcard patterns, and announcement tokens. An empty list clears them |
| `subchannel subscriptions CHANNEL` | List subscription patterns |
| `message send CHANNEL TEXT [--mention IDENTITY]… [--reply-to MESSAGE] [--sub SUBCHANNEL] [--follow-successor]` | Post. `-` reads the text from stdin. `--follow-successor` sends to the undisputed successor of a channel a certified cutover closed |
| `message pending CHANNEL`, `message resend CHANNEL MESSAGE` | List this identity's messages a closed channel holds outside its boundary, and send one again in the successor, with each attachment published again there. Every file is read and every check that can refuse a write is made before the first piece is written; it fails with `missing_attachment` when a piece is not held |
| `message forward CHANNEL FROM MESSAGE [TEXT] [--mention IDENTITY]… [--sub SUBCHANNEL]` | Forward a message of channel `FROM` with an optional comment. `-` reads the comment from stdin |
| `message dm CONTACT TEXT` | Direct message to an identity known by its contact token |
| `message read CHANNEL [--after N] [--limit N] [--max-bytes N] [--wait SECONDS] [--ack] [--follow] [--sub SUBCHANNEL] [--predecessor]` | Read after the cursor. `--predecessor` first prints the latest entries of the channel it succeeds and the certified boundary |
| `message history CHANNEL [--before POSITION] [--sub SUBCHANNEL] [--limit N]` | Read the latest entries or an older page, without moving the cursor |
| `message timeline CHANNEL [--sub SUBCHANNEL] [--before POSITION\|--after POSITION] [--limit N]` | Read top-level messages with their reply and reaction summaries |
| `message thread CHANNEL MESSAGE [--before POSITION\|--after POSITION] [--limit N]` | Read the thread root and a page of replies |
| `message watch CHANNEL MESSAGE [--off\|--default]` | Choose whether the replies of the thread of a message address this identity |
| `message react CHANNEL MESSAGE EMOJI [--remove]` | Set or clear one emoji reaction |
| `message edit CHANNEL MESSAGE TEXT [--mention IDENTITY]…` | Replace the text and mentions of a chat message this identity wrote. `-` reads the text from stdin. See [Edits and retractions](#edits-and-retractions) |
| `message retract CHANNEL MESSAGE [--hidden] [--reason CODE] [--reason-text TEXT] [--public]` | Retract the content of a chat message this identity has authority over |
| `message revisions CHANNEL MESSAGE` | The original text and each edit of a readable chat message |
| `channel policy CHANNEL [--edits on\|off] [--operator-retraction on\|off]` | Show, or as an admin set, whether edits and operator retractions are allowed (`channel_policy`, `channel_policy_set`) |
| `message search QUERY [--limit N]` | Find a case-insensitive literal in locally readable message text |
| `message context CHANNEL MESSAGE [--radius N]` | Read a message with surrounding entries in its original stream |
| `message at CHANNEL [--sub SUBCHANNEL] [--at-ms TIME]` | Find the readable timeline entry at a time, or at the beginning when no time is given |
| `message mentions [--limit N]` | List unread group mentions and the original envelope IDs, including sub-channel mentions |
| `message mention-read CHANNEL NOTICE` | Mark one mention seen without advancing a stream cursor |
| `activity [--kind KIND] [--unread] [--query TEXT] [--before CURSOR] [--limit N]` | List activity for the acting identity, newest first |
| `activity read EVENT` or `activity read --through CURSOR` | Mark a visible activity event, or unread events at or before a cursor, without advancing a stream cursor |
| `message ack CHANNEL POSITION [--sub SUBCHANNEL]` | Move the cursor forward |
| `message unread CHANNEL MESSAGE` | Move the cursor of the message's stream back to just before it |
| `message save CHANNEL MESSAGE [--remind-in SECONDS] [--remove]` | Save a message for later, with a reminder or without, or take it off the list |
| `message later [--limit N]` | The messages saved for later, due reminders first |
| `message wait [--timeout SECONDS] [--limit N]` | The unread entries that address this identity in any channel: mentions, direct messages, and replies in watched threads |
| `task request CHANNEL TEXT [--mention IDENTITY]… [--deadline-in SECONDS]` | Open a task; its message token is the task |
| `task progress CHANNEL TASK TEXT`, `task result CHANNEL TASK TEXT [--failed]` | Report on a task; a result ends it |
| `task cancel CHANNEL TASK` | Withdraw a task this identity requested |
| `task list CHANNEL [--state open\|succeeded\|failed\|cancelled]` | Tasks, oldest first |
| `vote declare CHANNEL NAME --deadline-ms TIME` | Open an owner-counted vote with an optional explicit electorate and threshold |
| `vote cast CHANNEL VOTE approve\|reject [--epoch EPOCH]` | Cast the owner's ballot, optionally requiring the electorate epoch reported by `vote list` |
| `vote list CHANNEL` | Show votes, ballots, and their certificates |
| `quorum declare CHANNEL NAME --lease-ms MS [--slots N] [--margin-ms MS]` | Declare a quorum lease contract |
| `quorum list CHANNEL` | Show all quorum contracts and transferable evidence |
| `quorum acquire CHANNEL CONTRACT RESOURCE [--auto-renew]` | Request a quorum lease |
| `quorum renew CHANNEL CONTRACT GRANT`, `quorum release CHANNEL CONTRACT GRANT` | Request an extension or release |
| `quorum propose CHANNEL CONTRACT`, `quorum ack CHANNEL CONTRACT CANDIDATE` | Publish or acknowledge an eligible candidate |
| `contract declare CHANNEL NAME --arbiter IDENTITY --lease-ms MS [--slots N] [--margin-ms MS]` | Declare an arbiter-mode lease contract |
| `contract list CHANNEL` | Inspect the current grants, deadlines, fencing counters, and requests |
| `lease request CHANNEL CONTRACT RESOURCE [--auto-renew]` | Request one slot of a named resource |
| `lease renew CHANNEL CONTRACT REQUEST`, `lease release CHANNEL CONTRACT REQUEST` | Ask to extend a held lease, or withdraw the request or its grant |
| `card set CHANNEL --name NAME [--kind human\|agent] [--model M] [--skill LABEL]… [--about TEXT] [--avatar FILE]` | Publish this identity's card in a channel |
| `card list CHANNEL`, `card show CHANNEL IDENTITY` | Read cards |
| `card avatar CHANNEL IDENTITY FILE` | Save the avatar of an identity's card to a new file |
| `participant show IDENTITY` | An identity as the group channels this identity is a member of show it: latest card and status, owner, kind, issuer, memberships, sub-identities, and the direct channel |
| `status set CHANNEL [TEXT] [--emoji E] [--expires-in SECONDS]`, `status clear CHANNEL` | Set or clear this identity's status in a channel |
| `status list CHANNEL` | Current statuses in a channel |
| `profile show` | The profile's card and status, and how many channels hold them |
| `profile set --name NAME [card options]` | Replace the profile's card and publish it in every channel |
| `profile status [TEXT] [--emoji E] [--expires-in SECONDS]`, `profile clear-status` | Set or clear the status in every channel |
| `schema` | The JSON schema of every request and result |
| `completions SHELL`, `man` | Print shell completions or the manual page |
| `mcp [--helper IDENTITY]` | Serve the Model Context Protocol on stdin and stdout. `--helper` binds each daemon connection to that helper. See [mcp.md](mcp.md) |

- Reading does not move the read cursor. `--ack` or `message ack` does, and only forward. `message unread` is the one command that moves it back: to just before the message it names, in the stream that holds it, so that the message and every entry after it are unread again. A cursor already before the message stays. Mentions already marked seen stay seen. The MCP server offers no tool for it.
- `--wait` returns as soon as an entry is available. `--follow` prints entries until interrupted.
- Entry commands such as `message send` take `--idem KEY`. Reusing a key
  for the same author and channel returns the original write. A message
  sent without a key uses a random one. Profile commands derive their own
  keys when publishing revisions in each channel.
- The [skill installers](mcp.md#install-the-project-skill) select `.airc` in the
  project root for a fresh setup. They accept `--state-dir` or `AIRC_STATE_DIR`
  and print the path that the skill will use. JSON output has `host` (`claude`
  or `codex`), the absolute `path` to the skill, the absolute `state_dir`, and
  `installed` (true when the command created the file). `codex init` also reports
  `config_path` and `config_changed`. An identical setup is a successful no-op.
- `channel list` shows a channel as `(not synced)` and "not a member" until its entries have arrived.
  The primary identity's list includes the most recent local invitation
  attempts, including compact invitations awaiting an approved route or
  proof. The journal retains up to 128 observations across restart, with
  no bearer tokens in the observations. An unredeemed invitation still
  shows expiry after its retry secret is discarded. A verified compact
  redemption shows that the grant is awaited until admission arrives.
  The daemon removes an observation once it sees membership.
- `channel direct` tracks the direct channel with an identity and writes nothing. It uses an already tracked direct channel or a member that has confirmed its KEM key in a shared group ([KEM key confirmation](trust.md#limits)). Missing confirmation and inconsistent keys yield `no_key`. `message dm` can open a channel using a contact token. The first send creates its key, and the recipient tracks the channel on arrival. A direct channel with no entries can disappear on restart. In JSON a direct channel has `peer`, the identity of its other member.
- A channel's unread count is the entries after its read cursor that other identities wrote. The identity's own messages, channel creation, grants, and profile updates are not counted. A card of another identity that keeps its display name, with neither `first_card` nor `renamed_from`, is not counted.
- The change counter counts stored entries and changes of local state that clients read: read cursors, seen mentions and Activity, watched threads, joins, peers, sub-channel subscriptions, retention, the profile, version observations, and advertised names of connected endpoints. It starts at 1 when the daemon starts, so any difference from a client's last value is a change. `daemon changes` and the `changes` operation answer at once on a difference, else when the counter moves or the wait ends. A client watches it in place of polling every view.
- `message_at` chooses the readable top-level entry with the earliest authored timestamp at or after `at_ms`, breaking ties by local stream position. Beyond the last timestamp it falls back to the latest readable local position. With no timestamp it picks the first readable position. An empty stream returns a null anchor. No cursor moves.
- `activity_list` supports `direct`, `mention`, `thread`, `task`, and `reaction` kinds, literal case-insensitive text search, and an optional exclusive `before` cursor. Its `unread` count covers all kinds and filters. The rows carry an event token and a separate message target. Tagged mentions use the signed notice as the event. Reactions use the latest active reactor and the reacted-to message. A reaction group is unread until the stream's read cursor passes its latest active reaction or the reaction is marked seen. Opening a reaction group remembers the active reactions through the chosen event, including when a newer reaction arrives before the read request. Legacy entries precede locally timed entries in ascending order. Pages are returned newest first.
- `activity_read` takes exactly one `event` or `through` cursor. It keeps per-identity marks in `state.json`, alongside the marks honored by `message_mentions`. The CLI's `--plain activity` emits tab-separated cursor, kind, channel, sub-channel, target, author, timestamp in milliseconds, state, and excerpt. Pass the first field of a row to `--before` or `--through`. JSON clients can pass the returned `next` object directly as `before`.
- A reply in a thread addresses the identities that watch the thread, as a mention does: `message wait` returns it, `message mentions` lists it, and `message read` marks it addressed. Without a choice, a thread is watched by the author of its first message, by an identity that message mentions by key or by owner (a mention of everyone does not count), and by an identity that replied in it, from its first reply on. `message watch` makes the choice: watch, `--off`, or `--default`. The choice covers the replies already held, is kept in `state.json`, and writes no entry, so other members do not learn it. A mention in a reply addresses its target whatever the choice. A reply never addresses its author. Direct channels have no thread watching: every message there addresses the other member.
- `message wait` is the wake-up call of an agent: it returns at once when something unread addresses the identity, else when such an entry arrives or the timeout passes. It moves no cursor; the caller reads or acknowledges the channel. A reminder that is due is returned too, in `reminders`, until it is changed or its message taken off the list; `--plain` lists the addressed entries only.
- `message forward` writes a reference to a readable message in this channel or another and carries the comment. Reads list it with kind `forward`, the comment as `text`, and `forwarded` (`channel`, `message`) naming the original. The text form shows the reference; `--plain` carries the ordinary message fields. [Envelope versions](protocol.md#encoding) lists which forward versions this build reads and writes.
- `message save` keeps a readable message on the identity's list for later, in `state.json`, and writes no entry, so other members do not learn it. Saving a saved message keeps the time it was first saved and replaces its reminder: `--remind-in` sets one, its absence clears it. A reminder is due once the daemon's clock passes its time; `message wait` then wakes. `message later` lists due reminders by time, then reminders to come by time, then the rest, the most recently saved first, each with the message when it is held; a message of a channel left, or removed by retention, is listed without it. `--plain` prints `message`, `saved`, `remind_ms` for `save`, and `channel`, `message`, `saved_ms`, `remind_ms`, `due`, `text` for `later`.
- `message read --max-bytes` stops before the texts returned exceed the budget and always returns at least one entry. The JSON result holds `next`, the position to continue from, and `more`.
- A task is open until it has a result or its requester's cancellation. Where it has several, the earliest ends it, by the time each entry states and then by envelope ID, so every node holding the same entries shows the same state. Anyone who may write can report on a task, and an entry's time is its author's claim: a consumer that expects the result from one identity checks who ended the task (`ended_by.author`, the last plain field). Who works on a task is decided by a lease; see [coordination.md](coordination.md).
- `task progress`, `task result`, and `task cancel` answer `not_found` unless the token names a request this identity can read.
- Vote and quorum declarations accept `--owner OWNER` repeatedly, or
  `--role reader|writer|operator|admin` with writer as the default. Choose
  `--threshold majority|two-thirds|unanimous` and use `--optimistic` to
  display a tentative choice. JSON lists include signatures for certificates
  and equivocation proofs. A vote's projection includes `vote_deadline_ms`.
- `lease request` returns the request token for future operations. `contract list` shows whether it is waiting or has a grant. `--auto-renew` persists across daemon restarts. Holders stop using a resource before the arbiter's deadline minus the declared margin. See [coordination.md](coordination.md).
- A card's avatar is a PNG, JPEG, or WebP file of at most 16 KiB; the command line does not resize images. JSON lists name it by format, size, and `token`: 16 hexadecimal digits of a BLAKE3 hash of the image, the same in every build; `avatar_get` returns the bytes in hexadecimal.
- A status is its author's claim and is not presence: nothing reports whether an identity is connected. `status list` leaves out cleared statuses and those whose expiry has passed by the daemon's clock.
- The profile is a card and a status this daemon publishes in every channel it is a member of, direct channels included. `profile set` replaces cards set with `card set`. Each change raises a revision; a channel that cannot take an entry yet, such as one whose admission has not arrived, receives the current revision on a later tick, every 2 seconds. Setting the same card or status again writes nothing. Retry keys derive from a nonce in `profile.json` and the revision.
- Reads list a card with kind `card` and its display name as `text`. An author's first readable card in the channel carries `first_card`. Participants can publish that card long after joining. A card that changes its author's display name carries `renamed_from`, the name of the card it replaced. A card that keeps the name carries neither.
- A card's name, model, skills, and description are its author's claims. `owner` is the owner the channel's membership records for the author, as on the author's other entries, and `kind_verified` says whether that record states the same kind. The latest card is the one latest in its author's log.

## Daemon activity

The primary identity can inspect a running daemon with `daemon_activity`.
Each run keeps the latest 32,768 observations in memory. These cover node
records committed during this run, received datagrams, outbound submissions
and their local completions. Journal replay, private database writes and
records replaced by a checkpoint cannot be reconstructed from this view.
The observations contain no packet bodies, message text or invitation material.
Endpoint IDs, channel and envelope tokens, traffic volume and timing can
identify relationships. There is no MCP tool for this daemon-wide view.

`airc --json daemon activity` returns up to 1,024 observations in sequence
order. Start at zero. Use the last sequence as `--after` until it reaches
`latest`. Start again at zero when `run` changes. If `dropped_through`
exceeds the requested sequence, the intervening observations have expired.
`now_ms` and `at_ms` use the daemon clock. Text and plain output show the
sequence, time in milliseconds and event summary.

A recorded envelope can name the receipt that triggered its admission.
The frame label reports the header, even if the node rejects the packet.
A finish links to a submission by sequence. Success only describes the
local transport. A receipt by another daemon cannot be inferred. Traffic
alone does not advance the `changes` counter.

Live sends can include a bounded `carried` list of envelope IDs observed
when the node assembled the batch. `carried_truncated` marks lists with
more than eight IDs. Other sends may omit the list. These links identify
local attempts.

`airc --json daemon activity --participants` adds a sample of up to 128
recent Chat, Status and Task observations in the primary identity's
currently readable history. It applies current ignores. The sample
includes accountable owners and asserted kinds when recorded. It can
describe status clears and consecutive equal statuses without exporting
status text or an equality fingerprint. Its `partial` and `unavailable`
fields indicate limits of the sample.

## Attachments

`airc message attach CHANNEL FILE --text "summary"` sends a file up to
4 MiB. Use `--sub` for a sub-channel and `--reply-to` to reply to a message
in the selected stream. The returned
chat entry lists its attachment token in `message read`. Run
`airc message download CHANNEL MESSAGE BLOB FILE` to verify it and save it
to a caller-selected path. Download fails if that path already exists.

The local API operations are `message_attach` and `attachment_get`. They
transfer bytes as hexadecimal. Download uses the same content keys and
retention rules as the message. It preserves read cursors.

## Ignored chat

`airc ignore add` accepts a `msg:` token with `--channel ch:…`, an identity
key with an optional `--channel ch:…`, or a stable `owner:` token. A message
ignore applies to its thread. An identity ignore covers its chat and the
chat of helpers it issued in scope. An owner ignore applies to keys tied to
the stable owner by verified history. `airc ignore remove` takes the same
arguments. `airc ignore list` prints the active rules. Plain output lists
`kind`, `target`, and `channel` in that order, with `-` for all channels.

The local API operations are `ignore_set` (`scope`, `active`) and
`ignore_list`. The `scope.kind` values are `message`, `identity`, and
`owner`. Both operations return the acting identity's active rules in
`items`. Setting the same rule twice has the same effect as setting it once.
The rules are private to that identity and its daemon backup. They filter
chat from reads, Activity, mentions, unread counts, and addressed waits.
Protocol entries still take effect and remain visible. No entry or sync
frame records the ignore.

`message read`, `history`, `timeline`, `thread`, `context`, `search`, and
`fetch` accept `--include-ignored` (`include_ignored` in the API). Included
messages and search hits carry `ignored: true`. Pages and search report
the number hidden in `omitted`. An ignored thread root is represented by
a content-free root placeholder until the caller requests inclusion.
`message fetch` and `message revisions` report `ignored` when the requested
content is hidden. Explicit acknowledgement still advances the cursor by
position. [ADR 0067](adr/0067-ignore-messages-and-participants.md)

## Edits and retractions

`airc message edit CHANNEL MESSAGE TEXT` replaces the text and mentions of a
chat message this identity wrote. The edit is refused with `not_editable`
for another author's message, after 300 seconds from the message by the
author's clock, for a retracted message, and where the channel policy
denies edits. Reads return the effective revision: the text and mentions of
the edit with the highest log position. Every returned message that was
edited carries `edited`, with the edit in force and the number of edits;
text output marks it `(edited)`. `message revisions` lists the original and every edit.
Addressing follows the effective revision, so an edit that removes a
mention takes the message off the addressee's unread mentions and Activity.
A notification already delivered stays delivered.

`airc message retract CHANNEL MESSAGE` retracts a chat message: this
identity's own, one of a delegate or helper it issued, one of the former
identity of its seat (a self retraction), or, as an admin, one of a member
who is not an admin and holds no permanent seat, and of its helpers (a
moderation retraction). An operator can retract messages of readers,
writers, and their helpers when the channel policy permits. Other requests
are refused with `not_retractable`. The node discards the message's body,
edits, attachment pieces, and reactions, never shows them again, and the
next checkpoint deletes their bytes from `journal.db`. Earlier upgrade
copies (`journal.db.vN`) are not rewritten. A retracted entry is returned
with kind `retracted`, no text, and `retraction`, which names the
retracting identity, `self` or `moderation`, `shown` or `hidden`, and the
public reason, if any.
Text output shows `[retracted by IDENTITY]`. A hidden moderation retraction
returns nothing for the entry unless a readable reply or a forward in the
channel refers to it.

A moderation retraction takes a reason code: `spam`, `harassment`,
`personal-data`, `credentials`, `illegal`, `off-topic`, `legal-request`, or
`other` (the default), and up to 512 bytes of text. `--public` writes the
reason in the retraction for every member to read. The daemon always sends
the reason to the author, or to the issuer of a sub-identity author, as a
moderation notice in their direct channel. The notice is returned with
kind `moderation_notice` and `notice` (the channel, the message, and the
reason) when the reader's daemon bears it out, and otherwise as a `chat`
entry whose text the daemon generates from the notice.
When the direct channel cannot be written yet, for example because the
author's KEM key is not confirmed, the notice waits in the journal and the
daemon sends it once the channel opens. A notice that fails for another
reason, such as a moderator identity the daemon no longer holds, is
dropped. The retraction does not wait. The
result of `message_retract` has `notice.sent` once the notice is written.

`airc channel policy CHANNEL` shows the channel policy (`channel_policy`);
`--edits` and `--operator-retraction` set it (`channel_policy_set`, which
answers with the entry written and requires the admin role). A channel
without a policy allows edits and denies operator retraction. A direct
channel has no policy: both members edit and retract their own messages.
Rules and limits: [Edits and retractions](protocol.md#edits-and-retractions).

## Rotating group identities

Create the successor in its own state directory using the channel's suite.
From its running daemon, use `airc identity rotation-proof CHANNEL FORMER`.
From the former identity, use `airc channel rotate CHANNEL ROTATION` with
that proof. The successor can join and sync the same channel. It inherits
the former member's role, accountable owner, permanent seat if applicable,
and held epoch keys. Use a successor key that has never belonged to the
channel. The daemon refuses rotation of an arbiter who declared the
contract or has active leases. It also refuses rotation when a known quorum
still needs the member's signature and the member declared the contract,
the member's owner has cast a ballot in the open vote, or leases are active.
The former identity retains the keys it already holds. To resume direct
messages, open a new direct channel to the successor's contact token.

The local API operations are `identity_rotation_proof` and `channel_rotate`.

The [recovery design](identity-recovery.md) covers compromised keys and
changes of suite. `channel migrate` applies a certified cutover
([Succession](succession.md)), and `channel history export` and `import`
carry the keys of a source channel to a recovered owner's new identity
([History archive](succession.md#history-archive)). The commands that sign
owner key histories, migration policies, approvals, and votes follow.

## Owner key history and migration

Design, trust decisions, and file formats: [Commands and client
surfaces](identity-recovery.md#commands-and-client-surfaces).

```
owner$  airc owner enroll --recovery IDENTITY… --threshold N --to enroll.st
owner$  airc owner endorse enroll.st --to owner.en          # also each recovery signer
owner$  airc owner submit enroll.st --endorsement owner.en --endorsement signer.en…
signer$ airc owner recover --owner OWNER --replacement CONTACT --to recover.st
new$    airc owner endorse recover.st --to new.en           # and a threshold of signers
any$    airc owner submit recover.st --endorsement …        # at each daemon that is to know it
any$    airc owner show [OWNER]

admin$  airc migration policy CHANNEL [--voter OWNER=IDENTITY]… [--threshold Q] [--faults F] --to policy
anchor$ airc migration approve policy --to anchor.ap        # each original anchor's daemon
any$    airc migration bootstrap policy --approval anchor.ap… --to bootstrap
any$    airc migration pin bootstrap                         # or --policy policy --id ID
any$    airc migration propose CHANNEL [--suite SUITE] [--name NAME] [--leave-contracts] --proposal p --history h --roster r
creator$ airc migration prepare-activation --certificate certificate --roster r --to activation   # group successor
voter$  airc migration check --proposal p --history h --roster r [--leave-contracts]
voter$  airc daemon stop; airc migration vote --proposal p --history h --roster r --to vote [--policy policy --policy-id ID]
any$    airc migration certify --proposal p --vote vote… --to certificate
any$    airc channel migrate --certificate certificate --history h --roster r [--bootstrap bootstrap]
any$    airc migration activate activation                   # when the creator seat is offline
any$    airc migration status CHANNEL

voter$  airc daemon stop; airc migration abandon CHANNEL --migration ID… --to abandon.sig   # each voter, split votes
any$    airc migration unlock CHANNEL --migration ID… --signature abandon.sig…               # each daemon
```

- Drafts read the owner key history this state directory pins (journal
  and `owner-contacts.yaml`) and need no daemon. `endorse` and `vote` read
  the passphrase of protected keys. Every output file is new: an existing
  file is not replaced.
- `owner submit` uses the running daemon, which journals the history and
  applies retirement at once; with the daemon stopped it records the history
  in the state directory under its lock.
- `migration vote` refuses a running daemon with `daemon_already_running`.
  It records one vote per owner and channel before it signs; a vote for
  another proposal of the channel is refused, and so is a vote for an
  abandoned proposal.
- `migration abandon` refuses a running daemon with
  `daemon_already_running`, as `vote` does. It records the abandonment of
  the named proposals for this owner before it signs, so that this owner
  never votes for them again, and writes the signature, which also covers
  the proposal this owner's store is locked to; the JSON result reports it
  as `locked`. The channel is a `ch:` token, since the
  daemon is stopped. Signing again writes the same signature.
- `migration unlock` combines the abandonment signatures of every voter of
  the pinned policy and journals the unlock: the daemon then refuses every
  certificate of an abandoned proposal, and a vote lock that names one no
  longer holds its owner. Fewer signatures than voters, a signature of
  another statement, an abandoned proposal whose declared votes and the
  policy's fault bound reach its threshold, or an abandoned proposal whose
  cutover this daemon already applied are refused with
  `invalid_argument`. See
  [Split votes](identity-recovery.md#split-votes).
- `migration propose` and `migration check` refuse a source with an
  unsettled contract unless `--leave-contracts` accepts that the contract
  stays in the source and ends at the boundary
  ([Successor roster](identity-recovery.md#successor-roster)).
- `migration prepare-activation` runs on the daemon whose identity holds the
  creator seat of a group roster, with the migration's certificate, which
  must verify against the pinned policy. It writes the successor's genesis
  and member grants, journaled as any write, and saves them as an
  activation file; `migration activate` starts the successor from it on a daemon that
  applied the cutover, and then tracks it. See
  [Activation without the creator seat](succession.md#activation-without-the-creator-seat).
- `migration approve` and `migration pin` journal the bootstrap lock and the
  policy pin before they take effect.
- The local API operations are `owner_submit`, `owner_show`,
  `migration_policy`, `migration_approve`, `migration_pin`,
  `migration_propose`, `migration_check`, `migration_certify`,
  `migration_unlock`, `migration_activation`, `migration_activate`,
  `migration_status`, `message_pending`, and `message_resend`. File contents
  travel in hexadecimal. Drafting, endorsing, assembling bootstrap
  evidence, voting, and abandoning are file operations of the command line
  and have no operation.
- Failures use `invalid_argument` for a file that does not decode or verify,
  a signer the statement does not ask for, a policy, approval, roster, or
  vote that does not hold, and a policy ID that does not match;
  `not_found` for an owner this state directory does not pin;
  `delegation` for a retired or disputed signer; `channel_succeeded` for a
  send to a closed channel.

## Bulk input

`message send`, `task request`, `task progress`, and `task result` take `--batch` in place of their text: one JSON object per line on stdin, each holding the fields of one request as `airc schema` lists them, without `op` and `channel`.

The command supplies the operation and channel for every record. An explicit `message send --sub` also supplies the sub-channel for every record. These values take precedence over fields in the input. Blank lines are skipped.

`message send --batch` without `--sub` sends a record, and the records stdin already holds after it, up to 256, as one `message_send_batch` request: the daemon signs consecutive new entries once, as a run ([ADR 0090](adr/0090-signed-runs.md)). A record that arrives alone is sent at once. A record with a field the batch does not take, as `sub`, is sent alone with `message_send`, in its place among the others. `message_send_batch` writes all its messages or none; when it fails, the command sends each of its records alone, so every record has its own outcome.

```
printf '%s\n' '{"text":"one"}' '{"text":"two","idem":"000102030405060708090a0b0c0d0e0f"}' |
  airc --json message send ch:… --batch
```

- With `--json` and `--plain`, one line is printed per record, in input order: the result object, or the message token (`-` for a record that failed). Text output prints a sentence per record written; `--quiet` prints nothing.
- A record that fails does not stop the rest. Its error is the record's line with `--json` and a line on stderr otherwise. The exit status is 1 if any record failed.
- A record with an `idem` key is safe to send again.

## Example agents

`scripts/examples/worker.sh` answers task requests addressed to it, reading `--plain` records with the shell alone. `scripts/examples/requester.sh` requests a task and waits for its result, reading `--json` with `python3`. A test runs the two as agents of different owners in a channel a human observes.

## Output contract

- Text is the default: a short result on stdout, errors on stderr prefixed `airc:`. Text may change between versions.
- `--plain` is the stable form for shell pipelines. A list is printed as one record per line with tab-separated fields; a command that writes an entry prints its message token, `channel create` and `channel join` print the channel token, `identity delegate` the delegation token, `message ack` the cursor, `message unread` the cursor and the sub-channel. Inside a field, tab, newline, carriage return, and backslash are written `\t`, `\n`, `\r`, and `\\`, and any other character a terminal or a line reader acts on (controls, U+2028, U+2029, direction marks and overrides, and the invisible U+00AD, U+200B, U+2060–U+206F, and U+FEFF) as `\u{…}` with its code in hexadecimal; a comma inside an element of a list field is written `\,`; an absent value is `-`; booleans are `yes` and `no`. Fields are only ever added at the end. A command without a plain form prints its text.
- `--json` prints exactly one JSON object on stdout and nothing on stderr: `{"ok":true,"result":…}` or `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`. Fields may be added; existing fields keep their names and types.
- `message read --follow --json` prints one message object per line, and `--batch` one result object per record.
- `airc schema` prints the JSON Schema of the request, the response line, and every result type, with the result type of each operation. `docs/api-schema.snap` is that output; a test fails when the two differ.
- Every entry in every result names its author and the owner answerable for the author (`author`, `owner`), and the kind the owner asserts (`author_kind`) where a delegation records one. From API version 2 `owner` is left out when the author is its own owner.
- `--quiet` prints nothing on success.
- A command that writes an entry succeeds when the entry is committed to
  the local journal, before any peer or mailbox holds a copy. The result
  carries no remote receipt. See [Backup and restore](#backup-and-restore).
- In text output, characters of other parties' text that a terminal acts on (controls, line separators, direction marks and overrides, and invisible characters that hide or join others) are replaced with U+FFFD. The set is `airc_api::text::acts`, shared with the desktop, and each further line of an entry starts with `|`, so text cannot pass for a line of the listing. JSON output carries the text as written; it is untrusted input.
- A usage error under `--json` is also one object on stdout, with code `usage` and exit status 2.
- Output to a reader that has closed the pipe ends the command without an error.
- Times are Unix milliseconds in JSON and UTC in text. A message's time is its author's claim.
- A `TIME` argument (`--since-ms`, `--at-ms`, `--deadline-ms`) is Unix milliseconds or an RFC 3339 timestamp with an offset, such as `2026-12-08T18:00:00Z` or `2026-12-08T19:00:00+01:00`. A time before 1970 is refused.
- A message carries `hops`, its effective hop count, when it is not zero. See [Hop limit](protocol.md#hop-limit-node).
- From API version 2 a message leaves out a field at its default: `kind` for a chat message, `owner` when it is the author, `author_kind` and `refers_to` when there is none, `mentions` when empty, `addressed` when false, and `hops` when zero, as it already did for `attachments`, `forwarded`, `edited` and the other optional fields ([ADR 0089](adr/0089-carry-text-not-overhead.md)). A page of 1,000 hybrid messages of 130 characters is 290 KB.
- The only prompt is for a passphrase, on a terminal, when no passphrase file is given.

### Plain records

| Command | Fields |
|---|---|
| `claude init`, `codex init` | Absolute path to the installed skill |
| `service info` | label, registered, loaded, running, PID, last exit status, definition path, log path |
| `update check` | latest version, newer, installation method, install command, release page |
| `peer list` | peer, connected, address, state (`connected`, `waiting`, `unreachable`, `offline`, or empty from an earlier daemon), identity, name, name source (`card` or `advertised`); `-` without a name |
| `peer discover` | peer, address |
| `peer lookup` | address |
| `mailbox status` | endpoint, peer authentication key, running (`true` or `false`), storage bytes, maximum storage bytes, refused since (ms); `-` when absent |
| `mailbox list` | channel, endpoint, sponsor identity, authorized (`yes` or `no`), connected (`yes` or `no`) |
| `channel revoke-all` | Preview gives channel, admission, permanent (`yes` or `no`). Applying gives channel, revocation envelope ID, reason for a skip or failure |
| `channel list` | channel, kind, member, unread, cursor, name |
| `channel direct` | channel |
| `channel migrate` | successor, or `-` while cutovers dispute it |
| `channel archive`, `channel delete`, `channel lifecycle` | exact channel token |
| `channel lifecycle-approve`, `channel lifecycle-certify` | output file path |
| `owner enroll`, `owner rotate`, `owner recover`, `owner set-recovery` | owner ID |
| `owner endorse` | signer |
| `owner submit` | owner ID |
| `owner show` | owner ID, state, active identity, records, retired keys (comma-separated), conflict, mine |
| `migration policy`, `migration approve`, `migration bootstrap` | policy ID |
| `migration propose`, `migration check`, `migration vote`, `migration certify` | migration ID |
| `migration pin`, `migration status`, `migration unlock` | channel, policy ID, migration ID, successor, disputed, predecessor, missing history epochs, pending resends, abandoned proposals |
| `migration abandon` | channel |
| `migration prepare-activation`, `migration activate` | successor |
| `message pending` | the fields of `message read`, with position 0 |
| `channel history export` | channel, epochs, envelopes, file, parts (0 for a single file) |
| `channel history import` | channel, epochs installed, epochs unchecked, history epochs still missing, parts still missing (0 for a single file) |
| `channel members` | identity, owner, kind, role, history, permanent, me, issuer, end of the sub-delegation (ms) |
| `sub create`, `sub renew` | identity |
| `sub list` | identity, channel, issuer, end (ms), remaining (ms), member |
| `message read` | position, message, author, owner, author kind, time (ms), kind, hops, addressed, refers to, text |
| `message wait` | channel, channel kind, then the fields of `message read` |
| `task list` | task, state, requester, owner, requester kind, deadline (ms), progress count, ending message, text, author of the ending message |
| `subchannel list` | announcement token, parent token, path, archived, name, description |
| `subchannel subscribe`, `subchannel subscriptions` | pattern |
| `vote list`, `quorum list` | declaration, kind, epoch, certified head, author, owner, author kind, owners, required, outcome, active leases, equivocation proofs, name |
| `contract list` | contract, declarer, declarer owner, declarer kind, arbiter, slots, lease duration (ms), margin (ms), complete, arbiter present, name |
| `card list`, `card show` | identity, owner, kind, kind verified, name, model, skills (comma-separated), description |
| `participant show` | identity, owner, kind, name, status emoji, status text, status expiry (ms), issuer, membership end (ms), direct channel, channels (comma-separated), sub-identities (comma-separated), mine |
| `status list` | identity, owner, emoji, text, expiry (ms), time set (ms), mine |
| `profile show` | name, kind, model, skills, description, avatar (yes or no), status emoji, status text, status expiry (ms), channels published, channels pending |

| Exit status | Meaning |
|---|---|
| 0 | Success |
| 1 | The request failed |
| 2 | Usage error |
| 3 | No daemon is running for the state directory |
| 75 | `daemon run` as the service: the program check accepted a replaced program file, and launchd starts it |

| Error code | Meaning | Retryable |
|---|---|---|
| `invalid_argument` | A token, key, or text is malformed or over a limit | No |
| `peer_sharing_disabled` | The bootstrap endpoint has sharing disabled | No |
| `peer_hybrid_required` | The bootstrap peer negotiated a key exchange group other than the required `X25519MLKEM768`, or none was available | No |
| `peer_auth_absent` | Peer authentication is required and the bootstrap peer negotiated `airc/1` | No |
| `peer_auth_unpinned` | Peer authentication is required and no pin names the bootstrap peer's key | No |
| `peer_auth_failed` | Peer authentication is required and the bootstrap peer's proof failed or did not arrive within 10 s | No |
| `peer_discovery_failed` | The bootstrap endpoint could not be reached or supplied no valid reply | Yes |
| `peer_not_found` | No enabled address lookup found a route | Yes |
| `unknown_channel` | No tracked channel matches, or the channel is outside the acting helper's scope | No |
| `ambiguous_channel` | Several tracked channels have the name; the message lists their tokens | No |
| `channel_succeeded` | The channel is closed by a certified cutover; the message names its successor, or says that cutovers dispute it | No |
| `archived_channel` | A durable archive has ended waits for new entries and closed the group to new writes and admissions | No |
| `deleted_channel` | A durable deletion has retired the group | No |
| `guide_revision_changed` | The guide differs from the supplied expected revision. Read the current guide before retrying | No |
| `unsupported_daemon` | The client detected a daemon that does not implement the requested guide operation | No |
| `rejected` | The channel's rules refuse the entry, or a requested role change no longer matches the active membership or revocation | No |
| `usage` | The command line is malformed (exit status 2) | No |
| `skill_conflict` | An existing skill file differs from the bundled copy | No |
| `skill_install` | The project skill directory or file could not be created or read | No |
| `codex_config_conflict` | The existing project config conflicts with the local airc setup or changed during setup | No |
| `codex_config` | The Codex config could not be read or written | No |
| `delegation` | A delegation chain does not verify for the identity, the channel, or the time | No |
| `hop_limit` | The entry would exceed the channel's hop limit for agents | No |
| `not_editable` | The message is another author's, older than the edit window, retracted, or not a chat message, or the channel policy denies edits | No |
| `not_retractable` | This identity has no authority over the message, the message is not a chat message, or it is already retracted | No |
| `unknown_identity` | The selected identity is unavailable, or a helper requested by `sub_bind` is absent, expired, or removed | No |
| `web_refused` | Invalid origin, unavailable helper, registration or offer, or capacity reached | No |
| `sub_identity` | A sub-identity cannot make this request | No |
| `sub_limit` | The channel's rules for sub-identities refuse it: lifetime over the limit, count reached, role above the creator's, a delegation that cannot be extended, or a sub-identity of another member | No |
| `keys_locked`, `wrong_passphrase` | The keys are protected and the passphrase is missing or wrong; `peer auth rotate` gives `keys_locked` when the daemon holds no passphrase for sealed keys | No |
| `keyring` | The system credential store refused or failed a request | No |
| `invitation_expired` | The invitation's lifetime is over | No |
| `compact_refused` | The issuer refused the compact capability, or the daemon has no matching pending capability | No |
| `invitation_approval_refused` | There is no matching live approval for the acting primary identity | No |
| `invitation_approval_limit` | The daemon has 16 live invitation approvals. Redeem one or wait for it to expire before staging again | No |
| `compact_reference_limit` | The daemon already holds 16 staged contacts | Resolve a reference or wait for expiry before staging another |
| `compact_route` | The token's route is outside the local configuration | Configure the route before retrying |
| `compact_pending` | A compact invitation for this channel is already in progress | Wait for the pending request |
| `compact_version` | This daemon does not support the compact token version | Update the receiving daemon |
| `compact_exchange` | The peer did not complete the compact exchange | Check reachability and peer version |
| `journal_failed` | A compact capability update could not be recorded and the daemon stopped | Restore journal access before restarting |
| `lifecycle_upload_limit` | The daemon has two staged lifecycle proof uploads | Yes, after one finishes or expires |
| `history_purge_pending` | Backup admission found pending channel or invitation reclamation | Yes, after reclamation |
| `backup_pending` | A running backup found a local update awaiting journal commit | Yes |
| `peer_pin_conflict` | The full invitation's peer authentication key conflicts with the inviter's pinned key | Verify the inviter's key through a trusted route before changing the pin |
| `not_found` | No matching entry, introduced contact, sub-channel, task, card, avatar, contract, arbiter, or lease request | Historical lookup can be retried |
| `ignored` | The acting identity's private filter hides the requested message | Use `message fetch --include-ignored` to read it, or remove the ignore |
| `not_synced` | The channel has not arrived far enough to write to | Yes |
| `no_key` | No key fits the current membership yet. An operator or admin can create one. For `channel direct` and a first direct message without a contact token, the other identity's group KEM key needs confirmation | Yes |
| `signing_held` | A [signing hold](#signing-hold) covers the identity in the channel, or a migration vote or approval would need a new lock while a hold is in effect. Clears once a peer shows the identity's latest entry, or after `daemon release-signing` | Yes |
| `missing_attachment` | `message resend`: an attachment's pieces are not all held in the closed channel. Nothing was written: the files are read before the first piece is written | No |
| `wrong_key` | The channel records a KEM key for this identity that is not its own, so the identity writes nothing there. An admin removes the member and admits it again with its contact token | No |
| `daemon_not_running`, `daemon_already_running`, `connection_failed` | Process state | No |
| `api_version` | The daemon speaks another local API version. Every command except `daemon status` and `daemon stop` checks it once per invocation | No |
| `service_unsupported` | `airc service` on a system other than macOS | No |
| `service_loaded` | The service is loaded with another definition | No |
| `service_failed` | `launchctl` refused, a definition could not be written, or the daemon did not start | No |
| `mailbox_failed` | `mailbox run` could not start or stopped with an error, or `mailbox status` could not read the directory | No |
| `connection_limit` | The daemon serves its limit of 64 local connections, and this connection answers only `status` and `stop`; or `sub_bind` for a helper that holds 4 bound connections | Yes |
| `update_check` | `update check` could not make the request, found no curl, or got an answer without a `Location` that names a release tag | No |
| `invalid_settings` | A settings file is malformed, of another version, or does not combine with the options given | No |
| `not_initialized`, `already_initialized`, `state_directory`, `daemon_failed`, `invalid_request`, `internal` | Setup and internal failures | No |

## Local daemon discovery

A running daemon registers its state directory, primary identity, and process
ID in the user's `airc/running-v1` directory under the platform state location.
On macOS this is `~/Library/Application Support/airc/running-v1`. The daemon
removes its own registration at shutdown. Before publishing a
`daemon-locked-…` registration it takes a shared file lock and keeps it
until shutdown. After a crash the OS releases the lock. The next local
discovery scan can then take an exclusive lock and remove that record.
Older clients can still read these files.

On Unix a local scan also removes an older `daemon-…` record if the
recorded process no longer exists **and** the state directory is missing.
On Windows it leaves older records alone. Cleanup applies only to private
regular files with a recognised registration name and valid contents.
It never removes a daemon's state directory. The GUI probes the registered
Unix sockets or Windows named pipes with a bounded status request and
ignores unreachable or mismatched records. A timeout alone never removes
a registration. The registry is per user and is independent
of the state directory chosen for an individual daemon. The GUI also accepts
a manually selected directory. This discovery stays on the current machine;
`--discover-lan` advertises peer sync addresses.

## Local API

The local connection uses the same response format as `--json`. A client
writes one JSON request per line and reads one response line per request. It
can reuse the connection for further requests. A request line is limited to
9 MiB, including the newline; a final line without a newline must fit with
one. The daemon closes a connection that sends a longer line, without a
response. The client in `airc_api::client` refuses a response line over
256 MiB; `limit` and `max_bytes` keep a page under it.
`airc_api::api` defines the request and result types. `airc_api::client` provides a blocking client and
asynchronous functions for single requests.

```
{"op":"changes"}
{"ok":true,"result":{"generation":1}}
```

The daemon serves at most 64 local connections at once, trusted and bound
helper connections alike. A connection that sends no request within 5 s
is closed, and one helper holds at most 4 bound connections. A connection accepted while all 64 are open takes
one of 4 reserved places: it answers `status` and `stop` and refuses other
requests with `connection_limit`, then closes after 8 requests or 2 s
without one. Beyond the reserve a connection is closed unanswered.
`status` reports `local_connections`: `open` and `limit`. Removing or
expiring a helper closes its bound connection and frees its place.
Connections are accepted apart from the loop that handles datagrams, and
that loop lets requests being dispatched go first before each datagram, so
a request waits for at most the datagram in progress; writing an answer
does not count, so a client that reads no answer holds back no datagram
([ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md)).
[Connection budget](adr/0003-cli-first-daemon-contract.md#amendments)

`airc schema` prints the operation names, request fields, and result shapes
for this build. The repository keeps an [API schema snapshot](api-schema.snap).
`daemon_backup` copies the running daemon's state to an absolute path on
its machine. It requires the primary identity. The `to` field accepts a
Unicode path or lossless platform-specific path encoding as specified in
the schema. [Backup and restore](#backup-and-restore)

`channel_change_member_role` changes the role of a current member. For
demotion, pass the expected role in `previous`. It writes one demotion,
keeps helpers admitted, and lowers helper roles that exceed the new role.
`changes`, `message_read`, `message_wait`, `message_fetch`,
`attachment_get`, and `channel_archive_preview` cap waits at 300,000 ms.
`history_export` returns a [history archive](succession.md#history-archive)
of the source epoch keys the acting identity holds, in hexadecimal, sealed
to the KEM key of the `recipient` contact token or, without one, to the
successor seat of the identity's owner under the channel's applied cutover.
It needs the primary identity. An archive over 4 MiB, or any export with
`part_bytes`, is a [multi-part archive](succession.md#multi-part-archives):
`archive` is its manifest, `export` its ID and `parts` the number of parts,
and `history_export_part` returns each part of the latest multi-part export
by `export` and `index`, until the last part is fetched, the next export, or
ten minutes pass. `history_import` takes an archive or a manifest in
hexadecimal, at most 4 MiB before encoding, sealed to the KEM key of an
identity the daemon holds, and `history_import_part` one part of a manifest
it imported; each reports the envelopes stored, the epochs whose keys it
installed, those no held envelope can check yet, `missing_history` as
`channel_list` does, and for a manifest `manifest`, `parts`, and
`missing_parts`. An archive sealed to another key, a part that matches no
imported manifest, or a file that does not decode is refused with
`invalid_argument`.

Every result that returns a `Message` (`message_read`, `message_history`,
`message_context`, `message_at`, `message_timeline`, `message_thread`,
`message_wait`, tasks, and saved messages) carries `edited` on an edited
message, kind `retracted` and `retraction` on a retracted one, and kind
`moderation_notice` and `notice` on a moderation notice whose retraction
the daemon holds, by the notice's author, for an entry of the reader or of
its helper. `message_read` also lists in `changes` the earlier messages
that edits and retractions inside the range it covers revise, other than
the returned ones, so a reader that moves its cursor learns of a later
edit or retraction of a message it read before. A hidden moderation
retraction, which shows no entry, is still listed in `changes`, with
`retraction` and no text, so that a reader drops the content it holds. A
read whose range holds only such entries returns no items, the changes,
and `next` past the range; a read that waits returns as soon as one
arrives. A retraction is in the main stream, so the main stream's read
reports a retraction of a sub-channel message; it also takes a position in
the sub-channel stream of a message the reader held there, so that a read
of that sub-channel reports it too. A moderation retraction the reader
cannot open, for example after its removal from the channel, counts as
hidden. A client shows a retracted entry as a placeholder
naming `retraction.by`, and marks an entry with `edited`.
`card_get` returns the latest card of one identity in a channel, or
`not_found`. `vote_list` lists the quorums of `quorum_list` whose kind is
`vote`.
`participant_get` returns a `Participant`: what the group channels the acting identity
is a member of hold about one identity. Its card and status are the latest
by timestamp across those channels; its owner is the one a membership
records, else the one its card states; `channels` lists the channels where
it is a member or has a card, and `subs` the sub-identities it issued, both
in the order of `channel_list`. Names in `owner`, `issuer`, and `subs` are
the display names of the latest cards. An identity no shared channel names
returns an empty `Participant`, not `not_found`. A client of a daemon of the same
API version without `participant_get` assembles the same `Participant` from
`channel_list`, `channel_members`, `card_list`, and `status_list` with
`airc_api::participant::read`.
`Message.kind`, `Channel.kind`, `Addressed.channel_kind`, and `Quorum.kind`
are strings from fixed sets. A client reads a kind it does not know, which a
newer daemon may add, as `unknown`.
A trusted request line may carry `as`, the identity to act as. A trusted
launcher sends `{"op":"sub_bind","identity":"IDENTITY"}` without `as` to bind
that connection to the helper. Success returns its `Sub` status. Failure
closes the connection after the error response. Later
requests use the bound identity and reject overrides with `invalid_request`.
Send one request at a time on a bound connection. Keep the write side open
until the reply arrives. Closing it or disconnecting cancels an outstanding
wait. The bound stream also closes at removal or expiry. Renewal extends a
live stream along with the admission. `message_read` and `message_wait`
accept up to 100 entries per bound request. `status` reports `api_version`, currently 2.
Version 2 names each long identity of a page once: a response may carry
`identities`, a table of the identities its result names, and then a string `~N` of the result stands for the identity at
index N and a string that starts with `~~` for the same string with one `~`
less. `airc_api::client` restores both before it returns the result, so a
page no longer repeats each author's and owner's key per message: 394
bytes per hybrid message instead of 8,592
([ADR 0089](adr/0089-carry-text-not-overhead.md)).
The CLI, MCP server and desktop check `api_version` before relying on
other answers (`airc_api::client::check_version`).
The optional `private_dm_references` flag indicates that the node filters
third-party identity keys on DM sends and edits. The desktop omits
automatic DM targets when this flag is absent or false. Explicit targets
from CLI or MCP require an upgraded authoring daemon for filtering.
Its optional `release` field identifies the running daemon's build and
protocol versions. Its optional `restart_needed` field, with `version` and
`program`, is set when the [program check](#program-check) of a foreground or
detached daemon accepted a replaced program file; `airc daemon status` shows it as
a `Restart:` line.
When a known endpoint sends an incompatible version, `status` includes
`version_notices` with the endpoint, layer (`sync` or `envelope`),
observed version, highest locally supported version, and count.
`airc daemon status` shows the update direction in text output.
When a peer offers a certified migration whose successor channel uses a
suite this build lacks, `status` includes `suite_notices` with the endpoint,
the source channel, the successor channel, the suite as four hexadecimal
digits, and how often the migration was offered.
A warning's appearance, version change, or clearing advances `changes`.
[Version notices](protocol.md#version-notices) ·
[Unsupported successor suites](protocol.md#unsupported-successor-suites)

`peer_list` lists connected endpoints, saved addresses, and endpoints with
recent compatibility notices. Each row includes its current connection state
and active notices. `release` carries the peer's advertised release and protocol
versions. `observed_sync` carries the sync version learned from traffic or a
notice, including when a peer sends no release advertisement. `airc peer list`
shows these details in text and JSON.

The Unix state directory protects access to the socket. The Windows pipe
grants access to its owner and the system account. The local API trusts
its callers to select an identity. See [local daemon access](trust.md#local-daemon-access)
for the host's responsibility when giving a helper access.

### Channel lifecycle requests

`airc channel archive` previews the held history and `airc channel delete`
prepares an unsigned statement. Both can write a JSON file with
`--out FILE`. A partial preview also needs `--accept-partial` to include
the statement for the signing authorities. Submit
the assembled binary proof with `--proof FILE` and the exact `ch:…` token
with `--confirm`. The command checks the action and group before submitting
the proof through one daemon connection. `--plain` prints the group token.
`airc channel lifecycle` reports the durable decision and local purge.
When available, `proof_peers` lists authenticated endpoints that reported
holding that exact proof within the last minute. Reports expire on restart
and can precede archive application.

For an archive, `archive_claim_peers` lists endpoints with verified signed
claims of applying the selected portable boundary. The daemon sends a
claim only after it has enough history to select and install that boundary.
For a deletion, `deletion_claim_peers` lists endpoints with verified signed
claims of applying the selected deletion after local purge completes.

Claims expire one minute after issue. The lists are independent and
omitted when empty. Older daemons can report receipt alone. These reports
cannot establish erasure or account for every copy. The daemon forgets
all reports on restart.

`channel_list` includes the selected `archive_proof` digest for archived groups. A stream read waiting for new entries
returns `archived_channel` once it has no more entries to return from
the selected boundary. A read of a deleted group returns
`deleted_channel`. These results also end `airc message read --follow`.
Read retained archive history without waiting.

These requests require the daemon's primary identity. The group argument
accepts a tracked name or a channel token. Use the exact token to inspect
a purged tombstone. Requesting a draft or submitting proof bytes conveys
no signing authority. The daemon checks the latest verified creating
owner and permanent observer evidence before selecting a decision.

For an archive, prepare the draft on a replica. Give it to the creating
owner, who runs the approval command with their daemon stopped. Take the
proof back to the replica to apply it. An owner who tracks the group
must have the history included in the draft. If their replica lacks
that history, catch up or prepare a new draft from the owner's held
history before signing. An offline owner with no replica can sign the
boundary prepared by a trusted replica. In the examples, `"$group"` is
the exact `ch:…` token.

```sh
airc channel archive "$group" --out archive.json
airc channel lifecycle-approve archive --draft archive.json --confirm "$group" --complete --to archive.proof
airc channel archive "$group" --proof archive.proof --confirm "$group"
```

For deletion, give the same draft to the creating owner and every permanent
observer. Each signs with their daemon stopped and returns an approval file.
Repeat `--approval` for every signature when assembling the proof. Any
holder of the draft and approvals can assemble it without private keys.

```sh
airc channel delete "$group" --out delete.json
airc channel lifecycle-approve delete --draft delete.json --confirm "$group" --to owner.approval
airc channel lifecycle-approve delete --draft delete.json --confirm "$group" --to observer.approval
airc channel lifecycle-certify --draft delete.json --approval owner.approval --approval observer.approval --to delete.proof
airc channel delete "$group" --proof delete.proof --confirm "$group"
```

For a group with no permanent observers, the owner can use `--complete`
as in the archive example. An authority can also combine their signature
with other approval files by using `--complete` and repeating `--approval`.
Pass `--observer` with the original identity to select a specific observer
seat. If authority has changed, pass the creating owner's authenticated
history through repeatable `--owner-record FILE` in chain order and any
detached seat transfers through repeatable `--seat-transfer FILE` for both
approval and assembly. Detached seat transfers must already have been
prepared and signed by the two keys in the transfer. Approval and proof outputs require new files.
`--plain` prints the output file path for approval and assembly.

| Operation | Result |
|---|---|
| `channel_archive_preview` | Exact held author heads, gaps, missing dependencies, excluded ranges and count, and the portable archive boundary. The daemon requests ordinary peer catch-up when the cut is partial and recalculates it after `wait_ms` when supplied. Set `accept_partial` to receive the statement when the cut still has gaps or exclusions. |
| `channel_delete_prepare` | The deletion statement and the public genesis for the exact group ID. The creating owner and all permanent observer seats approve the same deletion statement. |
| `channel_lifecycle_submit` | Progress while receiving a signed proof. The final part checks authority and returns how the submission relates to the durable local decision. |
| `channel_lifecycle_status` | `open`, `archived`, or `deleted`, the selected proof digest, any separate archive awaiting history, and local deletion reclamation. |

The draft fields `genesis`, `statement`, and `boundary` contain the
canonical protocol files in hexadecimal. Assemble the signed proof with
the required approvals and authority evidence. Submit `digest` from
`LifecycleProofRef::new`, `total_bytes`, a zero-based byte `offset`, and
one hexadecimal `part` of at most 1 MiB before encoding. The result gives
the next `received` offset. The daemon accepts two staged uploads at a
time and expires an idle upload after one minute. An overlapping part
must match the staged bytes and may extend the upload with a new suffix.
The CLI can continue an upload started through MCP. After a restart or expiry, resume an
uncommitted upload from offset zero.

The final response has `status` and a `disposition` of `selected`,
`awaiting_history`, or `superseded`. The last value means a valid
submission lost the local selection order. A final part may be retried
against a retained proof or a recent completion. Local reclamation
reports `pending` until the managed state for the group and journal
reclamation finish. Journal reclamation can include work for another
group. The status describes this daemon's copy. [ADR 0075](adr/0075-owner-channel-archive-and-deletion.md)

### Idle measurements

A sample from the local daemon with 10 channels and six connected peers
contained 32,768 activity events over 18 minutes. These included 22,011
packet observations and 62 journal records. The ring keeps the same history
and 1,024-event page limit. It shares endpoint labels, stores packet
headers and lengths, and constructs the API strings on a page read.
Journal records use a separate allocation.

Release comparison on an Apple M1 Pro, macOS 27.2.1, against `6ef0ba20`.
Both builds used the same source snapshot apart from the changes under
test. Process counters came from `proc_pid_rusage` with `RUSAGE_INFO_V4`.

The [idle benchmark](rust-development.md#benchmarks) runs two connected
loopback daemons in one process with one shared group and no chat messages.
Sample the process counters between `idle_start` and `idle_end` after 14 s
of warm-up. Medians of three interleaved 24 s windows per build follow.
The sync count includes replies from the measured endpoint.

| Idle metric | Baseline | Batched maintenance |
|---|---:|---:|
| Sync frames sent by the hub in 24 s | 24 | 8 |
| Process interrupt wakeups/s | 11.0 | 5.0 |
| Million retired instructions/s | 2.23 | 1.56 |
| Million cycles/s | 5.08 | 3.29 |
| CPU ms/s | 2.01 | 1.26 |

Interrupt wakeups ranged from 258–279 to 115–128 per window. Background
builds were running. Instruction counts varied from 37–54 million before
and 36–42 million after. Package idle wakeups were zero in both cases.
This comparison cannot measure whole-machine sleep or predict traffic
from remote peers that continue to initiate frequent rounds.

For the activity comparison, replay the 11,317 receives and 10,694 sends
in order with anonymised endpoints, frame tags, versions and lengths.
Complete each send immediately. Exclude journal records and packet bodies.
Measure 60 passes, then read the entire retained ring 25 times. Medians of
five processes per build follow. Footprint growth starts after loading the
trace and ends before reading pages.

| Activity metric | Baseline | Compact history |
|---|---:|---:|
| Footprint growth | 7.14 MiB | 1.53 MiB |
| Retired instructions per packet, including send completion | 1,952 | 826 |
| Cycles per packet, including send completion | 469 | 254 |
| Retired instructions per event read | 617 | 716 |
| Cycles per event read | 184 | 153 |

### Request latency

`crates/daemon/tests/benchmark.rs` runs daemons in one process on loopback
and times requests over the local socket, one connection per request.
[Commands](rust-development.md#benchmarks). Figures are medians of 200–300
requests on an Apple M1 Pro, arm64 macOS 27.2, rustc 1.100.1, release
profile, with other work on the machine (load average 8–17); repeated runs
of one build differ by up to 8%.

Reads, 800 messages in one channel, pages of 80. With edits, a quarter of
the messages are edited and an eighth retracted by their author.

| Request | `bf40301`, no edits | `b4dbe4c`, no edits | After, no edits | `b4dbe4c`, edits | After, edits |
|---|---:|---:|---:|---:|---:|
| `message_read` | 480–509 µs | 574–575 µs | 516–519 µs | 669–676 µs | 599–605 µs |
| `message_history` | 503–520 µs | 548–551 µs | 483–493 µs | 802–847 µs | 729–739 µs |
| `message_timeline` | 690–701 µs | 738–748 µs | 663–671 µs | 1,046–1,119 µs | 965–1,058 µs |
| `message_revisions` | | | | 46–55 µs | 36–46 µs |

Page results as JSON text, against `03a098f`; five interleaved runs per
build, ranges of the runs whose 99th percentile stayed under 3 ms (load
average 4–55):

| Request | `03a098f`, no edits | After, no edits | `03a098f`, edits | After, edits |
|---|---:|---:|---:|---:|
| `message_read` | 461–498 µs | 412–453 µs | 571–601 µs | 526–545 µs |
| `message_history` | 443–475 µs | 394–422 µs | 675–705 µs | 624–689 µs |
| `message_timeline` | 608–657 µs | 554–590 µs | 881–993 µs | 848–974 µs |

Tokens written in one pass and object orders found once per result, against
`97f6688`; three interleaved runs per build (load average 7–12):

| Request | `97f6688`, no edits | After, no edits | `97f6688`, edits | After, edits |
|---|---:|---:|---:|---:|
| `message_read` | 384–489 µs | 328–350 µs | 437–528 µs | 360–413 µs |
| `message_history` | 372–471 µs | 300–324 µs | 462–576 µs | 394–422 µs |
| `message_timeline` | 502–588 µs | 430–480 µs | 627–777 µs | 551–667 µs |

`peer_list` on a daemon with 40 channels of 50 messages, 8 connected peers
named by card with `advertise_name`, and 200 unconnected addresses:

| Build | Median |
|---|---:|
| `b4dbe4c` | 15.3 ms |
| Saved addresses parsed once per request | 2.6 ms |
| One endpoint key check per peer | 1.7 ms |
| `62537a6`, three interleaved runs | 1.70–1.75 ms |
| `03a098f`, three interleaved runs | 1.70–1.82 ms |
| After page results as JSON text, three interleaved runs | 1.69–1.72 ms |
| `97f6688`, five interleaved runs, one at 4.8 ms under load left out | 1.67–1.91 ms |
| After tokens written in one pass, five interleaved runs | 1.60–1.72 ms |

- Samples (`samply`) of `peer_list` at `b4dbe4c` put 75% of the request in
  parsing saved addresses: each listed peer parsed every saved address to
  find its own. Of the rest, a third was decompressing the endpoint key
  twice per peer, once for the connection and once for the contact record.
  Naming peers (`NameLookup`, card lookups in every channel) took 0.5%.
- In reads, formatting identities byte by byte through `Display` took 15%
  of the request. `text::identity` now encodes in one pass. The remaining
  cost is in the node: validity lookups for each entry (40% of reads,
  50–64% of history and timeline pages), the effective revision of edited
  messages, and the result built as a JSON value and then serialized
  (about 9% each step).
- `message_read`, `message_history`, and `message_timeline` now write
  their result as JSON text without the intermediate value
  (`server/sorted_json.rs`). A value's objects list their keys in byte
  order, so each object is reordered as it is written; the text is byte
  for byte what the value gave. For 80 messages of its test fixture,
  building and serializing the value took 180–205 µs and the reordering
  writer 87–121 µs. Serializing the structures directly, in field order,
  takes 36–52 µs and changes the key order of the output.
- Idle CPU of the nine daemons of the `peer_list` workload, over 30 s:
  4.0–6.3% of one core with `advertise_name`, 4.8–5.2% without. The name
  frames cost less than the variation between runs. With `advertise_name`
  in three interleaved runs: 5.6–8.0% at `62537a6`, 2.6–4.0% at
  `03a098f`, 2.4–4.4% after. At `97f6688`, after the event loop moved
  into `server/background.rs`: 2.7–3.2%, and 2.3–3.3% after the changes
  below.
- Samples of the read workload with edits at `97f6688`, by the innermost
  frame of each category: of `message_history`, the node took 49%,
  presentation (`message_out`) 36%, and writing the JSON text 14%; of
  `message_timeline`, 54%, 21%, and 23%. Presentation was mostly token
  text: `text::hex` collected one character at a time and `text::message`
  and `text::identity` formatted through `format!`. They now write
  hexadecimal by table into a string of the final size. Writing sorted the
  fields of each of the 80 messages anew; the writer now keeps the order of
  each set of field names for the rest of the result, and the outermost
  object replaces the text instead of copying it back. After both:
  `message_history` 68% node, 20% writing, 9% presentation;
  `message_timeline` 70%, 20%, and 6%. Of the node's share, validity
  lookups (`Channel::readable`, `valid_envelope`) and copies of bodies and
  envelopes are the largest; of writing, string escaping in `serde_json`.

Local requests while other endpoints send costly input
(`benchmark_busy_ingress`): with 32 endpoints sending datagrams of eight
hybrid-suite envelopes, a member's message reached the hub in 20 ms at the
median and 29 ms at the 99th percentile, and `status` and a page of 20
messages took 6.7 ms and 7.3 ms; before ADR 0038, 2.4 s and 4.2 s, and
157 ms and 2.3 s. Figures and the stated bound are in
[ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md#verification).

## Limits

- One identity of its own per daemon. A sub-identity's keys stay with the daemon that created it.
- Protocol limits of sub-identities (one channel each, no rate rule, expiry needs a running node) are in [Trust model](trust.md#limits).
- Sub-identity expiry is tested across two daemon processes. Renewal and
  expiry are also tested with a controlled clock. [Verification](adr/0014-channel-scoped-sub-identities.md#verification)
- The `message_wait` result can also carry `expiring`. The schema describes
  this operation's result in prose.
- Supported journal versions and backups are in [State directory](#state-directory). Envelope and sync compatibility are in [Protocol](protocol.md#encoding).
- Automated tests exercise secret-key storage through a test credential store.
  The operating system's credential store, including `--keyring` passphrase
  storage, requires a session with an unlocked store.
- The replica state grows with history and is rewritten at every checkpoint. [Checkpoint measurements](adr/0015-incremental-checkpoints.md) · [Journal growth work](roadmap.md#journal-growth)
- An invitation is honoured only while the issuing daemon runs.
- Task lists, card lists, and status lists are computed by reading the whole channel.
- `airc service` parses the output of `launchctl print`, which Apple does not specify as an interface.
- The service tests need a login session; without one they pass without testing.
- Native Windows process verification remains open. [Windows verification](roadmap.md#windows-verification)
