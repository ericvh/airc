# Desktop connections

[Desktop guide](gui.md) · [First setup](setup.md) · [Daemon reference](daemon.md)

Click the toolbar status button to open **Settings → Daemon** and retry
the connection. The button names the daemon, shows **This Mac** or **SSH**,
and reports **Connected**, **Connecting…**, **Stopped** (local daemon
unresponsive) or **Unreachable** (SSH daemon unresponsive).

| Task | Open under **Settings → Connections** |
|---|---|
| Use another identity or machine | [Other daemons](#switch-daemons) or [Add SSH connection…](#connect-over-ssh) |
| Connect two daemons for sync | [Peers](#pair-with-a-peer) |
| Store messages for offline members | [Mailboxes](#mailboxes) |
| Check the build, start the service or back up state | [Daemon](#local-daemon) |
| Change routes, discovery or the advertised name | [Network](#network) |

## Switch daemons

Right-click the toolbar status button or press Command/Ctrl+Shift+D for
recent local and SSH daemons. For the full list, open **Other daemons**.
It shows the current connection, local daemons that answer, recent state
directories and saved SSH connections. Select a row to attach.

- **Refresh list** repeats [local discovery](daemon.md#local-daemon-discovery).
  A long list scrolls inside its card.
- **Open state folder…** accepts a path or a folder from **Choose…**.
  Check whether the folder holds an identity and whether the daemon runs
  before selecting **Attach**.
- **Default** is the launcher's state directory. Other local daemons use
  the folder name. An SSH daemon uses the connection name.

You act as the selected daemon's identity alongside its agents. Both
daemons can keep running. Unsent drafts stay in this window with their
original connection and identity. Relaunching opens the original launch
directory.

## Connect over SSH

On macOS and Linux, verify ordinary SSH access first. AiRC uses batch
authentication and the host key OpenSSH already trusts.

1. In **Other daemons → Add SSH connection…**, enter a connection name
   and an OpenSSH host alias or `user@host`. Choose **Continue**.
2. AiRC uses the only daemon it finds or asks you to select one. To skip
   discovery, enter the absolute path to `daemon.sock` under **Advanced**.
   A stopped daemon in a non-default directory may be absent from the list.
3. Compare the displayed identity, grouped in fours, with **Identity** on
   the remote daemon's **Status**. Choose **Connect over SSH**. AiRC
   saves the connection and pinned primary identity under `ssh_connections`
   in the launcher's [`gui.yaml`](gui-settings.md).

Discovery runs a read-only script via `sh -s`. It checks the remote user's
[daemon registry](daemon.md#local-daemon-discovery), then the default
macOS and other Unix socket paths. The remote search path need not
include `airc`.

SSH forwards the remote socket to a private temporary Unix socket. Every
API connection checks the pinned identity before regular requests. A
mismatch leaves the current workspace selected. The remote workspace uses
the launcher's preferences and shows the remote daemon's status. If the
daemon stops answering, use **Retry** or **Edit connection**. Service
and network controls apply to local daemons.

## Pair with a peer

Use **Copy address** on one daemon. On the other, choose **Peers → Add
peer…**, paste the address and choose **Add peer**. AiRC saves the
direct routes and starts syncing. A malformed address, one without a
direct route or the daemon's own address disables **Add peer**. The
field explains why.

**Peers** shows the connected count and each peer's daemon ID, name,
build and protocol versions. A shared channel card supplies the name
when available. Other names carry **advertised, unverified** or **from
a token, unverified**. Without a release advertisement, AiRC shows the
sync version observed in traffic when available.

| State | What the row shows |
|---|---|
| Unreachable | Time without a working route. Hover for the reason. **Retry** adds the saved address again. |
| Waiting | Time since pairing |
| Connected | Saved direct address |
| Offline | Time of the last connection |

Recent update warnings appear first, including those for disconnected
peers. Unreachable peers precede waiting peers. Older daemons without
detailed states show only Connected or Offline. [`airc peer list`](daemon.md#running)

## Mailboxes

On macOS and Linux desktops, **Set up mailbox…** under **Mailboxes**
starts a keyless mailbox and registers it for the selected writer
channels. Choose a Linux service over SSH, Docker on this computer, or
Docker over SSH. [SSH mailbox setup](mailbox.md#set-up-a-mailbox-over-ssh) ·
[Docker mailbox setup](mailbox.md#run-a-mailbox-in-docker)

Each row represents one sponsorship and names the mailbox ID (with a copy
button), channel, sponsor and sponsor identity. The status is **Connected**,
**Offline**, **Storage full** or **Revoked**.

- The active sponsor sees authenticated statistics for retained envelopes,
  ciphertext size, envelopes received and offered this minute and last,
  report arrival and the last processed sync summary. **Stale report**
  indicates an old report or no matching live connection.
- The sponsor's menu offers **Retry sync**, **Edit registration…** and
  **Withdraw sponsorship…**. A channel admin can **Revoke authorization…**.

## Local daemon

**Daemon** shows the name, state and peer count, for example
**Default · Running · 1 of 4 peers connected**. The pane lists channels, relays
and API version. **Daemon build** indicates when the build is unknown. Copy
controls cover the daemon ID (network endpoint key), state directory,
log and command. Find the participant's keys under **Identity**.

When the state directory has no `keys.json`, AiRC opens this pane at
launch. Choose a suite and either the state directory or the credential
store for the secret keys. Setup runs `airc init`. Create passphrase-protected
keys from the [command line](daemon.md#keys-at-rest).

On macOS, setup then runs `airc service start`. On other platforms,
start the daemon with `airc daemon run`. The client can create the identity,
show status and edit settings there.

### Inspect activity

Choose **Settings → Connections → Daemon activity** or **Inspect activity**
in the **Daemon** pane. The sidebar entry stays visible while offline.
Connect to a daemon to see its activity. Select **Daemon** above the grid
to return to its controls.
The inspector refreshes [recent observations](daemon.md#daemon-activity)
while the pane is open. Closing it leaves the journal and read positions unchanged.

| View | Each square represents |
|---|---|
| Messages | An envelope in the primary identity’s open message view when recorded. Uncached attachment pieces appear only in Journal. Select it to request current local context, subject to ignores, retention and retraction. Some kinds, including reactions, have no timeline text. |
| Journal | One committed node record. Links connect envelopes to messages and the datagram that triggered processing when still available. |
| Queue | An outbound packet awaiting local completion, including connection setup and writes. The oldest attempts appear first per endpoint. Select a surplus count to expand the lane. |
| Peer exchange | **All peers** shows traffic and pending sends by endpoint. Select a peer for its receive and send lanes, then select a count to expand a long lane. |

The legend counts each category across all pages of the current view at
the selected time. In **Messages**, **Chat**, **Status** and **Forward**
have separate counts. Each status update counts once, including a clear.
Click a category to show only that category. Shift-click to add or hide
categories. For example, Shift-click **Status** while **All** is selected
to hide status updates. Click **All** or the only selected category to
reset the filter.

The grid, total and activity strip follow the filter. The legend keeps
the counts for hidden categories. Selecting a peer or expanding a lane
limits the counts to that peer or lane. Switching tabs or following a
link to another view clears the filter.

**Auto size** uses up to 84 large or 180 compact blocks. The newest
entries replace older ones on screen. Use the page arrows for older entries.
Selecting a message or journal block holds its page while new entries arrive. Choose the newer
count or **Latest** to follow again. The daemon and desktop each keep a
bounded capture. When a selected event expires it can no longer be inspected.

Choose **Colour by** to see age, size, outcome or another observation
available in the current view. Hover or focus a square for its value.
Queue pressure shows pending sends at the cursor, the oldest send and
local completion times for the selected interval. The sample excludes
unfinished or failed sends and durations across clock reversals. A
capture that has rolled over can omit old pending sends. **Problems
only** includes failed or cancelled sends and pending attempts above the
selected age threshold.

The strip offers the last 30 seconds, five minutes, or the available
capture. Queue shows submissions. Select an earlier time or pause to
inspect that moment. Step between observations with **Previous event**
and **Next event**. Play advances towards the live cursor. Select the
rightmost bar or focus the strip and press Enter to go straight there.

**Save snapshot…** previews the selected interval and saves a private,
versioned file. It replaces identifiers with file-local aliases and omits
message content and free-form metadata. Timing, sizes and relationships
can still identify a session. **Open snapshot…** plays it locally without
asking a daemon for messages or metadata.

A short send can finish between refreshes. Select it in **Peer exchange** and choose
**Before send** to see it in the queue. Selecting a packet pauses the
display while capture continues. Once its completion arrives, **Follow send**
shows the outcome in **Peer exchange**. A send older than the capture window
is no longer visible, even if still pending.

An inbound datagram can link to several journal records. A journal
record can also link to observed local attempts to send that envelope.
**Traffic by frame category** shows receive and submit rates and, for a
covered interval, how many received datagrams have an observed local
commit. **Participant activity** shows a bounded sample of visible
chat, status and task observations by channel and participant. It shows
status repeats, clears and expiry at the cursor and labels incomplete
task pairs. Participant summaries are omitted from saved snapshots.

### Back up state

**Back up…** in the local **Daemon** pane writes a private copy through
`airc daemon backup`, with the daemon running or stopped. Choose an
empty folder. The pane reports the completed copy or a failed attempt
that may have left a partial copy. [Backup and restore](daemon.md#backup-and-restore)

### Manage the macOS service

The [service](daemon.md#service-macos) controls show whether the daemon
starts at login. **Stop…** asks for confirmation and explains what stops.

| Action | Command and effect |
|---|---|
| **Start** with no saved service | `airc service start` registers the daemon for login. |
| **Start** a stopped service | `airc service restart` reuses the saved command, launch options and login setting. |
| **Restart** a service | `airc service restart` |
| **Restart** a daemon started outside the service | `airc daemon stop` then `airc service start`. The new service loses the previous launch options. |
| **Stop…** | `airc daemon stop`. A registered service starts again at the next login. |
| **Also stop starting at login** | `airc service stop` also unregisters the service. |

If the program of a foreground daemon changes, **Restart needed**
(`restart_needed`) names the file and new version and offers **Restart now**.
The pane also shows any [newer release](gui.md#update-check).

Before the window starts, restarts, or registers a daemon it runs
[`airc daemon check`](daemon.md#running). When the check fails, a running
daemon is left running and the window shows why. The check cannot test
operations that need secret keys. If the service then fails to start,
for example because a passphrase file is missing, the daemon stays
stopped and the window shows why.

On macOS a client built from source also checks for an update at launch
and before **Start** or **Restart**. If the saved service points to
`~/.local/bin/airc`, AiRC can replace that file with the `airc` beside
`airc-gui`. The command must report the same full build version as the
client, pass `daemon check` for this state folder and be at least as
recent as the installed release. This uses the [same install lock and
atomic replacement](#how-the-macos-bundle-installs-the-command) as the
bundle. The source build leaves symbolic links and other service paths
alone. A running service picks up the replacement automatically. A
stopped service stays stopped until started.

If the registered executable no longer exists, **Start** registers the
service again with `airc service stop` followed by `airc service start`.
This discards the previous service options.

## Network

**Network** edits [`daemon.yaml`](daemon.md#settings) for a local daemon.

- **Routing** sets direct paths and relays. Choose **Public**, **None** or
  **Custom** with one URL per line. **Maximum retry delay** caps
  [automatic retries](daemon.md#peer-retries) for disconnected peers.
  It defaults to 60 seconds and accepts values of at least 2 seconds.
- **Discovery** controls local-network discovery, saved peer address
  sharing, the DNS discovery zone and **Advertise my name**. Enabling
  [`advertise_name`](adr/0036-advertised-peer-names.md) sends the profile
  name to every endpoint that connects.

The form identifies invalid settings, such as a malformed relay URL or
disabling both relays and direct paths, and blocks saving. Settings
overridden by the launch command show its values and cannot be edited.
AiRC reads `run_options` and `program` from `airc service info` and applies
`airc_state::settings::Daemon::apply_relay_flags` as `airc daemon run` does.
It does not parse the service definition.

On macOS, **Save and restart** writes the file and restarts or starts
the daemon. **Save only** defers changes until the next start. **Discard**
returns to the saved file. On other platforms use **Save**.

After **Save only** while the daemon runs, and whenever the relays a
service's daemon reports differ from those it would start with,
**Daemon** reads **restart required** and **Network** shows **Restart now**.

Closing the window or choosing another daemon while **Network** has
unsaved changes asks whether to save them, discard them, or keep
editing.

## How AiRC finds the command

Without `airc`, setup and service controls can only display information.

- In a bundle, AiRC uses `~/.local/bin/airc` if it matches the bundled
  command byte for byte. Otherwise it uses the bundled command.
- Outside a bundle, AiRC looks beside its executable, then in
  `~/.local/bin`, `$PATH`, `~/.cargo/bin`, `/opt/homebrew/bin` and
  `/usr/local/bin`, in that order.

Setup and service actions run child processes with `--json --no-input`
and any `--state-dir` passed to the client. After 120 seconds AiRC stops
the command and reports failure. The exception is `airc init --credential-store`,
which can wait for a Keychain or Secret Service prompt. Interrupting it
could leave a credential without `keys.json`. A helper that inherits and
keeps the output pipes open can delay setup indefinitely.

### How the macOS bundle installs the command

Before starting or restarting a daemon, the bundle installs its command at
`~/.local/bin/airc` and runs the installed copy. This keeps the service
path stable if the app moves. AiRC also checks at launch if the service
names that path, even if stopped. A running service's
[program check](adr/0032-daemon-follows-installed-program.md) restarts it
on replacement. AiRC leaves the shell search path unchanged.

- Identical files need no copy. AiRC compares `--version` with a 10-second
  timeout. It keeps and runs a newer installed build to preserve journal
  compatibility. It can replace a file from another source, including a
  file that reports no version.
- AiRC holds `~/.local/bin/.airc.lock` across comparison and replacement.
  The lock file stays in place so concurrent installers use the same lock.
  Installation removes partial `.airc.PID.N` files with decimal PID and N,
  leaves other files alone and replaces the command in one rename. The new
  copy carries no extended attributes.
