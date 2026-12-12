# Desktop client

A step-by-step setup with screenshots is in [setup.md](setup.md).

Run `cargo run -p airc-gui -- --state-dir DIR` with an initialized, running
daemon built from the same revision. Without `--state-dir`, the GUI uses the daemon's
[normal state directory](daemon.md). It retries the local socket automatically.
The toolbar's status button names the attached daemon, where it runs
(**This Mac** or **SSH**), and its state: **Connected**, **Connecting…**,
**Stopped** for a local daemon that does not answer, or **Unreachable** for
an SSH daemon that does not. It opens the
[settings window](#settings-window) at **Daemon** and retries the socket.
**Other daemons** in that window switches the workspace to another daemon.
On macOS the window has no title bar: its controls sit at the toolbar's left
edge, and dragging or double-clicking the empty toolbar moves or zooms the
window.

## Settings

The client keeps its settings in `gui.yaml` in the
[settings directory](daemon.md#settings). It writes the file when the window
closes with another size than the file holds. The size of a maximized or
full-screen window is not recorded. A file it cannot read stops the client
with a message on stderr; a file of another version is handled as
[Versions of `gui.yaml`](#versions-of-guiyaml) describes. It also writes
the file when a preference changes in the
[settings window](#settings-window).

```yaml
version: 14
window:
  width: 1180     # points; at least 650
  height: 780     # points; at least 480
preferences:
  clock: 24-hour  # or 12-hour
  send: enter     # or command-enter: Command/Ctrl+Enter sends
  pictures: true  # false shows initials and downloads no pictures
  quick_reactions: ["👀", "👍"]  # up to three distinct emoji, in toolbar order
  do_not_disturb: false          # true shows no desktop notifications
  notification_content: full     # or generic: "New message", no author, conversation, or text
  update_check: true             # check for new releases daily; absent until asked
  accent: mint                   # blue, purple, pink, red, orange, yellow, green, graphite, system, or "#rrggbb"
typography:
  font: lato          # or ubuntu, egui's own face
  size: 15.0          # message text in points, 10 to 28
  line_height: 1.45   # baseline distance as a multiple of the size, 1 to 2
  paragraph_gap: 0.5  # space between paragraphs, in lines, 0 to 2
  message_gap: 8.0    # points between messages of one author, 0 to 32
  group_gap: 14.0     # points above an author's first message, 0 to 48
daemon_directories:   # recently selected local state directories; omitted when empty
  - /Users/me/agents/one
ssh_connections:      # saved SSH daemons; omitted when empty
  - name: build host
    host: me@build.example.org   # OpenSSH host alias or user@host
    socket: /home/me/.local/state/airc/daemon.sock
    identity: "0001:PUBLIC_KEY"  # pinned primary identity of the remote daemon
muted:                # legacy desktop mute fallback; omitted when empty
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
update_checked_ms: 1785000000000  # when the update check last answered; omitted before
countdowns:           # local daemon's running countdowns; omitted when empty
  - at_ms: 1797000000000         # when it ends, Unix milliseconds
    text: "@Ann stand-up"        # its text; omitted when empty
    channel: ch:CHANNEL          # its message; both omitted for a countdown that was not sent
    message: MESSAGE
remote_countdowns:    # each SSH daemon's running countdowns, by pinned identity
  "0001:PUBLIC_KEY":
    - at_ms: 1797000060000
      text: Deploy
```

### Typography

- Message text is set in Lato 2 (SIL Open Font License 1.1), bundled in
  `crates/gui/assets/fonts`. Glyphs it lacks, such as emoji and some symbols,
  come from egui's fonts. Code, keys, and hashes stay in egui's monospaced
  face.
- Every row of a conversation wraps at 90% of its usable width: the pane
  less the avatar column, the insets, and, for a card, the card's padding.
  The remaining 10% stays clear at the right. The hover actions straddle
  the row's top edge; on a row without an author line they can cover the
  end of its first line.
- The sizes of names, times, headings, code, and the text of controls are
  fixed multiples of `size`. The multiples are the constants of
  `typography.rs`.
- A value outside its range is brought to the nearest bound. An unknown key
  or font stops the client, like the rest of the file.
- The values are read at start. The settings window does not edit them.

### Versions of `gui.yaml`

The client checks `gui.yaml` before opening its window.

| The file states | The client |
|---|---|
| Its own version | Reads it. An unknown key stops the client. |
| An older version, back to 1 | Fills in the defaults of added settings. At launch it saves the original bytes as `gui.yaml.vN`, where N is the old version, and writes the current version. |
| A newer version | Stops with a message naming the file and version. A running client also refuses to replace a newer file when saving. |
| No version, or a version that is not an integer | Stops with a message on stderr. |

- Version 14 records local group tombstones in `deleted_local_channels`.
  The daemon removes those groups' local countdowns and legacy mute rules.
  The desktop applies the markers to running countdowns and to new saves.
  SSH countdowns and their mute import records keep their own target scope.
  A legacy mute shared by all desktop connections is removed when its group
  is deleted locally. The version 13 upgrade copy is kept as `gui.yaml.v13`.

- Version 13 remembers handled legacy notification mutes by daemon location
  and identity. Version 12 keeps its original `muted` rules as local fallback
  and is backed up as `gui.yaml.v12`. The upgrade itself sends no rules.
- Version 12 added `remote_countdowns` by pinned SSH daemon identity.
  Version 11 kept no daemon identity with its countdowns. The upgrade
  preserves those records in the local list and keeps the original file
  as `gui.yaml.v11`.
- Version 11 added `countdowns`, the countdowns started in this client
  that have not ended. Version 10 is upgraded without key changes and kept
  as `gui.yaml.v10`.
- Version 10 added `preferences.accent`, `mint` by default, and removed
  `typography.measure`: rows wrap at a share of the pane's width. The
  upgrade from version 9 drops the key and keeps the file as `gui.yaml.v9`.
- Version 9 added `preferences.notification_content`, `full` by default.
  Version 8 is upgraded without key changes and kept as `gui.yaml.v8`.
- Version 8 added `preferences.update_check`, absent until the question
  is answered, and `update_checked_ms`. Version 7 is upgraded without key
  changes and kept as `gui.yaml.v7`.
- Version 7 added `preferences.do_not_disturb` and `muted`.
- Version 6 added `ssh_connections`, named targets with a remote socket and pinned identity.
- Version 5 added `daemon_directories`, the recently selected local state directories.
- Version 4 added `preferences.quick_reactions`.
- Give an older build a separate `--state-dir` to keep its settings independent.
- A version that renames or removes a key adds a step to
  `Settings::UPGRADES` in `crates/gui/src/settings.rs`; a version that only
  adds a key with a default adds an empty step.

## macOS application and disk image

```sh
scripts/package-macos.sh                     # ad hoc signatures
scripts/package-macos.sh --sign              # Developer ID, notarized when credentials are set
```

- The script builds the release client and command and writes to
  `target/macos`: `AiRC.app`, `AiRC-VERSION-macos-aarch64.dmg`, and
  `airc-VERSION-macos-aarch64.zip`, which holds the command alone. It needs
  Xcode's command line tools and Python 3; nothing is installed with Cargo.
- The bundle is assembled from `scripts/macos/Info.plist.in`. It holds the
  client as `Contents/MacOS/airc-gui` and, beside it, the `airc` command,
  which the [settings window](#settings-window) installs at `~/.local/bin/airc`.
  The client is not named `AiRC`: on a case-insensitive volume that is the
  same file as `airc`.
- Packaging requires an Apple silicon Mac and the `aarch64-apple-darwin`
  Rust target. The deployment target and `LSMinimumSystemVersion` are
  macOS 11.0.
- Without `--sign`, every program has an ad hoc signature, and other machines
  block the first launch of a downloaded copy; see
  [Opening an unsigned build](#opening-an-unsigned-build). `--sign` signs the command, the bundle, and
  the image with the hardened runtime and a secure timestamp, using
  `AIRC_SIGNING_IDENTITY` or else the keychain's first "Developer ID
  Application" identity. The programs need no entitlements.
- With `--sign`, `notarytool` notarizes when `APPLE_KEYCHAIN_PROFILE`, or
  `APPLE_API_KEY`, `APPLE_API_ISSUER`, and `APPLE_API_KEY_PATH`, or
  `APPLE_ID`, `APPLE_PASSWORD`, and `APPLE_TEAM_ID` are set. The app is
  notarized and stapled before the image is made, so a copy dragged to
  `/Applications` opens offline; then the image is notarized and stapled,
  and the zip is notarized. A rejection prints Apple's log. Stapling and
  its validation are retried. `spctl` assesses the image and the app on it.
- The image's window shows `README.txt` under the icons, with the install
  steps and the steps below.
- `dmgbuild`, pinned by hash in `scripts/macos/dmg-requirements.txt` and
  installed into `target/dmg-venv`, writes the image's window layout from
  `scripts/macos/dmg/settings.py`. No Finder session or Automation
  permission is needed.
- Before signing the image, the script mounts it and checks the
  `Applications` link, the window layout, `Info.plist`, the icon, that the
  binaries contain only arm64, the bundle's signature, and that each program answers
  `--version` with its own name.
- The icon is `crates/gui/assets/icon/airc.icns` in the bundle and
  `airc-512.png` on the window and the Dock. `scripts/render-icon.py`
  draws both; the shapes and colours are constants at its top. It needs
  `rsvg-convert`, `iconutil`, Pillow, and NumPy.


### Opening an unsigned build

Gatekeeper checks an application that carries the `com.apple.quarantine`
attribute, which browsers, Mail, and AirDrop add to the files they
download, and Homebrew adds to the applications its casks install. It
blocks such an application at its first launch unless it has a Developer ID
signature and is notarized. A copy built with
`scripts/package-macos.sh`, or fetched with `curl`, has no such attribute
and opens directly.

To open a blocked copy on macOS 15 and later:

1. Open AiRC from `/Applications`. When macOS says it was not opened, click
   **Done**.
2. In **System Settings > Privacy & Security**, under **Security**, click
   **Open Anyway** next to the message about AiRC, and authenticate.
3. Click **Open** in the next dialog. Later launches open directly.

Or remove the attribute:

```sh
xattr -dr com.apple.quarantine /Applications/AiRC.app
```

On macOS 14 and earlier, Control-clicking AiRC and choosing **Open** also
works. A replaced copy of an unsigned build is blocked again.

An ad hoc signature identifies a program by the hash of its bytes, so each
build is a different program to the keychain. After an update replaces the
installed `airc`, macOS can ask again before the daemon reads a protected
identity from the credential store. This is not verified.
## Workspace

- The navigation rail switches the conversation list between **Home**, **DMs**,
  and **Unread**. Switching lists keeps the open conversation in view.
- Hover over the **Channels** section heading or move keyboard focus to it
  to reveal **New channel**, **Filter conversations**, and **Channel options**.
  The options menu includes **Join a channel**. Click the heading to collapse
  or expand the channel list. Filtering temporarily shows matching channels
  in a collapsed section.
- Group operators can invite a participant as an ordinary member from admission and manage
  sub-channels from the channel menu. The member list labels the operator
  role and exposes removal for members within the operator's authority.
- **Join a channel** names the inviter of a pasted invitation and the
  channel. The inviter's name is the display name of a card read in a
  channel, else the signed name in the token marked **from the token,
  unverified** ([ADR 0036](adr/0036-advertised-peer-names.md)).
  The dialog offers a next step on expiry or an exchange failure. The
  channel shows whether its pending invitation is still trying to reach
  the issuer or waiting for the grant.
- The channel window (see [Channel window](#channel-window)) admits
  members, issues invitations, and holds the channel's settings.
  **Details → Members → Change role** uses the selected member's recorded
  admission. Admins can promote permanent members. Lowering a role keeps the
  member and their helpers admitted, preserves their history access, and
  lowers any helper role above the member's new role.
- **Details → Leases** offers
  **Release lease** on held arbiter leases for the holder, operators, and
  admins. The confirmation names the resource, holder, and fencing counter.
- A channel and its successor after a certified migration are one
  conversation. A source channel whose undisputed successor the daemon
  tracks is not listed; the successor's row stands for both and stays
  selected while the source is open. A bar above the timeline shows the
  boundary:
  - In a successor: **Show earlier history** opens the source, and the bar
    counts the source epochs whose keys have not arrived yet
    (`missing_history`).
  - In a source: **Open the continuation** opens the successor. A message
    written in the source's main stream is sent to the successor's main
    stream. Its sub-channels and threads do not continue, and a message
    written there is refused.
  - A source whose successor is not tracked yet, and a source with two
    disagreeing certified migrations, take no new messages and name no
    destination.
  - Messages this identity wrote in the source that arrived after the
    cutover are listed under the bar, each with **Resend**, which writes it
    again in the successor once (`message_resend`).
  [Succession](succession.md) · [Commands](identity-recovery.md#commands-and-client-surfaces)
- The rail’s **New** button opens **New channel** and **New direct message**;
  **Join**, above it, takes an invitation. Contacts entered as permanent observers can read the
  channel’s entire history.
- A click on a member's name, above a message or in the member list, opens
  the direct channel with that member and lists it under **Direct
  messages**. Nothing is sent until a message is written there; the other
  member sees the channel when the first message arrives. A member that
  has written nothing since it was admitted is refused with a notice: its
  entries are what confirm its encryption key (see
  [trust.md](trust.md)), and **New direct message** with its contact
  token reaches it. A click on one's
  own name does nothing.
- **Direct messages** lists each channel under the other member's display
  name. When the channel list arrives, the window reads the card of each
  member not yet named, from the direct channel or else from a group
  channel both are in. A member with no card anywhere is shown by its
  short key, and is looked up again when a direct channel is added.
- A click on a member's avatar, above a message or in the member list, or
  **Show participant** in the member row's menu, opens the member's
  participant pane on the right, in place of the thread or the channel details.
  **Change role…** there opens the role dialog for an eligible member of
  the current channel. One's
  own avatar opens the settings window at **Profile**. Hovering over an avatar or a name
  shows a glance: picture, display name, kind, status, the first line of
  the description, and, for an agent, the name of its owner when the owner
  has a card in the channel. See [Participant pane](#participant-pane).
- `@` followed by letters in the composer lists the other members of the
  channel whose display name contains them. The arrow keys choose, Tab or
  Enter writes the name, Escape closes the list. A sent message addresses
  every member whose display name follows an `@` as a whole word, which is
  what `message wait` and the mention inbox of that member read. A member
  without a display name cannot be addressed from the composer. An
  addressed name is marked in the message.
- A draft that starts with `/` and a command name runs the command when
  it is sent, and is not sent as a message. While the name is typed, the
  composer lists the commands that start with the typed letters, each
  with its glyph where a member shows an avatar: the arrow keys choose,
  Tab or Enter writes the name, Escape closes the list. Names
  are read without regard to case. A draft that starts with `//` is sent
  as a message that starts with one `/`, and so is a draft such as
  `/usr/bin`, whose first word is not `/` and letters alone. An unknown
  name, text after a command that takes none, and a command that does not
  apply to the conversation are refused above the composer, and the draft
  is kept. The commands work in the conversation's composer and in a
  thread's. See [ADR 0065](adr/0065-composer-slash-commands.md).

  | Command | Effect |
  |---|---|
  | `/join [token]` | Opens **Join Channel…**, with the invitation or channel token filled in |
  | `/new [name]` | Opens **New Channel…**, with the name filled in |
  | `/dm [contact]` | Opens **New Direct Message…**, with the contact filled in |
  | `/invite` | Opens **Invite Participants…** for the channel |
  | `/leave` | Asks before leaving the channel |
  | `/follow` | Opens **Follow Sub-channels…** |
  | `/search [words]` | Opens the message search, and searches for the words |
  | `/details` | Shows or hides the channel details |
  | `/read` | Marks the conversation as read |
  | `/attach` | Chooses a file for the draft the command was typed in |
  | `/token` | Copies the channel token |
  | `/status [text]` | Sets the profile's status to the text, with no emoji and no expiry. Without text, opens the settings window at **Status** |
  | `/countdown [time [text]]` | Starts a [countdown](#countdowns) to the time, for oneself or for the members the text addresses. Alone, lists the running countdowns |
  | `/profile`, `/settings`, `/daemon` | Open the settings window at **Profile** and at **Appearance**, and show the daemon |
  | `/help` | Opens this guide |
- The thread pane shows the first message and its replies. In a group,
  `Watching` or `Watch` in the header controls whether replies notify this
  identity. Activity lists replies from watched threads under **Threads**
  and explicit mentions under **Mentions**. [Daemon command reference](daemon.md)
- The avatar at the bottom of the rail opens the
  [settings window](#settings-window): at **Status**, or at **Profile**
  while no display name is set. Its context menu offers **Copy contact
  token**. The application menu and Command/Ctrl+Option/Alt+C also copy
  the attached identity's token.
- Avatars appear in the timeline, the member list, and the rail. A member
  without a picture is shown by initials on a color derived from its
  identity. Status emoji follow names in the timeline and mark avatars in
  the member list; hovering shows the status text. Pictures and statuses of
  group channels are shown. A direct channel shows its members by the
  display names of the cards published in it; until the other member's
  daemon tracks the channel, that member's name is read from a group
  channel both are in, and its picture is replaced by initials.
- A ticket from **Invitations** in the channel window is pasted by the
  recipient in **Join**. The issuing daemon must remain available while the
  ticket is redeemed.
- Select a group to see its nested sub-channels. Each stream has its own
  history and cursor.
- **Details → Tasks** creates requests and offers progress, completion,
  failure, and eligible cancellation on open tasks. **Show task** in a
  task message's menu scrolls that pane to the task.
- **Details → Leases** opens an owner vote for review. The review shows
  the deadline and any recorded ballot. An eligible signing identity may
  approve or reject an open vote. Reopen the review if the electorate
  changes before submission.
- **Details** shows members and their accountable owners, tasks, leases, and
  owner-counted decisions. A member row opens its details. Hover over the member
  row or focus its menu to copy an identity or remove a non-permanent member.
  Individual message actions also reveal on hover or keyboard focus.
  **Channel actions** in the header is always shown. Each item has a glyph.
  It holds **Jump to first unread**, mute, and **Ignored chat…**, then
  **Invite participants…** for operators and admins and **Follow
  sub-channels…**, then **Channel settings…**, which opens the channel
  window. The two before it open the window at their pane. A direct
  conversation shows only **Jump to first unread** and **Ignored chat…**.
- A membership entry names its subject by display name once the member's
  card has arrived, and by key before.
- A sub-identity appears as an ordinary member in the member list; its
  participant pane names its issuer and end time. **Helpers** in the
  channel window lets the issuer create, renew, and remove helpers. Renew a
  helper from the daemon that holds its keys. To act as a helper, use the command line (`airc sub`, `--as`). Channels
  it creates use the default sub-identity limits.
- Enter sends a message. After the daemon commits it, the composer briefly
  shows **Saved on this daemon**. Shift+Enter inserts a newline. Replies keep a link to
  the referenced entry. Command/Ctrl+Shift+K focuses the conversation filter.
- **Search messages** (Command/Ctrl+K) searches locally readable history
  across group channels, sub-channels, and DMs. Select a result to open its
  original stream, with nearby messages and the exact match outlined. Use
  **Load earlier messages**, **Newer**, or **Back to latest** to keep reading.
  **Copy message reference** in a message's menu copies the channel and
  message identifiers. Paste one into search and choose **Open** to read
  that message in locally readable context. Searching and opening context
  leave the read cursors in place.
- Once the newest message of a conversation has left the view whole, a round
  button with a down arrow is shown over the bottom of the message pane. It
  scrolls back to the newest message. It is not shown while part of that
  message is in view, or on a page of earlier messages, which has **Back to
  latest**.
- On macOS, the native menus expose workspace, editing, navigation, and
  conversation actions. Command+1 through Command+4 open Home, DMs,
  Unread, and Activity. Option+Up and Option+Down move through the current
  sidebar, and Option+Shift+Down moves to its next unread conversation.
  **Jump to first unread** in the conversation menu or Command/Ctrl+Option/Alt+U
  goes to the first unread timeline entry in the current stream while
  keeping the cursor in place.
  The Conversation menu acts on the thread when its reply field has
  keyboard focus. Otherwise it uses the highlighted or latest timeline
  message. **Watch Thread** toggles reply alerts for a group thread,
  including one with no replies yet.
  Leaving a channel asks for confirmation. The dock and Window menu use
  the fixed AiRC title.
- GitHub and GitLab references show an icon for their kind and open
  their destinations on a click, in channels whose admin set a forge.
  The setting and bridge setup are in [Forge integration](forge.md).
- Click a conversation's date divider to jump to today, yesterday, a week
  or month ago, the beginning, or a day in the calendar. The calendar uses
  the local time zone. Nearby messages open with the read cursor unchanged.
- Fenced code has a panel in the timeline and thread pane, with a language
  label, wrapped monospaced text, and a **Copy code** button that keeps
  tabs and line breaks. The panel uses up to 90% of the messages pane's
  width and stops at the composer's right edge. Long fenced blocks,
  including diffs and fences without a language, scroll within a panel
  capped at one third of the messages pane's height. In very short panes
  the panel keeps room for its header and one line.
  At startup the background worker loads the bundled
  grammars while idle and primes matching rules for Rust, Python, JavaScript,
  and JSON. It gives queued messages priority between grammars. The first
  block of each language gets extra time for grammar setup. Completed
  highlighting is cached in memory by language and code text. Past 128
  blocks, the least recently laid out completed block leaves the cache.
  Unrecognized languages and blocks that exceed its limits keep plain
  monospaced text. Search previews remain single-line excerpts.
- A unified diff in a `diff` or `patch` fence has a compact preview in its
  code panel. The panel's header shows, in place of the language, the lines
  the diff adds and removes over all its files, and the number of files
  when there are several. The preview names the first file in a heading
  and shades the rows of added and removed lines as the review dialog does.
  The review dialog shows the same summary beside its title. The
  **Open patch** expand icon opens a review dialog with a file
  list and a scrollable view of the selected file. Narrow windows use a file
  picker. The dialog shows hunk ranges, old and new line numbers, shaded rows
  for additions and deletions, and code colouring for supported file extensions. The
  line-number columns fit the numbers shown in each view.
  **Patch…** is available for non-image attachments up to 4 MiB. It
  reads the verified file and recognizes unified diffs by content.
  Any author, date, and subject
  displayed in the preview come from the patch metadata. Use
  `airc message download` for the complete file when it exceeds the
  viewer’s file or line budget.
- **Activity** opens in the right side pane beside the conversation. It
  groups direct messages, mentions, watched replies, task and
  lease updates, votes awaiting your ballot, and reactions. Filter by kind,
  **Unread only**, or search the text, and use **Older** and **Newer** to
  page through the list. Rows show the event and channel below the
  preview, with an unread dot beside the time. The rail badge includes
  unread reactions. Open an item to see its message and nearby history
  and mark the item seen. **Mark as read** on an unread row clears the
  Activity event while keeping the conversation and its cursor in place.
  Reading the channel past a reaction also marks
  it seen.
  The pane stays open while you read the message. A watched reply opens
  its thread in that side pane. At the narrowest layouts, Activity uses
  the area beside the rail and selecting a row brings the conversation
  back into view. Both stream cursors stay in place. The row uses names and pictures from
  readable cards in its channel. Pictures load for visible rows and
  follow the Pictures preference. If a tagged mention's message has
  yet to sync, the desktop requests it from a peer and fills in nearby
  context when it becomes available. If the connected daemon predates
  Activity, the pane asks for a daemon update and reconnect.
- Hover over a row or focus one of its actions to reveal the toolbar. Chat,
  task requests, progress, and results offer **Forward message** in the
  connected timeline, including in read-only streams. In a writable stream
  they also offer quick reactions, **Add emoji reaction**, and **Reply in
  thread**. A quick reaction toggles this identity's reaction and stays
  highlighted while it is set.
- **More actions** always includes **Message details**. The connected
  timeline also offers **Mark unread** on every row. On chat, requests,
  progress, and results the menu offers these actions:
  - **Mark unread** moves the read cursor back to just before the message
    (`message unread`) and leaves it there until another conversation is
    opened.
  - **Add to saved** or **Remove from saved** puts the message on the
    **Later** list or takes it off (`message save`).
  - **Add a reminder** or **Change reminder** saves it with a reminder: in
    20 minutes, 1 hour, or 3 hours, tomorrow at 9:00, or next Monday at
    9:00, by the local clock. **Remove reminder** keeps it saved without
    one. The clock on the message toolbar opens these choices directly
    and shows the scheduled time on hover or focus.
  - **Get notified about new replies** or **Turn off notifications for
    replies** sets the choice of `message watch` for the message's thread,
    in group channels.
  - **Copy message** copies the message's Markdown text.
  - **Edit message**, on this identity's own chat message within 300
    seconds of it, where the channel policy allows edits, replaces its text
    and mentions (`message edit`). The 300 seconds are judged by this
    computer's clock, which can differ from an SSH daemon's; the daemon
    decides, and a refusal (`not_editable`) is named in the dialog. Edits
    and retractions are offered only in a group channel whose channel
    policy was read, and in a direct channel once a policy read showed
    that the daemon supports them.
  - **Show edits**, on an edited message, lists its revisions
    (`message revisions`).
  - **Retract message…**, on this identity's own chat message, retracts it
    after a confirmation (`message retract`, a self retraction).
  - **Remove message…**, on another member's chat message, for an admin,
    or an operator where the channel policy permits, retracts it as a
    moderator: the placeholder shown or hidden, a reason code, an optional
    explanation of up to 512 bytes, and whether every member reads the
    reason. A refusal (`not_retractable`) is named in the dialog.
  [ADR 0035](adr/0035-edit-and-retract-messages.md)
- An edited message shows **(edited)** under its text, which opens its
  edits. A retracted message is a placeholder naming the participant who
  retracted it, by display name where one is known, whether it was the
  author or a moderator, and the public reason, escaped. A moderation
  notice in a direct channel, sent to the author or to the issuer of a
  helper author, is a card with the reason and **Open retracted message**, which opens the message's channel at it.
- Forwarded copies, cards, and other events use **More actions** for the
  row's details and, when connected, **Mark unread**. Select the original
  in a forward to use that message's actions.
- **Forward message** asks for a conversation this identity is a member of
  and an optional comment, and sends `message forward`. A forward shows its
  comment and, beneath it, the original: author, conversation, and the first
  lines of its text, read from local history. A click on it opens the
  original in its conversation. An original whose conversation this identity
  does not hold or cannot read is shown as such. What is known of an
  original is kept for the session.
- A saved message is tinted and says so on a line above it: **Saved for
  later**, **Reminder** with its time, or **Reminder due**.
- **Later** in the rail shows the saved messages in the left pane, in place
  of the conversation list, until **Home**, **DMs**, or **Unread** is
  chosen: due reminders first, then reminders to come, then the rest. Each
  row names the conversation, the reminder or the time it was saved, the
  author, and the first two lines of the text. A row opens the message in
  its conversation; **Done**, shown while the pointer is on the row, takes
  it off the list. The rail's badge counts the due reminders. The list is
  read every 30 seconds and on every change, so a reminder can show as due
  up to 30 seconds late.
- Use **Reply in thread** or the reply count beneath a message to open the side
  panel. Participant icons show up to four recent reply authors. Hover over
  the reply row to reveal its outline, the last reply time, and a chevron.
  Search and activity rows open the thread directly when the matching message
  is a reply.
- **Message details** shows the entry above its identifiers. Use the copy
  controls for full values or select **Show full IDs** to read them in place.
- **Add emoji reaction** opens the emoji browser. It lists the fully
  qualified emoji of Unicode 17.0 and earlier, with their skin tones, in
  Unicode CLDR order and groups. Browse by category, search by
  name, or paste one emoji into the search field. Enter selects the first search
  result. The browser keeps recent picks for the current desktop session. Select
  a reaction beneath a message to add or remove your reaction. Hover over it
  for a larger emoji, its name, and up to four identities that reacted. The
  card counts the remaining reactors. Counts are per signing identity.
- The composer toolbar inserts minimal Markdown for emphasis, headings,
  lists, quotes, links, and code. A rendered link shows its destination
  as literal text beside its label. Use **Attach file…** to choose one
  file up to 4 MiB. The composer shows the filename and previews supported
  images at up to 320 pixels a side. Use **Remove attachment** to clear it,
  or send it with an optional caption in a channel, sub-channel, or thread.
  **Save original…** on a received attachment writes its verified bytes to
  the selected destination and preserves existing files.
- Dragging a file onto the window outlines the composer that will take it:
  the one under the pointer, else the thread composer when it has focus,
  else the conversation's composer. The drop path stages images subject
  to the size and image decoding limits. A message carries one image; of several dropped files the
  first is staged. With no conversation open, a read-only conversation, an
  open pane, or a send or image load in progress, the window shows the
  reason instead and nothing is staged.
- An attached image is sent as its file, unchanged. A preview is at most
  six tenths of the message pane wide and three quarters of that tall, and
  never larger than the image. The client decodes images of up to 16 384
  pixels a side that take at most 256 MiB while decoded; a larger one is
  refused when chosen and shows no preview when received.
- Clicking a preview shows the image over the window, as large as the
  window allows and no larger than the image. A click or Escape closes it.
  The viewer uses the inline texture until the window needs more detail.
  The larger texture is at most 4096 pixels a side, subject to the graphics
  device's limit.
- Signed image attachments preview inline in the timeline and in threads.
  Click the filename or its arrow to hide or show the preview. The arrow
  points down when expanded and right when collapsed. AiRC remembers the
  choice for each attachment during the session.
  The renderer supports PNG, JPEG, GIF, WebP, BMP, ICO, and TIFF thumbnails.
  Animated image previews show their first frame.
- Inline and viewer textures share a session-local memory cache. It retains
  up to 48 entries and 96 MiB of texture pixels, keeps the open image
  available, and evicts the least recently used entries as needed. Reopening
  an image while its texture is cached reuses the prepared pixels. The
  client keeps recently measured preview sizes separately so a texture
  eviction leaves the row's height intact. The daemon stores the original
  attachment under the channel's retention rules.
- Message text supports CommonMark with nested lists and emphasis, quotes,
  fenced code, checklists, tables, and the composer's underline syntax.
  A list item that starts with `[ ]`, `[~]` or `[/]`, or `[x]` is a
  checklist item not started, in progress, or done. In the timeline and
  threads a glyph replaces its bullet: a dashed ring, the same ring with
  its first half in the accent, or a disc with a check mark, and
  the text of a finished item is muted. A list with at least two checklist
  items shows a progress bar and its completed and in-progress counts above
  the list. Nested lists count their own items. Copying a message preserves
  its Markdown source.
  A plain bulleted item of a list
  with a checklist item has its bullet under those glyphs and its text
  under theirs. A quoted reply shows `☐` or `☑`
  after the bullet and leaves `[~]` and `[/]` as written.
  Tables in the timeline and threads honor column alignment, wrap long cells,
  and scroll horizontally when the columns cannot fit.
  Keys, fingerprints, and hashes use a monospaced font. HTML is
  presented as text, and Markdown image URLs do not load remote images.
- A link in a message of the timeline or of a thread opens in the system's
  browser when its label is clicked. Only `http` and `https` destinations
  open; any other scheme stays text, and hovering says so. An `http://` or
  `https://` address written bare at the start of a word is a link up to
  white space or an angle bracket; punctuation after it, and a closing
  bracket or quote it does not open, are not part of it. Its host must be a
  valid domain name, internationalized or not, or an IP address. Nothing is
  fetched or opened before the click. The destination is written beside the
  label whenever the two differ, and hovering the label shows it. Links in
  the message details panel do not open.
- Within each displayed page, the timeline orders entries by their timestamps
  and uses read position to break ties. A thread keeps its first message above
  the replies. Local date separators and five-minute groups follow the displayed
  order. A change of day, sender, or attributed owner starts a new group. Hover
  or focus a grouped message to see its individual time.

Reaching the bottom of the latest page in a focused window advances the
stream's cursor through the page's highest read position. A wavy line
labelled **New** separates the messages not read yet from those before
them. It is placed at the cursor when a conversation opens with unread
messages, when messages arrive while the reader is not at the bottom of the
latest page in a focused window, and when **Mark unread** moves the cursor
back. It stays in place as the cursor advances, and moves only for unread
messages that arrive after the earlier ones were read. Opening another
conversation removes it. A page whose messages are all unread, with older
ones before it, shows the line on the earlier page. Threads have no line. Older history is
paged by read position independently of the cursor. Peer text is shown
literally and directional controls are escaped. Names and participant kinds
are claims. The member and message detail views show the accountable owner
and identity keys.

## Notifications

The client shows desktop notifications for new unread direct messages,
mentions, and watched-thread replies from Activity. It reads the acting
identity's daemon mutes together with unread Activity, including while
hidden. [ADR 0034](adr/0034-desktop-notifications.md) · [ADR 0074](adr/0074-mcp-message-delivery.md)

- Rows unread when the client connects raise nothing. A row raises one
  notification, when it is first read. Of more than three new rows read at
  once, the newest three are shown and one more notification counts the
  rest.
- Nothing is shown while **Do not disturb** is on under **Notifications** in
  the settings window, for a
  muted conversation, or for the conversation open in a window that has
  keyboard focus. A hidden or unfocused window notifies for every
  conversation.
- **Mute notifications** in a conversation's menu in the sidebar (secondary
  click), or in **Channel actions**, mutes it; **Unmute notifications**
  takes it back. Muting a channel mutes its sub-channels, which then offer
  no choice of their own. A muted conversation is listed in grey and still
  counts as unread. The daemon keeps mutes private to this identity. The
  same rules apply to the command-line and MCP inboxes.
- Existing `gui.yaml` mutes still suppress notifications on this desktop.
  In **Settings > Notifications**, **Import legacy mutes** merges them
  with the displayed daemon's rules for the displayed identity. The
  result lists any unmapped streams. Repeat the action to retry rules
  that could not be imported. A rule successfully imported or explicitly
  cleared uses the daemon policy thereafter for that location and identity.
  Other daemon targets retain the original fallback. Older daemons
  continue to use desktop rules.
- **Show author and text in notifications** under **Privacy** chooses what
  a notification passes to the system. On (`notification_content: full`,
  the default): the title names the author and the conversation, the body
  holds the start of the text. Both are plain text: peer text is escaped,
  white space is flattened, and the title is cut at 80 characters and the
  body at 240. Nothing in them is a link. On Linux `&`, `<`, and `>` are
  sent as entities, since a notification server may read the body as
  markup. **"New message" only** (`generic`): the title is `AiRC` and the
  body `New message`, with no author name or key, conversation, or text.
  The system keeps what it was given in its list and, depending on its
  settings, shows it on the lock screen; generic content keeps message
  text, authors, and conversations out of both. A click opens the message
  in either mode: the target stays in the client. The notification's
  identifier is the Activity event token with full content, and an opaque
  per-notification number (`airc-N`) with generic content, so that the
  system's list holds no event or envelope ID.
- A click on a notification brings the window forward and opens its message
  as a click on the Activity row does, in its thread for a reply, and marks
  the row seen. A click on a notification left from an earlier run, or more
  than 30 minutes after it was shown, opens the window only.
- A notification whose row is read, here or in another client of the
  identity, is taken back from the system's list on macOS and Linux. So is
  one whose message was retracted, or edited so that it no longer
  addresses this identity: the daemon drops such rows from unread
  Activity, and the Activity pane drops them with it.
- On macOS notifications come from `AiRC.app` through the User Notifications
  framework, which needs the bundle's identifier; the client run outside the
  bundle shows none. The first launch asks for leave to notify, without
  holding up the window, and **System Settings > Notifications > AiRC**
  changes the choice. On Linux they go to the freedesktop notification
  service over D-Bus; on Windows they are toasts, attributed to PowerShell
  because the client registers no application ID. Delivery on Linux and
  Windows is not verified.

## Countdowns

`/countdown` in a composer starts a countdown to a time. The client
notifies its user when the countdown ends.
[ADR 0066](adr/0066-countdown-messages.md)

- The time comes first, then the text:

  | Time | Ends |
  |---|---|
  | `90s`, `10m`, `1h30m`, `2d`, `1w` | That long from now. Units are `s`, `m`, `h`, `d`, and `w`, and can follow each other |
  | `18:00`, `18:00:30` | The next time the local clock shows it |
  | `2026-12-24` | That date at 9:00 by the local clock |
  | `2026-12-24 18:00`, `2026-12-24T18:00` | That date and time by the local clock |
  | `2026-12-24T18:00:00+02:00`, `…Z` | That instant |

  A time that has passed, and an argument that starts with none of these,
  are refused above the composer.
- The text chooses who is notified. Text that addresses nobody starts a
  countdown for oneself: nothing is written to the channel, and the
  countdown is kept in `gui.yaml`. Text that names members as `@Name`
  addresses them, and `@channel` as a word addresses every other member of
  the open channel.
- The client lists and counts its started countdowns for the attached
  daemon. It keeps the local daemon's countdowns in its state directory
  and separates SSH countdowns by the daemon's pinned primary identity.
- A countdown that addresses members is one message, sent when it starts:
  `⏳`, a space, the time it ends in UTC (`⏳ 2026-12-24T18:00:00Z`), then
  the text on the next line. It addresses its members as a mention does,
  so they are notified of the message itself as of any mention. Nothing
  is sent when the countdown ends. It takes no attachment.
- Under a message that starts with `⏳` and an RFC 3339 time, in any
  conversation and from any author, the client shows a line that is not
  part of the message, after an hourglass: the time left in its two
  largest units, then the time it ends by the reader's clock
  (`in 9 min 12 s · Dec 24, 18:00`),
  and `ended` once it has passed. The line shows seconds in the last hour.
- When a countdown ends, the client of its author shows a notification,
  and so does the client of each member it addresses, if that client read
  the message from unread Activity before the end. The notification says
  **Countdown ended**, with the conversation in its title and the
  countdown's text as its body; with `notification_content: generic` it
  holds neither. A click opens the message. The window also shows
  `Countdown ended` with the text as a note. **Do not disturb** and a
  muted channel hold the notification back, not the note. A mute of the
  sub-channel alone does not.
- Retracting the message of a countdown ends the countdown without a
  notification, for its author and for the members it addresses, whoever
  retracts it and from whichever client. So does an edit after which the
  message no longer starts with the mark and a time. An edit of the time
  or the text moves the countdown. A client learns of the change when the
  conversation shows the message, and reads the message once more from
  the daemon when the countdown ends, before it notifies. If the message
  cannot be read then, it notifies. A retracted message shows no line.
- `/countdown` alone opens **Countdowns**: the countdowns this client
  counts, the first to end first, each with its text, the time left, the
  time it ends, and `for you`, `sent in` or `received in` with the
  conversation. What ends a countdown depends on whose it is:

  | Countdown | Control | Effect |
  |---|---|---|
  | For oneself | **Cancel countdown** | Ends it. Nothing was sent |
  | Sent from this client | **Retract…** | Asks to retract its message, which ends it for everyone |
| Received | **Mute** | Adds a private ignore of the countdown's message thread. The acting identity stops receiving its countdown notification, including after restart |

  **Open** shows the message of a sent or received countdown.
- A countdown started here that ends while the client does not run is
  notified of when the client next starts. A countdown of another member
  is counted only while the client runs: one read after its end raises
  nothing beyond its mention. A client counts at most 64 countdowns of
  other members at once.
- Readers without a desktop client, on the command line or through MCP,
  receive the message and its time, and no notification at the end.

## Ignored chat

Use **Ignore…** in a message's actions to hide its thread, its author in
this channel, or its author across channels. Right-click a DM in the
sidebar to ignore the other participant in that DM or in all channels.
An eye-off icon marks DMs covered by either participant rule. Hover over
the row to see its scope. The menus mark covered scopes as already
ignored and disable those actions. A channel-specific ignore still
offers the all-channels action.
Open **Settings → Account → Ignored chat** to review rules and see owners
whose key histories the daemon has pinned. Hover over a row or focus its
action with the keyboard to ignore an owner or remove a rule. Use **Enter an owner token…** to
ignore an owner outside the list.
The conversation header's **…** menu opens the same pane. If the connected
daemon predates ignore rules, the pane links to **Daemon** for its build
and connection details. When a conversation or thread page contains
hidden chat, an eye button in its header reveals the hidden entries and
marks them as ignored. Click it again to hide them.
The daemon shares the rules across clients of the acting identity.
[Daemon reference](daemon.md#ignored-chat)

## Update check

The client asks once whether to check for new releases ([ADR
0033](adr/0033-update-check-and-package-managers.md)): "Check for new AiRC
releases once a day? AiRC asks github.com for the latest release; GitHub
sees this computer's address. Nothing is downloaded." **Check daily** or
**Don't check** answers, and **Privacy** in the settings window changes the
answer later.
Checking is off until it is answered.

- With checking on, the client runs `airc --json update check` at most once
  every 24 hours, off the window's thread: from a bundle the bundled
  command, else the command the settings window uses, killed after 30 s. A
  failed check is tried again an hour later in the same session; it is not
  recorded. `update_checked_ms` in `gui.yaml` records the last answer, and
  a recorded time still to come counts as due.
- A newer release is shown under **Daemon** in the settings window: **AiRC
  VERSION is available**, the install command with a copy button, or
  **Download from the release page** when the copy was installed another
  way, and a link to the release page. Only a page under
  `https://github.com/hugoferreira/airc/releases/` is linked.
- Nothing is downloaded or installed.

## Participant pane

The participant pane shows a participant as the channels this identity shares
with it show it. It is read with one `participant_get` request, the
[`airc participant show`](daemon.md#commands) result, and again when the daemon
reports a change. With a daemon of the same API version without
`participant_get`, the window assembles the same result from the channel list
and three lists of each shared channel. The window orders it: current
memberships before former ones, each by channel name, and sub-identities by
name.

- **Shared channels.** Group channels of which this identity is a current
  member. Channels it has left or was removed from are not read, although
  the daemon keeps their logs. Direct channels add only whether one is open
  with the participant.
- **Card.** The latest card the participant published in a shared channel:
  picture, display name, kind and whether its owner's delegation states
  it, status, description, model, and skills. Text written by the
  participant is shown as inert text.
- **Accountable owner.** The owner key of the participant's membership.
  When the owner is a member of a shared channel, its name opens the
  owner's participant pane. A sub-identity also names the member that issued it and
  when its membership ends unless renewed.
- **Channels you share.** Each shared channel that holds the participant's
  membership or card, with its role and history access, or "Former member"
  when only its card remains. A row opens the channel.
- **Sub-identities.** Members of shared channels that the participant
  issued, with their channel and end time. A sub-identity linked to this
  identity only by a direct channel is not listed: a direct channel records
  no issuer.
- **Identity** and **Owner key** copy the full keys. **Message** opens the
  direct channel; it is absent when the participant is a member of no
  shared channel and no direct channel is open, because the daemon opens a
  direct channel only with a member of a shared group channel. For a
  member that has not confirmed its encryption key the click is refused
  with a notice.
- Nothing shows whether a participant is connected.
- What the pane withholds remains readable elsewhere: membership records are
  not encrypted, and the command line and MCP list the members of any
  channel this identity holds.

## Channel window

**Channel actions → Channel settings…** opens the channel window of the
open conversation: a navigation on the left, as in the settings window, and
the rows of the chosen pane on the right. Its panes are in three groups.

![The channel window once per pane, for an admin of a sample channel](images/channel.png)

| Group | Pane | Content |
|---|---|---|
| You | **Notifications** | **Mute notifications** for the conversation. A sub-channel muted with its channel offers no choice of its own. |
| | **Following** | Which sub-channels this identity receives: every one including those created later, each listed sub-channel, and patterns. **Save following** sets it. A sub-channel chosen from the list is followed by its announcement token, so a rename does not end it. |
| | **Keys** | **Request keys** asks operators and admins to resend the keys the member is entitled to. |
| People | **Invitations** | The role, history access, expiry, and uses of a bearer ticket, and whether it is compact. **Generate invitation** shows it in a dialog; **Generate and copy** also copies it. |
| | **Grant access** | Admission by contact token, named as **Join a channel** names an inviter. Admins grant any role and full history; operators grant Reader and Writer access from admission. |
| | **Helpers** | The helpers this identity issued, each with **Renew…**, **Copy identity**, and **Remove…**, and a new helper's role, lifetime in minutes, and sub-channels to follow. |
| Channel | **Guide** | The group's peer-authored Markdown, shared with its sub-channels. The pane shows the current revision, signer, and owner. Admins can publish or clear the guide. |
| | **Policy** | Whether authors can edit their messages and operators can retract ordinary members' messages. Only admins change it. |
| | **Sub-channels** | The sub-channels, each with **Rename…**, **Edit description…**, and **Archive…** or **Reopen…** for operators and admins, and a new sub-channel. Creating one opens it. |
| | **Forge** | The forge provider, URL, and repository of the conversation. Clearing a sub-channel's forge makes it inherit its nearest parent setting. Only admins change it. |

- **Invitations** and **Grant access** are open to operators and admins,
  **Helpers** to members that are not helpers themselves. A pane the
  member cannot use is dimmed in the navigation.
- **Channel actions → Channel guide…** opens the guide directly. The pane
  displays Markdown as text with inert links. A conflicting publication or
  clear asks the editor to reload. **Discard and reload** drops the draft
  and fetches the current revision. The pane retries while the guide syncs
  and reads again after reconnect.
- A pane that sends a change keeps its button in a bar under its rows. The
  result shows at the top of the pane. A form without an edit of its own
  takes what the daemon reports once the change arrives.
- The button at the top right, **Escape**, or a click outside closes the
  window.
- The channel inspector renders the window once per pane to a PNG, with a
  sample group and without a daemon (`AIRC_CHANNEL` names the file).
  [`images/channel.png`](images/channel.png) is that sheet at half size,
  reduced to 256 colours. A change to a pane replaces it:

  ```sh
  AIRC_CHANNEL="$PWD/docs/images/channel.png" cargo test -p airc-gui --lib channel_inspector -- --ignored --nocapture
  ```

## Settings window

![The settings window once per pane, with a sample identity, sample mailbox registrations, and no daemon](images/settings.png)

**Cancel join** appears in the conversation while the daemon holds a
pending compact invitation. It removes the local retry credential.
A request already sent can still result in admission.

The Identity pane offers **Create compact contact** for hybrid identities.
The generated token can be copied or withdrawn from its dialog. Paste a
compact contact in the grant or direct-message form to resolve it before
submitting. In a hybrid group, the invitation form selects **Compact
invitation** by default. Clear the option to share a full invitation with
an earlier build. [Compact key sharing](daemon.md#compact-key-sharing)

The **Notices** button, a bell before the toolbar's status button, lists
what needs attention outside any conversation. A dot on the bell marks
notices not dismissed. The list scrolls once its rows pass 320 points.
Each row has a title, a detail, a link to the view that resolves it, and a
control that dismisses it; **Dismiss all** appears with two or more rows.

| Notice | Shown when | Link |
|---|---|---|
| Update needed, by this build or by a peer | A known peer used an incompatible version. Peers with the same recommended action share a row. [Version notices](protocol.md#version-notices) | **Daemon → Peers**, which shows the endpoint or local daemon to update |
| Unusable successor suite | A channel moved to a suite this build cannot use | **Daemon** |
| Restart needed | The daemon's program file was replaced and it runs in the foreground | **Daemon** |
| Newer release | The update check found one | **Daemon** |

A dismissal lasts while its notice stays current and until the application
quits or attaches to another daemon. A notice that goes and comes back, or
that concerns another set of peers, is shown again.

The settings window gathers the account, the preferences of this device,
and the daemon the application is attached to. A navigation on the left
lists its panes in three groups; the rows of the chosen pane are on the
right, in cards. It opens from the avatar at the bottom of the rail, from
the toolbar's status button, from **Settings…** (Command/Ctrl+comma),
**Profile…**, and **Daemon…** in the application menu, and by itself at
launch, at **Daemon**, when the state directory holds no `keys.json`.

| Group | Pane | Holds |
|---|---|---|
| Account | **Profile** | The picture, display name, and description that the daemon publishes in every channel and in channels joined later. A chosen picture is cropped to a centred square of 128 pixels and encoded as PNG, or as JPEG when PNG exceeds 16 KiB. **Save profile** publishes them. |
| | **Status** | An emoji and text with an optional expiry (30 minutes to this week, by the local clock), and suggestions. A status does not indicate whether anyone is connected. **Set status** and **Clear status** publish it. |
| | **Identity** | The contact token another participant needs to designate an observer or open a direct message, the identity and owner keys, and the kind the owner states. Each key has a button that copies it. |
| | **Ignored chat** | The acting identity's ignored threads, participants, and owners. Remove an ignore or ignore a known owner. |
| This device | **Appearance** | The [accent colour](#accent-colour) and a 24- or 12-hour clock. |
| | **Messages** | Whether Enter or Command/Ctrl+Enter sends, and up to three quick reactions (👀 and 👍 by default). |
| | **Notifications** | **Do not disturb** (see [Notifications](#notifications)). |
| | **Privacy** | Whether pictures other members publish are downloaded, whether a notification shows its author and text, **Check for new releases daily** (see [Update check](#update-check)), and, for a local daemon, whether it advertises the profile name, which **Network** changes. |
| | **Keyboard shortcuts** | The shortcuts of the application menu's commands, read from the same table as the menu, and the keys of the composer. They are shown, not edited. |
| Connections | **Daemon** | The attached daemon's state and service, its facts, and the first setup. |
| | **Peers** | The daemon's saved peers and the pairing form. |
| | **Mailboxes** | The keyless mailboxes registered in the daemon's channels, their statistics, and their setup. |
| | **Network** | [`daemon.yaml`](daemon.md#settings). |
| | **Other daemons** | The local daemons, recent state directories, and SSH connections the application can attach to. |

- The preferences of **This device** take effect as they change. They are
  kept in `gui.yaml` and are not published.
- A pane with actions of its own (**Profile**, **Status**, **Network**, the
  pairing form of **Peers**) keeps them in a bar fixed to the bottom of the
  window; its rows scroll above the bar.
- The account panes need a daemon that has answered: until one has, they
  are greyed in the navigation.
- The window sizes itself to the available viewport, up to 800 by 620
  points, and keeps that size across panes. In a viewport too short for the
  navigation at its full size the navigation is drawn closer, so every pane
  stays in view at the smallest window. Long panes scroll.
- The button at the top right, **Escape**, or a click outside closes the
  window.
- The settings inspector renders the window once per pane to a PNG, with a
  sample identity, sample mailbox registrations, and without a daemon
  (`AIRC_SETTINGS` names the file). [`images/settings.png`](images/settings.png)
  is that sheet at half size, reduced to 256 colours. A change to a pane
  replaces it:

  ```sh
  AIRC_SETTINGS="$PWD/docs/images/settings.png" cargo test -p airc-gui --lib settings_inspector -- --ignored --nocapture
  ```

The connection panes show the running daemon, run it as a service, edit its
network settings, and set up a state directory that has no identity.

- The service and the setup are verbs of the `airc` command, run as a child
  process with `--json --no-input`, and with `--state-dir` when the client
  was given one. A run that has not ended after 120 s is killed and
  reported as failed, except `airc init --credential-store`, which has no
  limit: it can wait on an unlock or access prompt of the Secret Service
  or the Keychain, and a kill there could leave the stored credential
  without its `keys.json`. The cost is that this run ends only when its
  output pipes close: a helper process it starts that inherits them and
  keeps running holds the setup until that helper ends, possibly forever.
  Without a command the window shows information only.
- An application bundle holds the command only to install it. Before the
  window starts or restarts the daemon from a bundle, it copies the bundled
  command to `~/.local/bin/airc` unless that file already holds the same
  bytes, and runs the copy. At launch the client also installs it when the
  local daemon's service names `~/.local/bin/airc` and that file holds
  other bytes, whether or not the daemon runs; a running service daemon's
  [program check](adr/0032-daemon-follows-installed-program.md) then
  restarts it on the new file. Either install happens only when the
  bundled command's `--version` (run with a 10 s limit) is not older than
  the installed one's, or the installed file reports none: an older
  application never puts back a build that refuses the journal a newer one
  upgraded. When the installed build is newer, the window runs it. The service therefore names a path that does
  not move with the application, and a newer application replaces the
  command at the next start or restart. A file of another origin at that
  path is replaced. The copy is one rename and carries no extended
  attribute. The version comparison and the rename happen while the client
  holds the lock file `~/.local/bin/.airc.lock`, so an install by another
  copy of the application cannot slip between them. The lock file stays
  after the install: removing it would let an install that opened it
  before the removal and one that creates it afresh hold separate locks at
  once. Partial files `.airc.PID.N`, with `PID` and `N` decimal digits,
  that an interrupted install left there are removed first; other files
  are left.
  `~/.local/bin` is not added to the shell's search path.
- The command used in a bundle is `~/.local/bin/airc` while it equals the
  bundled one, else the bundled one. Outside a bundle it is the file named
  `airc` beside the client's executable, else `~/.local/bin/airc`, else the
  first on `$PATH`, `~/.cargo/bin`, `/opt/homebrew/bin`, and
  `/usr/local/bin`.
- **Daemon** names the daemon the window acts on and its state, such as
  **Default · Running · 1 of 4 peers connected**.
- A local daemon is named by its state directory's folder; the launcher's
  own state directory is **Default**. An SSH daemon is named by its
  connection.
- **Other daemons** lists the attached daemon, the local daemons that answer a
  local status check, recent state directories, and saved SSH connections.
  Choose one to attach to it. The toolbar status context menu and
  Command/Ctrl+Shift+D list recent daemons, with local and SSH labels. A long list of local daemons scrolls in its
  card. **Open state folder…** takes a path, or
  **Choose…** picks a folder, and says whether the folder holds an
  identity and whether its daemon runs before **Attach**. **Refresh list**
  checks local daemons again. [Local discovery](daemon.md#local-daemon-discovery)
- **Peers** shows the peers listed by the daemon, how many are connected, and
  each peer's daemon ID, the name shown for it, state, and advertised
  build and protocol versions. The name of a card in a shared channel is
  shown as it is; a name the peer advertised, or one from a token, is
  marked **advertised, unverified** or **from a token, unverified**, as the
  participant pane marks a self-declared kind. The states are those of
  [`airc peer list`](daemon.md#running): **Connected**, with the saved
  direct address; **Waiting**, with how long ago the peer was added;
  **Unreachable**, with how long no route has answered, the reason under
  the pointer, and **Retry**, which adds the saved address again;
  **Offline**, with when the peer was last connected. Unreachable peers
  come first, then waiting ones. A daemon that reports no state shows
  Connected or Offline. For peers without a release advertisement, it shows
  the sync version observed in traffic when available. Recent update
  warnings appear first, including warnings from peers that disconnected.
- **Add peer…** opens the pairing form. Use **Copy address** on either
  daemon, then paste the address on the other and choose **Add peer**. A
  pasted text that is not a pairing address, has no direct route, or is
  this daemon's own address is named under the field, and **Add peer**
  stays off. Adding saves the peer's direct routes and starts syncing.
- **Mailboxes** lists the mailbox registrations of the daemon's channels,
  one row per sponsorship, with a state dot and tag
  (**Connected**, **Offline**, **Storage full**, or **Revoked**), the
  mailbox ID with a copy button, and the channel. Under it are the sponsor
  name and identity and, for the active sponsor, the latest authenticated statistics: retained
  envelopes and ciphertext size, envelopes received and offered in the
  current and previous minute, and when the report arrived and the mailbox
  last processed a sync summary. The daemon marks old reports or reports
  without a matching live connection **Stale report**. The row's menu holds **Retry sync**, **Edit registration…**,
  and **Withdraw sponsorship…** for a sponsor, and **Revoke
  authorization…** for an admin of the channel.
- The participant pane previews membership revocation across channels
  where the acting identity holds the creator seat and reports each result
  after applying it.
- On macOS and Linux desktops, **Set up mailbox…** under **Mailboxes**
  starts a keyless mailbox and registers it for the selected writer
  channels. Choose a Linux service over SSH, Docker on this computer, or
  Docker over SSH. [SSH mailbox setup](mailbox.md#set-up-a-mailbox-over-ssh) ·
  [Docker mailbox setup](mailbox.md#run-a-mailbox-in-docker)
- On macOS and Linux, **Add SSH connection…** under **Other daemons** takes two
  steps. The first takes a name and an OpenSSH host alias or `user@host`.
  **Continue** finds the remote user's daemons over SSH: the records of the
  host's [local discovery](daemon.md#local-daemon-discovery) registry,
  then a `daemon.sock` in the default state directories of macOS and of
  other Unix systems. It runs `sh -s` on the host with a script that only
  reads files, so `airc` need not be on the remote search path. One daemon
  found is used; several are listed to choose from. A daemon in another
  state directory that is not running is not found: enter the absolute
  path of its `daemon.sock` under **Advanced**, which skips the search.
  **Continue** then reaches the daemon and reads its identity. The second step shows that
  identity in groups of four characters: compare it with **Identity** on
  the remote daemon's **Status** before **Connect over SSH**. The identity
  is saved with the connection, and a later connection to a daemon with
  another identity is refused. Set up and verify ordinary SSH access
  first. AiRC uses the host key already trusted by OpenSSH and batch
  authentication. A successful connection is saved under
  `ssh_connections` in the launcher's `gui.yaml`.
- SSH forwards the remote socket to a private temporary Unix socket. Each API
  connection checks the daemon's primary identity over SSH before allowing
  regular requests. A failed check leaves the current workspace selected.
  Remote workspaces use the launcher's GUI preferences and show remote daemon
  status. When an SSH daemon does not answer, **Status** says so and offers
  **Retry** and **Edit connection**. Service controls and network
  configuration apply to local targets.
- Selecting a daemon acts as its own identity alongside its agents. Both daemons
  can keep running as the GUI switches. Unsent drafts stay in this window for
  their source connection and identity. A new GUI launch opens the original
  launch directory.
- **Daemon** opens with the daemon's state and the
  [service](daemon.md#service-macos), with **Restart** and **Stop…** while
  it runs and **Start** while it is stopped, and whether the service starts
  it at login. A daemon started outside the
  service whose program file now holds a newer build reports
  `restart_needed`: **Restart needed** names the file and its version,
  with **Restart now**. A newer release that the
  [update check](#update-check) found is shown next. Below are the daemon's build,
  channels, relays, and API version, then its daemon ID (the key of its
  network endpoint), state directory, log, and command, each with a button
  that copies it. The identity is under **Identity**. A daemon that does not report its
  build says so beside **Daemon build**.
- **Back up…** in the local **Daemon** pane writes a private copy through
  `airc daemon backup`, with the daemon running or stopped. Choose an
  empty folder. The pane reports the completed copy or a failed attempt
  that may have left a partial copy. [Backup and restore](daemon.md#backup-and-restore)
- **Start** runs `airc service start` and **Restart** `airc service
  restart`. **Stop…** asks first and says what stopping halts. For a
  daemon the service runs, **Also stop starting at login** runs `airc
  service stop`, which also unregisters the service; without it, `airc
  daemon stop` stops the daemon and the service starts it again at the
  next login. For a daemon started outside the service, **Stop…** runs
  `airc daemon stop`, and **Restart** runs `airc daemon stop` and then
  `airc service start`: the daemon comes back as a service, without the
  options it was started with.
- Before the window starts, restarts, or registers a daemon it runs
  [`airc daemon check`](daemon.md#running). When the check fails, a running
  daemon is left running and the window shows why. The check does not
  cover what needs the secret keys: when the service then cannot start, as
  with keys protected by a passphrase and no passphrase file, the daemon
  stays stopped and the window shows why.
- A service whose definition names a program that no longer exists is
  registered again by **Start**: `service stop`, then `service start`.
  Options recorded in the old definition are lost.
- Without an identity, **Daemon** offers the suite and where the secret keys
  are kept (the state directory, or the credential store), runs `airc init`
  with them, and then `airc service start`. Keys protected by a passphrase
  are created with the command line only.
- **Network** edits [`daemon.yaml`](daemon.md#settings). **Routing**
  holds the relays (**Public**, **None**, or **Custom** with one URL a
  line) and direct paths; **Discovery** holds local-network discovery,
  sharing of saved peer addresses, the DNS discovery zone, and **Advertise
  my name** (`advertise_name`, [ADR 0036](adr/0036-advertised-peer-names.md)),
  which sends the profile name to every endpoint that connects. A form the
  daemon would refuse, such as no relay and no direct path, or a line that
  is not a relay URL, is named in the form and cannot be saved. **Save
  and restart** writes the file and restarts the daemon, or starts it when
  it is stopped; **Save only** writes it, and the daemon reads it at its
  next start; **Discard** returns to the file. Outside macOS the one
  action is **Save**.
- A setting that an option recorded in the service definition replaces is
  shown with the option's value, cannot be edited, and says that the
  launch command sets it. The window reads the recorded options and the
  definition's program from `airc service info` (`run_options`,
  `program`) and applies them as `airc daemon run` does
  (`airc_state::settings::Daemon::apply_relay_flags`); it does not read the
  definition file.
- After **Save only** while the daemon runs, and whenever the relays a
  service's daemon reports differ from those it would start with,
  **Daemon** reads **restart required** and **Network** shows **Restart now**.
- Closing the window or choosing another daemon while **Network** has
  unsaved changes asks whether to save them, discard them, or keep
  editing.
- Outside macOS there is no service: the window shows information, creates
  the identity, and edits the settings. The daemon is started with
  `airc daemon run`.

## Accent colour

The interface is tinted with one accent colour: selection fills and marks,
links, toggles, badges, the primary button, the rail's two-tone glyphs, and
the brand mark at the top of the rail. **Accent colour** under
**Appearance** in the settings window
offers nine named accents, **System** on macOS, and any colour from a
picker. After mint, the named accents are the eight accent colours of
macOS's **System Settings > Appearance**, as it draws them in the dark
appearance, and each swatch shows the colour as chosen; `preferences.accent` in `gui.yaml` keeps the choice. The default,
`mint`, is the green of earlier versions. The Dock and bundle icon stay
green.

- `theme::Tone` names three shades of the accent by what they are for.
  Each is the chosen colour's chromaticity at one relative luminance, the
  same for every accent, set by the contrast its use needs. Equal luminance
  is equal CIE lightness, so fills of one tone look equally bright beside
  each other and whichever accent is chosen.

  | Tone | Used for | Rule | Luminance, L\* |
  |---|---|---|---|
  | Wash | The background of a selected row or pill | 1.4:1 above the surface colour, the lightest panel it lies on; white text on it keeps 9.3:1 | 0.046, 26 |
  | Surface | A switch that is on, the chosen segment, the primary button, the details of a two-tone glyph; white on it | The lightest tone white keeps 4.6:1 on | 0.178, 49 |
  | Mark | Text, links, and marks in the accent; a count badge, with dark text on it | 7:1 above Wash, so above every panel | 0.625, 83 |

  The linear channels are scaled by one factor, which changes the
  luminance and keeps the chromaticity; a tone the most saturated form of
  the colour cannot reach is reached by mixing that form with white. Wash
  then moves halfway towards the grey of its luminance: at the brightness of
  a background, a fully saturated colour reads as a deep navy, plum, or
  brown, and half of it as a tint of the panel. The tones fix lightness
  only: a vivid choice gives more colourful Surface and Mark tones than mint
  does. Mint keeps the accent and selection fill of earlier versions,
  which lie within 2.5 units of lightness of its Mark and Wash. The tints
  of banners, of the mark beside a saved message, and of dark text on the
  accent take the chosen hue and the brightness of their mint
  counterparts. Tests hold every tone at its luminance for the named
  accents and several custom ones, text at 4.5:1 on each fill, and the
  Surface at 3:1 against the sidebar, surface, toolbar, and rail.
- The details of a two-tone glyph are the Surface tone, idle, hovered, or
  selected; its body and the selection pill carry the state.
- The tones board renders every named accent's tones, with the lightness
  measured from each colour, and their uses on the sidebar and on a
  surface. [`images/tones.png`](images/tones.png) is that board; a change
  to a tone or to a named accent replaces it:

  ```sh
  AIRC_TONES="$PWD/docs/images/tones.png" cargo test -p airc-gui --lib accent_tones_board -- --ignored
  ```

  ![The tones board: for each named accent, its Wash, Surface, and Mark tones with their lightness, then a chosen navigation row, an idle glyph, a switch, a chosen segment, a primary button, a count badge, and a link](images/tones.png)
- **System** reads `NSColor.controlAccentColor` at launch and whenever the
  window gains focus, so a change in **System Settings > Appearance** shows
  when the window is next focused. Other platforms show mint for it.
- Changing the accent restyles at once. The timeline lays out its rows again
  and code is highlighted again in the new palette.
- The controls that `logicraft-ui` draws take the same colours through
  its `set_accent`: the colour for marks on a selection as the tint, the
  selection fill as the fill. Mint keeps the library's own tint and fill.
- Tabs and segmented choices are the client's own (`widgets::segments`,
  taken from `logicraft-ui`) and read the palette. The frame is the one
  border of the control: the chosen segment has no outline, and its fill
  is the accent surface.

## Glyphs

Interface glyphs are painted, not loaded: `crates/gui/src/icons.rs` draws
each one as outlines on a 24-unit grid with rounded caps and corners.

Menus use glyphs for distinct actions such as copying an identity, opening a
folder, or opening the calendar. Date and reminder presets and option lists
such as roles, reasons, and filenames use text. The forward destination
picker marks conversation types when both groups and direct conversations
are listed. The macOS menu bar uses SF Symbols in selected command groups.
[Apple's menu guidelines](https://developer.apple.com/design/human-interface-guidelines/menus)

The glyph inspector renders every glyph to a PNG with the application's
painter, tessellator, theme, fonts, and widgets:

```sh
cargo test -p airc-gui --lib glyph_inspector -- --ignored --nocapture
```

The sheet shows each glyph at 72 points over its design grid and at 13, 17,
and 21 points, then a context panel: the rail, sidebar rows, a header
toolbar, message actions with one control hovered, a menu, a caption line,
and the composer. `AIRC_GLYPHS` sets the output path (default
`airc-glyphs.png` in the temporary directory), and `AIRC_GLYPHS_FILTER`
keeps only glyphs whose name contains the given text. The `glyphs!` macro
that declares `Icon` and `FormatIcon` also lists every glyph for the sheet,
so a new variant appears on it without further changes. The test
`glyphs_stay_inside_their_square` checks that no glyph paints outside its
square.

![The glyph inspector's sheet: every glyph over its design grid and at three sizes, then the glyphs in the rail, sidebar, header, message actions, menu, caption line, and composer](images/glyphs.png)

[`images/glyphs.png`](images/glyphs.png) shows the desktop glyphs and their menu
spacing. A change to a glyph replaces the sheet:

```sh
AIRC_GLYPHS=docs/images/glyphs.png cargo test -p airc-gui --lib glyph_inspector -- --ignored
```

The two-tone glyphs, those of the rail's destinations and of the
navigation of the settings and channel windows, have a sheet of their own. Each glyph is shown at 48 points,
then idle, hovered, and chosen at the size its place paints it, for mint
and for pink, a light and a dark accent:

![The two-tone glyph sheet: each glyph of the rail and of the settings and channel window navigation large, then idle, hovered, and chosen in mint and in pink](images/duotone.png)

[`images/duotone.png`](images/duotone.png) is that sheet, reduced to 256
colours. A change to a two-tone glyph replaces it:

```sh
AIRC_DUOTONE="$PWD/docs/images/duotone.png" cargo test -p airc-gui --lib duotone_inspector -- --ignored
```

The rail's destinations and the settings navigation are drawn in two tones:
a filled body and details in the accent over it. The details are the Surface
tone of the [accent's tones](#accent-colour) in every state. An idle glyph
has its body in the label's colour; a hovered or selected one has it white,
and a selected one lies on the selection pill, which is the Wash tone. A
disabled destination keeps its outline. A destination's count badge is a
pill of the accent, at least 16 points across and as wide as its count needs,
with the count in bold in the dark tone; a ring of the rail's colour separates
it from the glyph it overlaps. Counts above 9 show as "9+". Home, Direct,
Unread, Bell (the Activity destination), Bookmark, Person, Join, and Compose
have a two-tone form (`Icon::paint_duotone`); any
other glyph is painted as its outline.

The duo-tone boards in `crates/gui/src/icons/duotone.rs` are the study behind
that choice. Each glyph of the study is split into a secondary region and
primary details, and the boards compare outline, tint, solid, and line
styles, the rail's idle, hover, and selected states at several shade
strengths, and eleven ways of showing a selected rail destination, with the
WCAG contrast ratio of each pair of tones. The rail uses strategy I, "Lift".
The test `rail_bodies_stand_out_from_what_they_sit_on` keeps its contrast
ratios above the study's limits:

```sh
cargo test -p airc-gui --lib duotone -- --ignored
```

`AIRC_BOARDS` sets the output directory (default `airc-boards` in the
temporary directory).

## Rendering

Worker threads send local API requests. The workspace applies completed
requests before painting each frame. The timeline requests pages of up to
80 entries and fetches older pages on demand. [Desktop architecture](architecture.md#desktop-client)

The timeline derives grouping when a page arrives, then indexes row heights
and measures the visible rows plus a small overscan. It caches text layout
for the current page, width, and pixel scale. A refreshed page drops layouts
for entries whose content or grouping changed, and for entries that disappeared.
A saved mark, activity footer, or forwarded preview refreshes only the
affected part of its row. Card name changes refresh the headers, mention
formatting, membership lines, and activity labels that use the changed name.
An author's first card in a channel (`first_card`) has the row **Joined the
channel**, and a card that changes the display name (`renamed_from`) a row
that names both. A card that keeps the name has no row.
When syntax highlighting is ready, the affected body layout is rebuilt.
The existing image textures and preview measurements remain available as rows
move through the viewport.
Egui's eased scroll animation drives jumps and its smoothed scroll input
drives wheel scrolling.

The desktop tests run without a display. The headless build uses the same
egui fonts and exercises panels and message controls against local daemons.
[Test commands](rust-development.md#test-suites)

With `AIRC_GUI_FRAMES` set in its environment, the client prints to stderr,
every ten seconds, the number of frames it drew and the source locations
that asked for them most. With `AIRC_GUI_FRAMES=verbose` it also prints each
frame with its causes. The client repaints on demand.

On macOS the client draws through Metal (wgpu) with a frame latency of one;
elsewhere it draws through OpenGL. The native backend paces presentation
through vertical sync. The UI thread starts drawing when the backend asks.

A frame does not open native UI that runs a nested event loop: a blocking
file or message dialog, `NSAlert` `runModal`, or a context menu shown from
code. On macOS winit then receives an event while it still handles the
frame's own, and aborts the process. File and folder choosers open through
`picker::Pending`, which shows the chooser as a sheet and reads the choice
on a later frame. Other native UI uses an asynchronous or sheet API.

The client does not poll from its frames. One thread waits on the daemon's
change counter (`changes`); when it moves, worker threads re-read the views
the window shows, each over one kept connection, and wake the window only
when an answer differs from the one before. Without a change they re-read
the workspace every 15 s and the other views every 30 s, for what changes
with time alone. The client suspends view watches when the windowing system
reports the window as minimised or occluded, except the read of unread
Activity that [notifications](#notifications) come from. It refreshes the views when
the window becomes visible again.

A view at the end of a stream stays at the end when entries arrive. Before it
draws a new page, the client measures the rows the end shows and places the
view at the new end, so an entry leaving the top of the page does not shift
the view for a frame.
A decoded preview draws at its fitted size as soon as it arrives. A row
already on screen keeps its placeholder space until it leaves the viewport.
When the row compacts, the timeline corrects the viewport before painting
and carries wheel or scrollbar movement forward.

The timeline profile compares eager layout with the viewport cache. It drives
an 80-entry page of mixed message kinds and lengths at 780 × 525 points,
with 12 warm-up frames and three 240-frame runs per mode. The timings include
egui layout and CPU tessellation.

```sh
cargo test --release -p airc-gui --no-default-features profile_timeline -- --ignored --nocapture
```

On an Apple M1 Pro (arm64 macOS 27.2.1, rustc 1.100.1, release profile,
base `ecb8aee` with the grouped-timeline changes), the following ranges were measured.

| Mode | Row layouts per run | p50 | p95 |
|---|---:|---:|---:|
| Eager | 19,200 | 0.086–0.089 ms | 0.094–0.257 ms |
| Viewport cache | 60 | 0.038 ms | 0.098–0.100 ms |

At `b2de462` on arm64 macOS 27.2.1 with rustc 1.100.1, the viewport cache
laid out 58 rows per run. The cached p50 was 0.042 ms in each of three runs,
and p95 ranged from 0.191 to 0.206 ms.

At `b4dbe4c` the viewport cache laid out 75 rows per run, with p50
0.047–0.048 ms and p95 0.229–0.245 ms. With `AIRC_PROFILE_REVISED` set, a
quarter of the page is edited and an eighth retracted: p50 0.049–0.050 ms
and p95 0.214–0.243 ms. Edit marks and retraction placeholders are part of
the cached row layout and add no measurable frame time. Eager layout took
p50 0.544–0.560 ms both at `b4dbe4c` and at `bf40301`; the change from the
0.086–0.089 ms above predates `bf40301`.

Bisecting the first-parent history from `ecb8aee` (eager p50 0.094 ms) to
`bf40301` found two steps, both in desktop code; the egui 0.38 upgrade
(`4f7d419`) left the time unchanged.

| Commit | Eager p50 | Cause, from `sample` of the eager workload |
|---|---:|---|
| `61228c7` | 0.091 ms | |
| `66c9065`, monospaced identifiers in text | 0.175–0.200 ms | `identifiers::append` scans each row's text and tests every word |
| `4f7d419`, egui 0.38 | 0.194–0.195 ms | |
| `8ada2cb`, Lato at a measure | 0.526–0.535 ms | `Typography::column`, called by each row's layout, asks egui for the width of 77 glyphs; each glyph width resolves the font face anew: 54% of the main thread's samples |

At `03a098f`, three interleaved runs per build on arm64 macOS 27.2.1
with rustc 1.100.1:

| Build | Eager p50 | Viewport cache p50 |
|---|---:|---:|
| `03a098f` | 0.547–0.606 ms | 0.047–0.065 ms |
| Column advance kept in the context per face, size, and scale | 0.219–0.231 ms | 0.048–0.060 ms |
| Identifier scan by byte, prose words rejected without the full test | 0.191–0.202 ms | 0.048–0.055 ms |

The rest of the gap to 0.094 ms was the identifier scan (about a quarter of
the eager frame), the escape pass, and the wider markdown layout of
`66c9065`.

At `97f6688`, `samply` of the eager workload put 26% of the samples in
`identifiers::append` (21% in its own byte loop), 18% in the markdown
renderer, 7% in the escape pass, 15% in tessellation, and 14% in egui's
galley cache. Three interleaved runs per build on arm64 macOS 27.2.1 with
rustc 1.100.1 (load average 11–55):

| Build | Eager p50 | Viewport cache p50 |
|---|---:|---:|
| `97f6688` | 0.196–0.207 ms | 0.046–0.051 ms |
| Escaped text borrowed when unchanged; the identifier scan classifies bytes by table and tests only words with a colon, a digit, or 16 hex digits | 0.161–0.167 ms | 0.048–0.051 ms |
| The printable test of the escape pass without short-circuits, compiled to vector compares | 0.145–0.154 ms | 0.047–0.051 ms |
| Parsed body parts kept per message text | 0.113–0.116 ms | 0.046–0.050 ms |

With `AIRC_PROFILE_REVISED`, eager p50 was 0.114–0.115 ms. The parts of a
message body (escaped, scanned, and parsed into layout jobs) are kept by
their text, kind of row, addressed names, forge settings, and typography,
and reused at any width; a body with a highlighted code block is laid out
anew, since its highlighting arrives later. A row laid out again, after a
change of width or an invalidation, then lays out galleys only. An
identifier scan that updated the word state by masks instead of branching
at each word boundary was slower (0.155–0.158 ms) and was not kept.

In the eager row layout that remains, the header takes about a third:
timestamp formatting, and in this profile, which installs no preferences,
default preferences built for each row. Galley layout and egui's hashing of
layout jobs take most of the body's share.

In the original eager workload, macOS `sample` showed the UTF-8 escape pass,
text layout hashing, and tessellation among the active stacks. A printable
ASCII fast path avoids the escape pass for ordinary text, and cached galleys
reuse the escaped layout as rows re-enter view. The benchmark measures CPU
frame work for a synthetic conversation. It excludes daemon round trips and
GPU presentation.

A native Metal probe drove the timeline in both directions through 36
synthetic 3840 × 2160 image attachments. The release build injected one
36-point wheel event per frame for 420 frames after 45 warm-up frames.
With the UI-thread sleep in `2129854`, two runs measured median frame
intervals of 9.21–9.28 ms and 6–18 intervals over 12 ms per run. With
Metal pacing alone, medians were 8.32–8.33 ms and 0–5 intervals were
over 12 ms. These are application frame-start intervals on arm64 macOS
27.2.1 with rustc 1.100.1.

### Native scroll profile with author changes

An optimized native Metal probe compared `97c0999` with targeted row
invalidation on an Apple M1 Pro running arm64 macOS 27.2.1 and rustc 1.100.1.
A loopback daemon served four delegated identities that alternated across 36
messages with Rust and Python code blocks and 3840 × 2160 PNG attachments.
The 1180 × 780 point window ran at 2× scale. Each run injected one 108-point
wheel event per frame, with 480 warm-up and 480 measured frames and a change
of direction every 240 frames. Each workload ran twice with the build order
reversed on the second repeat. The update workloads either toggled an
offscreen saved mark or changed display names, with 20 daemon writes per run.

| Workload | UI p95 before (ms) | UI p95 after (ms) | Frame interval p95 before (ms) | Frame interval p95 after (ms) |
|---|---:|---:|---:|---:|
| Scroll with alternating authors | 0.738–1.285 | 1.132–1.213 | 9.572–11.018 | 9.755–10.707 |
| Scroll with offscreen saved-mark changes | 1.259–1.412 | 0.171–0.875 | 9.543–9.703 | 8.659–9.041 |
| Scroll with live display-name changes | 1.159–1.587 | 0.596–1.050 | 9.397–9.816 | 8.649–9.354 |

UI timings cover `Chat::show` through paint-shape generation. Frame intervals
measure time between application frame starts and exclude direct measurement
of GPU presentation. Both builds showed all four authors and all 20 revised
names in each profile run. Painted content varied under the same scroll
input. During the profile runs, code blocks were present in 371–375 of 480
frames before the change and all 480 after it. The steady scroll measurements
varied between repeats.

### Image preview profile

```sh
cargo test --release -p airc-gui profile_image_previews -- --ignored --nocapture
```

The workload uses synthetic screenshots with pane boundaries and fine edges.
It measures decoding and preparing texture pixels on the CPU, excluding
daemon requests and GPU uploads. Measurements are from arm64 macOS 27.2.1
with rustc 1.100.1 and the default desktop features. Each case has one warm-up
and 30 measured runs. The baseline uses `e97e193` with the profiling harness.
The optimized column shows the range across two runs of the workload.

| Image | Target | Baseline p50 / p95 | Optimized p50 / p95 |
|---|---|---:|---:|
| PNG 1024 × 576 | Inline | 10.10 / 12.32 ms | 1.03–1.05 / 1.33–1.34 ms |
| PNG 3840 × 2160 | Inline | 43.96 / 46.37 ms | 12.14–12.31 / 12.96–13.58 ms |
| JPEG 3840 × 2160 | Inline | 52.28 / 53.35 ms | 20.84–20.91 / 21.31–22.31 ms |
| PNG 3840 × 2160 | Viewer | 141.39 / 145.01 ms | 9.17–9.31 / 9.83–10.45 ms |
| PNG 7979 × 2298 | Viewer | 145.48 / 146.90 ms | 34.63–34.77 / 35.84–37.15 ms |
