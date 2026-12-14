# Desktop settings file

[Desktop guide](gui.md) · [Settings window](gui.md#settings-window) · [Daemon settings](daemon.md#settings)

AiRC keeps `gui.yaml` in the [settings directory](daemon.md#settings).
The client reads it before opening the window. A read error stops startup
and prints the reason to stderr. See [Version checks](#version-checks).

Changing a device preference saves it immediately. Closing the window
saves its size if it changed. AiRC skips the size of a maximized or
full-screen window.

When an SSH connection opens or its channel list changes, AiRC checks
missing channels associated with that connection's countdowns and handled
mute imports. Only a confirmed deletion from the pinned daemon clears those
records. Other identities keep their countdowns and import history. Shared
legacy rules stay in the file for other connections.

## Window, preferences and typography

The example shows the default window and text settings. It includes the
optional `update_check` with daily checks enabled. AiRC leaves this field
out until you answer the [update question](gui.md#update-check).

```yaml
version: 16
window:
  width: 1180     # points, minimum 650
  height: 780     # points, minimum 480
preferences:
  clock: 24-hour  # or 12-hour
  send: enter     # or command-enter for Command/Ctrl+Enter
  pictures: true  # false shows initials and downloads no pictures
  quick_reactions: ["👀", "👍"]  # up to three distinct emoji, in toolbar order
  do_not_disturb: false          # true shows no desktop notifications
  notification_content: full     # or generic for "New message" only
  update_check: true             # check for new releases daily, absent until answered
  accent: "#454b83"              # Lavender. Quote custom hex colours.
typography:
  font: lato          # or ubuntu, egui's own face
  size: 15.0          # message text in points, 10 to 28
  line_height: 1.45   # baseline distance as a multiple of the size, 1 to 2
  paragraph_gap: 0.5  # space between paragraphs, in lines, 0 to 2
  message_gap: 8.0    # points between messages of one author, 0 to 32
  group_gap: 14.0     # points above an author's first message, 0 to 48
```

If `accent` is absent, AiRC uses Lavender (`"#454b83"`). The other swatches
use `mint`, `blue`, `purple`, `pink`, `red`, `orange`, `yellow`, `green` and
`graphite`. Use `system` to follow macOS or a quoted `"#rrggbb"` value to
choose a custom colour.

## GitHub CLI

[Settings → Integrations](gui-messages.md#github-previews) stores the optional
absolute path in `github.executable`. Without it AiRC searches absolute
directories on `PATH` and common install directories, including Homebrew.
`github.repositories` stores each allowed github.com repository with
the AiRC identity and daemon location. Both fields default to empty.
Credentials, cached source and GitHub responses stay out of this file.

## Typography

- Message text is set in Lato 2 (SIL Open Font License 1.1), bundled in
  `crates/gui/assets/fonts`. Glyphs it lacks, such as emoji and some symbols,
  come from egui's fonts. Code, keys, and hashes stay in egui's monospaced
  face. Lato uses semibold for strong emphasis and bold for author
  names, headings and table headers. Inline code has a lightly shaded
  background. Common measurements such as `100 ms` wrap together in prose.
- In the docked thread side pane, messages use all the space left after
  the avatar column, insets and any card padding. In the main timeline
  and floating thread window, text wraps at 90% of that space.
  The hover actions straddle the row's top edge. On a row without an
  author line they can cover the end of its first line.
- The sizes of names, times, headings, code, and the text of controls are
  fixed multiples of `size`. The multiples are the constants of
  `typography.rs`.
- A value outside its range is brought to the nearest bound. An unknown key
  or font stops startup.
- The values are read at start. The settings window does not edit them.

## Connections, mutes and countdowns

AiRC also writes the following top-level fields as needed. The example
uses placeholders for keys, channel tokens and message references.

- [Saved connections](gui-connections.md#switch-daemons) belong to the launcher.
- [Legacy mutes](gui.md#import-legacy-mutes) stay in `muted`. The client records
  which rules each daemon and identity handled in `mute_imports`.
- [Countdowns](gui.md#countdowns) started here are stored separately for
  the local daemon and for each pinned SSH identity.
- The local daemon records group tombstones in `deleted_local_channels`.
  It removes those groups' local countdowns, global legacy mute rules, and
  local records of handled mutes. The desktop applies the tombstones to
  running countdowns and new saves. SSH countdowns and records of handled
  mutes retain their target scope.

```yaml
daemon_directories:   # recently selected local state directories, omitted when empty
  - /Users/me/agents/one
ssh_connections:      # saved SSH daemons, omitted when empty
  - name: build host
    host: me@build.example.org   # OpenSSH host alias or user@host
    socket: /home/me/.local/state/airc/daemon.sock
    identity: "0001:PUBLIC_KEY"  # pinned primary identity of the remote daemon
muted:                # legacy desktop mute fallback, omitted when empty
  - channel: ch:CHANNEL          # a channel and its sub-channels
  - channel: ch:CHANNEL
    sub: SUBCHANNEL              # one sub-channel, by announcement token
mute_imports:         # legacy rules handled for a selected daemon and identity
  - target:
      location:
        kind: ssh
        host: me@build.example.org
        socket: /home/me/.local/state/airc/daemon.sock
      identity: "0001:PUBLIC_KEY"
    handled:
      - channel: ch:CHANNEL
update_checked_ms: 1785000000000  # when the update check last answered, omitted before
countdowns:           # local daemon's running countdowns, omitted when empty
  - at_ms: 1797000000000         # when it ends, Unix milliseconds
    text: "@Ann stand-up"        # its text, omitted when empty
    channel: ch:CHANNEL          # its message, both omitted for a countdown that was not sent
    message: MESSAGE
remote_countdowns:    # each SSH daemon's running countdowns, by pinned identity
  "0001:PUBLIC_KEY":
    - at_ms: 1797000060000
      text: Deploy
deleted_local_channels:
  - ch:GROUP_DELETED
deleted_remote_channels:
  "REMOTE_IDENTITY":
    - ch:REMOTE_GROUP_DELETED
```

## Version checks

| File version | Startup behaviour |
|---|---|
| Current (16) | Reads it. An unknown key stops the client. |
| Older (1–15) | Fills in the defaults of added settings. At launch it saves the original bytes as `gui.yaml.vN`, where N is the old version, and writes the current version. |
| A newer version | Stops with a message naming the file and version. A running client also refuses to replace a newer file when saving. |
| Missing, zero or non-integer version | Stops with a message on stderr. |

Give an older build a separate `--state-dir` to keep its settings independent.

## Upgrade history

Each upgrade keeps the original file as `gui.yaml.vN`, where N is the
version before the upgrade. New fields take their defaults.

| Version | Change |
|---|---|
| 16 | Add optional GitHub CLI path and per-repository preview permissions. No repository is enabled by the upgrade. |
| 15 | Remember confirmed remote deletions by pinned SSH identity. Earlier files start with no remote tombstones. |
| 14 | Record local group tombstones and remove the deleted groups' local countdowns and legacy mute records. |
| 13 | Track handled legacy notification mutes by daemon location and identity. Keep the version 12 rules as a local fallback. Upgrading sends no rules. |
| 12 | Store `remote_countdowns` by pinned SSH identity. Version 11 had no daemon identity, so its countdowns stay in the local list. |
| 11 | Keep running `countdowns` started in this client. |
| 10 | Add `preferences.accent` (originally `mint`). Drop `typography.measure` because rows wrap to a fraction of the available width. |
| 9 | Add `preferences.notification_content` (default `full`). |
| 8 | Add `preferences.update_check` and `update_checked_ms`. |
| 7 | Add `preferences.do_not_disturb` and `muted`. |
| 6 | Save named `ssh_connections` with a remote socket and pinned identity. |
| 5 | Keep recent local state directories in `daemon_directories`. |
| 4 | Add `preferences.quick_reactions`. |

When changing the format, add a step to `Settings::UPGRADES` in
[settings.rs](../crates/gui/src/settings.rs) and test the upgrade from the
previous version. A rename or removal needs a transformation. A new field
with a default needs an empty step. [Versioned upgrades](adr/0017-versioned-upgrades.md)
