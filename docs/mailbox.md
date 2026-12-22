# Mailboxes and retention

A mailbox is an iroh peer that keeps signed envelopes for a group. Members can
send and receive through it during separate online sessions. The mailbox
holds an endpoint secret, a peer authentication key, and a SQLite journal.
Channel keys are wrapped to members and observers. A mailbox has no
application identity or KEM key.

## Run a mailbox

1. Start it in a dedicated directory with
   `airc --state-dir DIR mailbox run --channel CHANNEL --peer MEMBER_ADDR`.
   Use the member's address from `airc daemon status`. Repeat either flag
   for additional channels or peers. The mailbox prints its address when ready.
2. From an administrator's daemon, run `airc mailbox allow CHANNEL MAILBOX_ADDR`.
   Use `airc peer add MAILBOX_ADDR` on members that should dial it. A peer
   address is a route; the signed mailbox authorization controls data transfer.
3. Stop the mailbox through SIGINT or SIGTERM. It flushes its checkpoint
   and recovers its endpoint and stored history when restarted in the same
   directory. Keep using the configured peer addresses to find members. Restored channels absent from the run command are dormant.
   `airc --state-dir DIR mailbox status` shows the endpoint, the peer
   authentication key, whether the mailbox runs, and its storage, also
   while it runs. Unless a mailbox runs there, it creates the state
   directory and the keys it lacks.
4. `airc mailbox remove CHANNEL MAILBOX_ADDR` ends authorization. A concurrent
   removal wins over an authorization that did not acknowledge it. A returning
   mailbox can receive ACL updates that it missed while offline.

