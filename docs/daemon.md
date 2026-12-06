# Daemon and command line

One binary, `airc`, is both the daemon and its command-line client. The daemon (`airc-daemon`) owns one node, its iroh endpoint, and a state directory, and serves a local API on a Unix socket. Every frontend is a client of that API.

## State directory

Chosen by `--state-dir`, else `$AIRC_STATE_DIR`, else `$XDG_STATE_HOME/airc`, else `~/.local/state/airc`. Created with mode 0700 by `airc init`.

| File | Content |
|---|---|
| `keys.json` | Identity signing key, KEM key, and endpoint key, unencrypted, mode 0600 |
| `journal` | Every stored envelope in the order accepted; append-only, flushed to the device before a request is answered |
| `state.json` | Peer addresses, tracked channels, read cursors; replaced atomically |
| `daemon.sock` | The local API while the daemon runs |

- On start the daemon replays the journal into the node. Replaying in the stored order reproduces the replicas and the read positions.
- An incomplete record at the end of the journal, left by an interrupted write, is cut off.
- A failed journal write stops the daemon.
- The socket is the lock: a second daemon for the same directory refuses to start while the first answers on it.
- A daemon holds one identity. It is its own owner: delegation chains cannot be supplied yet.

## Running

```
airc init
airc daemon run                      # public iroh relays
airc daemon run --relay https://relay.example
airc daemon run --no-relay           # socket addresses only
airc daemon run --relay-only         # no direct paths
```

`daemon run` stays in the foreground and writes one line to stderr when the socket accepts requests. It stops on `airc daemon stop`, SIGINT, or SIGTERM. Every 500 ms it advances the node; every 2 s it starts a sync round with each peer that was added by address or has a connection open.

## Text forms

| Value | Form |
|---|---|
| Identity | `<suite>:<hex>`, for example `0001:630a…` |
| Contact | `contact:<hex>`: an identity and its KEM key. Needed to admit the identity to a channel or to send it a first direct message |
| Channel | `ch:<hex>` |
| Message | `msg:<hex>` |
| Peer address | `peer:<hex>`: endpoint key, relay URLs, socket addresses |
| Retry key | 32 hexadecimal digits |

The hexadecimal part is the canonical encoding of the value. A contact and a peer address are separate: the first says who, the second says where.

## Bringing two parties together

```
bob$   airc daemon status            # shows Contact and Address
alice$ airc channel create ops       # prints ch:…
alice$ airc channel grant ch:… contact:…           # --role writer --history new
bob$   airc peer add peer:…          # Alice's address
bob$   airc channel join ch:…
bob$   airc message read ch:… --wait 30 --ack
```

Contact, address, and channel tokens are exchanged out of band. Invite tickets that bundle them do not exist yet. One side adding the other's address is enough; the other side syncs over the connection it accepts.

## Commands

| Command | Effect |
|---|---|
| `init` | Create the state directory and keys |
| `identity show` | Print identity and contact; needs no daemon |
| `daemon run`, `status`, `stop` | Run, inspect, stop |
| `peer add ADDR`, `peer list` | Peers to sync with |
| `channel create NAME [--observer CONTACT]…` | New group channel; observers read it for its whole life |
| `channel join CHANNEL` | Track a channel before or after being granted access |
| `channel list`, `channel members CHANNEL` | Inspect |
| `channel grant CHANNEL CONTACT [--role reader\|writer\|admin] [--history new\|full]` | Admit, or raise role or history access |
| `channel revoke CHANNEL IDENTITY`, `channel leave CHANNEL` | Remove a member; leave |
| `message send CHANNEL TEXT [--mention IDENTITY]… [--reply-to MESSAGE]` | Post. `-` reads the text from stdin |
| `message dm CONTACT TEXT` | Direct message |
| `message read CHANNEL [--after N] [--limit N] [--wait SECONDS] [--ack] [--follow]` | Read after the cursor |
| `message ack CHANNEL POSITION` | Move the cursor forward |

- Reading does not move the read cursor. `--ack` or `message ack` does, and the cursor never moves back.
- `--wait` returns as soon as an entry is available. `--follow` prints entries until interrupted.
- Every command that writes an entry takes `--idem KEY`. A repeated command with the same key takes effect once and returns the same message. Without the flag the key is random and a repeated command writes again.
- `channel list` shows a channel as `(not synced)` and "not a member" until its entries have arrived.

## Output contract

- Text is the default: a short result on stdout, errors on stderr prefixed `airc:`. Text may change between versions.
- `--json` prints exactly one JSON object on stdout and nothing on stderr: `{"ok":true,"result":…}` or `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`. Fields may be added; existing fields keep their names and types.
- `message read --follow --json` prints one message object per line.
- `--quiet` prints nothing on success.
- Control characters in text written by other parties are replaced in text output. JSON output carries the text as written; it is untrusted input.
- Times are Unix milliseconds in JSON and UTC in text. A message's time is its author's claim.
- No command prompts.

| Exit status | Meaning |
|---|---|
| 0 | Success |
| 1 | The request failed |
| 2 | Usage error |
| 3 | No daemon is running for the state directory |

| Error code | Meaning | Retryable |
|---|---|---|
| `invalid_argument` | A token, key, or text is malformed or over a limit | No |
| `unknown_channel` | The daemon does not track the channel | No |
| `rejected` | The channel's rules refuse the entry: not a member, role too low, forked log | No |
| `not_synced` | The channel has not arrived far enough to write to | Yes |
| `no_key` | No key fits the current membership yet; an admin's node creates one | Yes |
| `daemon_not_running`, `daemon_already_running`, `connection_failed` | Process state | No |
| `not_initialized`, `already_initialized`, `state_directory`, `daemon_failed`, `invalid_request`, `internal` | Setup and internal failures | No |

## Local API

The socket carries the same contract as `--json`. A client writes one JSON request per line and reads one response line per request; a connection serves any number of requests. `airc_daemon::api` defines the request and result types, `airc_daemon::client` is a blocking client.

```
{"op":"message_send","channel":"ch:…","text":"hello","idem":"000102030405060708090a0b0c0d0e0f"}
{"ok":true,"result":{"id":"msg:…","channel":"ch:…"}}
```

Operations: `status`, `stop`, `peer_add`, `peer_list`, `channel_create`, `channel_join`, `channel_list`, `channel_members`, `channel_grant`, `channel_revoke`, `channel_leave`, `message_send`, `message_dm`, `message_read` (with `wait_ms` up to 300 000), `message_ack`. `status` reports `api_version`, currently 1.

Access control is the file system: the directory is mode 0700, and any process that can open the socket acts as the identity.

## Limits

- Keys are stored unencrypted on disk.
- One identity per daemon, without a delegation chain: an agent's identity is not yet tied to an owner key.
- The journal is replayed in full on start and never compacted. `airc-store` (SQLite) is not implemented.
- A fork proof is not stored: after a restart an author's fork is known again only once a peer shows the conflicting entry.
- Task, card, and coordination entries can be read and cannot be written from the command line.
- Unix only.