Mailbox peer connections prefer hybrid key exchange. Add
`--require-hybrid` to require `X25519MLKEM768` before exchanging entries.
[Peer transport](crypto.md#transport-keys)

## Sponsor a mailbox

1. On the mailbox machine, run `airc --state-dir DIR mailbox run --peer SPONSOR_ADDR`.
   Use the writer's daemon address for `SPONSOR_ADDR`. With no `--channel`
   flags, the mailbox learns its groups from configured sponsor peers.
   An explicit channel list limits which groups the mailbox serves.
2. From the writer's daemon, run `airc mailbox register CHANNEL MAILBOX_ADDR KEY`.
   Use the address and peer authentication key printed by `mailbox run`.
   A registration carries the first four direct addresses and relays.
   Members learn the registration through channel sync. For automatic
   dialing, a daemon uses relay URLs from its own relay configuration.
   An explicitly added address can supply a direct route. The registered
   key authenticates the mailbox without a manual pin. A conflicting
   explicit pin takes precedence.
3. Use `airc mailbox list` or **Settings → Mailboxes** to see registrations,
   sponsors, and connection state. To update the address or key for the
   same endpoint, run `airc mailbox register` again or select **Edit
   registration**. Use `airc mailbox retry CHANNEL MAILBOX_ADDR` or
   **Retry sync** to start a new sync with an active sponsored mailbox.
   Use `airc mailbox withdraw CHANNEL MAILBOX_ADDR` or **Withdraw sponsorship**
   to withdraw your sponsorship. A membership revocation ends the removed
   admission's registrations. An admin can use `airc mailbox remove CHANNEL MAILBOX_ADDR`
   or **Revoke authorization** in the desktop to disable the
   endpoint for the channel even if it has other sponsors.

The mailbox can store retained envelopes from before the sponsor's
admission. Members receive history under their own history access and
subscriptions. [Writer-sponsored mailboxes](adr/0068-writer-sponsored-mailboxes.md)

Transfers authorized by sponsorship require the registered key on the
connection that sends each datagram. If that connection closes before
delivery, a later sync can resume the transfer on a connection with
matching proof.

An active sponsor's registration shows that group's last sync, counts for
retained envelopes and ciphertext bytes, counts of envelopes accepted and
offered in the current and previous minute, and whether storage has stalled.
Storage counts are sampled at most once every 15 seconds per channel. The
daemon keeps the latest authenticated report in memory and labels it stale
after 20 seconds or when it loses the authenticated connection. Use
`airc mailbox list --json` for the report's structured fields. Host-wide
storage and process status are available on the mailbox host to the
operator of its state directory through `airc mailbox status`. Restart and
storage ceiling changes use the operator's ordinary service controls.

### Set up a mailbox over SSH

In the desktop client on macOS or Linux, open **Settings → Mailboxes → Set up
mailbox…** and choose **Linux service over SSH**. Enter an SSH host alias or
`user@host`, name the service, and select channels where the attached daemon
can sponsor a mailbox.
The remote Linux account needs a compatible `airc` on its executable search
path, a systemd user manager with lingering enabled, and ordinary SSH access
with a host key already trusted by OpenSSH.

The desktop starts `airc-mailbox-NAME.service` under the SSH account, with a
dedicated directory at `~/.local/state/airc-mailboxes/NAME`. The service
starts at boot and stays active after SSH disconnects. It uses the sponsoring
daemon's advertised relay if available, or a reachable direct address.
The desktop registers the returned endpoint and peer authentication key
through the attached daemon. With a relay, registration uses the sponsor
relay URLs the mailbox reports at startup. If none are connected, fix
relay reachability from the mailbox host, restart the service, and retry
setup. The remote host receives the sponsor's public peer address. The
sponsor's identity and channel keys stay on its daemon.

Setup reports any channel registrations that failed after the service
started. Retry with the same host and service name to reuse the service.
Use `systemctl --user status airc-mailbox-NAME.service` and
`journalctl --user -u airc-mailbox-NAME.service` on the host for service
diagnostics.

### Run a mailbox in Docker

Build the Linux mailbox image on the Docker engine that will run it. From
the source checkout on that host, run:

```sh
docker build -f scripts/mailbox/Dockerfile -t airc-mailbox:local .
```

In **Settings → Mailboxes → Set up mailbox…**, choose **Docker on this
computer** or **Docker over SSH**. For SSH, enter the host alias or
`user@host`. Enter the image and mailbox name, and choose the writer
channels to sponsor. Setup uses the image already on that host and
registers the mailbox when it connects to a relay advertised by the
sponsoring daemon. The relay must be reachable from the container.

For command-line setup, start a relay-only container, then run
`airc mailbox register CHANNEL MAILBOX_ADDR KEY` for each group using the
address and key printed by `docker logs airc-mailbox-office`:

```sh
docker run -d --name airc-mailbox-office --restart unless-stopped --init \
  --stop-timeout 30 --read-only --cap-drop ALL --security-opt no-new-privileges \
  --tmpfs /tmp:rw,noexec,nosuid,nodev,size=16m \
  --mount type=volume,source=airc-mailbox-office,target=/var/lib/airc-mailbox \
  airc-mailbox:local --peer SPONSOR_ADDR --relay RELAY_URL --relay-only
```

Run the same Docker commands on the SSH host for a remote mailbox.
Keep the named volume when replacing a container so it retains its
endpoint, key and history. The CLI example creates resources for manual
operation. Use a distinct name for desktop-managed setup.
[Docker mailbox decision](adr/0070-docker-mailboxes.md)

## Members that require peer authentication

A mailbox proves its peer authentication key in every connection, as a
daemon does. Members that run with `--require-peer-auth` exchange entries
with a mailbox authorized directly by an admin once they pin that key:

1. Run `airc --state-dir DIR mailbox status`. It writes when the directory
   lacks them: it creates the directory and the keys, as the first
   `mailbox run` would, so the key can be pinned before the mailbox first
   runs. `mailbox run` also prints the
   endpoint and the key when ready (`endpoint` and `peer_auth_key` with
   `--json`).
2. Hand the endpoint and the key to each member through a route the member
   already trusts. Each member runs `airc peer pin ENDPOINT KEY`.
3. `airc peer list` at the member reports the mailbox as `authenticated`.

The key is kept across restarts in `peer-auth.key`. The mailbox runs in
compatibility mode: it answers every dialer with its proof and has no
`--require-peer-auth` of its own. Mailbox authorization in the channel's
ACL decides what it stores and serves, and members verify every entry.
To replace the key, the mailbox operator stops the mailbox, removes
`peer-auth.key`, and starts it. Sponsors update their registrations with
the replacement key. Members with explicit pins update them separately.
[ADR 0007](adr/0007-keyless-mailbox.md#amendments) ·
[Peer authentication](daemon.md#peer-authentication)

## Push notifications

A mailbox can have the iPhone, iPad and Vision Pro application notified
while it is closed. Start it with `--push-gateway URL`, the address of the
[push gateway](../apple/push-gateway/README.md) of whoever signed the
application. Members need no setup: the application registers with every
mailbox of its group channels once the person turns notifications on.

When the mailbox stores an entry for a registered device and hears nothing
from it for six seconds, it posts the device's push handle to the gateway.
The notification says "New message". The mailbox asks once until it hears
from the device again. Muted channels and a person's own entries cause no
push. Reactions, statuses and attachment parts can cause one, since the
mailbox cannot tell them apart.

The gateway learns when a device is notified and the mailbox's address. It
learns no channel, sender or content. Registrations are kept in the
mailbox's journal: up to 1,024 devices and four for one identity. A failed
request is retried after 30 seconds, or after 15 minutes when the gateway
answered that Apple did not take it, then at growing intervals up to an hour. [Decision](adr/0095-content-free-push.md)

## Monitor storage

Add `--metrics-listen 127.0.0.1:9091` to `airc mailbox run` for a
Prometheus collector on the same machine. A systemd user service adds
this option to its existing `ExecStart`. In Docker, use a private
monitoring network shared with the collector, bind in the container with
`--metrics-listen 0.0.0.0:9091`, and leave that port unpublished. With a
collector elsewhere, restrict the monitoring network to it or use an
authenticated TLS proxy. The listener is off by default.

The exporter publishes the journal and write-ahead log size, configured
ceiling, and stall state. Storage gauges update after entries are
committed and every two seconds. The current stall start timestamp
appears only while stalled. The timestamp of the last commit containing
journal entries first appears after this process commits entries. Both
timestamps use Unix seconds. A restart starts a new measurement interval.

Use the [Prometheus example](../scripts/monitoring/prometheus.yml),
[alert rules](../scripts/monitoring/alerts.yml), and [mailbox Grafana
dashboard](../scripts/monitoring/grafana-mailbox.json). Pair the journal
ceiling alert with a filesystem free-space alert from the host. The
ceiling measures the journal and its write-ahead log.

## Storage ceiling

A mailbox stops storing new entries when its journal, with the write-ahead
log, holds `--max-storage BYTES`, 4 GiB by default. At the ceiling:

- Envelopes are refused for every group the mailbox serves, except ACL
  operations and retractions, which the mailbox recognizes from fields it
  sees without keys: an ACL operation can change what it serves, a
  retraction can shrink the journal. Peers keep the refused entries and
  offer them again in later sync rounds.
- The mailbox keeps serving authorized history and retaining fork proofs.
  It can still accept a [deletion proof](adr/0075-owner-channel-archive-and-deletion.md#peer-delivery-and-durable-backfill),
  stop serving the group's history, reclaim it and deliver the proof to
  returning holders after restart.
- The mailbox starts its own sync rounds every 30 s instead of every 2 s.
- A warning at `warn` level, on by default, says that storage reached its
  ceiling. `mailbox status` reports `stalled_since_ms`, the ceiling in
  `max_storage_bytes`, and the journal's size in `storage_bytes`.

The mailbox stores again once the journal holds less than nine tenths of
the ceiling, or after a restart with a higher `--max-storage`, and logs a
second warning when it resumes. Group deletion can shrink the journal.
Retractions remove bodies at the next checkpoint and compaction. They
seldom free a tenth of the ceiling, so in practice resuming is the
operator's step: restart the mailbox with a higher `--max-storage`. One ceiling covers
all groups of a mailbox: one group's writers can stall new entries of the
others. Run one mailbox per group, each with its own state directory, to
keep groups apart. The ceiling does not measure the volume's free space:
set it below what the volume can hold. A full volume fails a journal write,
which stops the mailbox; start it again once space is freed.
[ADR 0007](adr/0007-keyless-mailbox.md#amendments)

## Mailbox state directory

| File | Content |
|---|---|
| `endpoint.key` | Format version 1: one version byte and the 32-byte endpoint secret, in clear. Mode 0600 |
| `peer-auth.key` | Format version 1: one version byte and the peer authentication secret key of suite `0x0003`, in clear. Created by the first start of this build, or by `mailbox status` while no mailbox runs; a directory of an earlier build keeps its endpoint key. Mode 0600 |
| `mailbox-status.json` | Format version 1: the storage ceiling the mailbox runs with and since when it refuses new entries. Replaced atomically by the running mailbox at start and at each change. Mode 0600 |
| `journal.db` | The journal, as the daemon's, with its write-ahead log |
| `mailbox.lock` | Held while a mailbox runs, and briefly by `mailbox status` |

A file of another version is refused, and the mailbox does not start.

Mailbox endpoints may receive all stored sub-channel content. When a mailbox
answers a member, the usual subscription and history transfer filters apply.
Mobility, IP, timing, membership, and message sizes are visible to the
mailbox operator. The operator can retain old ciphertext and omit or delay
replies. Members independently verify all entries, ACL operations, and forks.

A mailbox reads the target of a retraction from the envelope header. It
checks the retractor's authority against the membership, discards the
target's body, and keeps its signed header, as members do. An honest
mailbox therefore stops serving retracted content; a dishonest one can keep
it. [Edits and retractions](protocol.md#edits-and-retractions)

## Choose how much a replica keeps

`airc channel retain CHANNEL --since-ms TIME`, with `TIME` in Unix
milliseconds or RFC 3339 (`2026-12-08T18:00:00Z`), selects the latest
known valid key epoch at or before the requested time. The replica keeps that
whole epoch and newer epochs. If the channel has no known epoch at or before
the requested time, all known content epochs are eligible. An active epoch
can span more time than requested. Epoch dates are signed, author-supplied
timestamps. `airc channel retention CHANNEL` reports the requested cutoff and
its effective epoch timestamp.

The command can run before joining a group, so peers can use the cutoff in
the first catch-up round. Set `--all` to keep all available history. Catch-up
then fills gaps from peers that still have those envelopes. A mailbox
always retains everything.

All ACL entries, epoch deliveries, encrypted control entries, and fork
proofs are retained. When a replica discards an already-held content envelope,
it preserves the entry's ID and log position for cursor, chain, and retry
continuity. A peer that holds both signed envelopes can furnish a fork proof.
The compacted replica alone cannot prove a fork from a discarded signature.
Changing the cutoff affects which ciphertext is kept and advertised.
The recipient's possession of the corresponding epoch key determines what
it can read.

Use `airc message fetch CHANNEL MESSAGE` to request a specific older message
from a known peer. A readable answer has position zero and does not advance
a cursor or enter durable history.

## Sending

A mailbox has at most 64 datagram sends in flight; further datagrams wait
in order for a free place. A daemon starts every send at once. Each send is
bounded by 30 seconds: a dial takes at most 20 seconds to connect and
authenticate the peer, and the rest is for writing. A datagram still waiting at shutdown is dropped; the
next sync exchange repairs it.

## Checkpoints

A daemon and a mailbox write a SQLite checkpoint when the tail including
the current event reaches 256 records or one sixteenth of the entries held,
whichever is more. The driver commits the event directly in that checkpoint.
If SQLite rolls back the transaction, the previous checkpoint and tail
remain intact. The driver stops before sending.
Both also checkpoint when a retention cutoff changes or the node asks for
compaction, so that pruned entries leave the journal. One driver,
`airc_runtime::driver`, records and sends for both.
[Interval and measurements](adr/0015-incremental-checkpoints.md#checkpoint-interval)

- A checkpoint holds the verified replica indexes, held signed envelopes,
  and local policies. The indexes and policies are one value, compressed
  with zstd where that saves an eighth of it and stored as given otherwise.
  Each envelope is a row keyed by its envelope ID, written when the
  entry is added and again when retention prunes it or it is fetched again.
  Since checkpoint version 19 the row also holds the entry's index in its
  replica's arrival order, and the value only each replica's number of
  entries.
  The ancestry of ACL operations is not stored: restoring the checkpoint
  derives it from the operations.
- SQLite replaces the value, writes the changed rows, and clears the
  journal tail in one transaction.
- At startup the node unwraps local keys from the checkpoint's ACL
  deliveries and replays the later tail.
- A checkpoint contains ciphertext and no secret or decrypted content key.
  Version 15 also keeps group lifecycle receipts, authority evidence and
  the pending archive that still needs history. Earlier checkpoints remain
  readable.

After each checkpoint the journal attempts compaction: it reclaims free
SQLite pages and truncates the write-ahead log. The attempt runs on a thread
of its own; an append or checkpoint that comes during it waits for it to
end. A compaction attempt does not wait for SQLite locks. A failure leaves the committed checkpoint
available, is logged at `warn`, and is retried on a flush at least five
seconds later. A mailbox makes one final attempt at shutdown, after its
last checkpoint, then closes its endpoint. `AIRC_LOG` sets the diagnostic level, or a level per target
(`iroh=warn,airc_net=debug`), and defaults to `warn`.
[Syntax](daemon.md#running) The daemon and mailbox open journals through the same upgrade path.
[Supported journal versions and backups](daemon.md#state-directory)
