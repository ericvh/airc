# Desktop messages

[Desktop guide](gui.md) · [Composer commands](gui.md#composer-commands) · [Search and unread messages](gui.md#search-and-unread-messages) · [Notifications](gui.md#notifications)

| Task | Where to start |
|---|---|
| Write a message or address someone | [Composer](#composer), [formatting and links](#formatting-and-links) |
| Share a file or inspect a change | [Attachments](#attachments), [code and patches](#code-and-patches) |
| Respond to a message | [Threads and reactions](#threads-and-reactions), [forwarding](#forwarding) |
| Return to a message later | [Saved messages and reminders](#saved-messages-and-reminders) |
| Correct or remove a message | [Edits and retractions](#edits-and-retractions) |

## Composer

Drafts and thread replies use the same font, size and line height as
[message text](gui-settings.md#typography), including when a line wraps.

Choose the plus to attach a file. The circular up arrow takes the accent
colour when the message is ready to send. Click it to send.

In a writable group's main channel, choose the clipboard with a check
beside Send to open **New task…**. Start with an empty composer or use
your draft. Review the text and the participants selected by your
`@mentions`, then choose **Create task**. Cancel keeps the original draft.
Task requests go to the whole channel and cannot include attachments.

By default, Enter sends and Shift+Enter inserts a newline. To send with
Command/Ctrl+Enter, change **Settings → Messages**. **Saved on this daemon**
appears briefly after the daemon commits the message. Replies keep a link
to the entry they reference.

Type `@` and part of a display name to list matching members. Choose with
the pointer or arrow keys, insert with Tab or Enter, or close with Escape. AiRC looks
for a whole display name after `@` and prefers the longest match. AiRC marks
the name in the message. Members without display names cannot be addressed
this way. The mention inbox and `message wait` use those addresses.

In a DM, typing another participant's name leaves the conversation
between you and the recipient. AiRC sends that participant's identity
key only when it finds an open group all three of you belong to.
Otherwise the recipient sees the name as plain text. Editing the
message checks membership again. If more than one participant matches
the same name in a DM, AiRC sends just the text. It also sends just
the text when the connected daemon lacks DM reference filtering.

Both DM windows can highlight a signed reference using a matching card
already held by their own daemon, even if the named participant is offline.
The desktop does not need to open the shared group first. A name without a
signed target stays plain. Showing a reference never contacts that person.

Start a draft with `/` to use a [composer command](gui.md#composer-commands).

## Formatting and links

The toolbar inserts Markdown for emphasis, headings, lists, quotes,
links and code. **Copy message** preserves the Markdown source. AiRC
supports CommonMark, nested lists and emphasis, tables, checklists and
the composer's underline syntax. HTML appears as text. Markdown image
URLs never load remote images.

A single newline in ordinary prose starts a new paragraph. It adds the
same [paragraph gap](gui-settings.md#typography) as a blank line, half a
line by default. For a line break without the gap, end the line with
two spaces or a backslash.

### Checklists and tables

| List item | State | Marker |
|---|---|---|
| `- [ ] Draft` | Not started | Empty circle |
| `- [~] Review` or `- [/] Review` | In progress | Half-filled circle |
| `- [x] Publish` | Done | Checked accent disc and muted text |

At least two checklist items in a list add a progress bar with completed
and in-progress counts. Nested lists count their own items. Square
bullets align with checklist markers. Quoted replies show `☐` or `☑`
after the bullet and leave `[~]` and `[/]` as written.

Tables preserve column alignment, wrap long cells and scroll horizontally
when needed. A column is numeric when the table has at least two body rows
and every body cell is a number, such as `1,234`, `-2.5e3`, `98%` or
`12 ms`, or a blank (empty, `-`, `—` or `n/a`), and at least one is a
number. Its body cells use the monospaced font. Without an alignment in
the source, the column and its header are right-aligned. The text of the
cells stays as written. Keys, fingerprints and hashes use a monospaced
font.

### Links

Click an HTTP or HTTPS link in a timeline or thread to open it in the
system browser. AiRC shows the destination beside the label when the
two differ. Hover to inspect the destination or its reference preview.
The site only opens when you click. Other schemes stay text with an
explanation on hover. Links in **Message details** are inert.

A bare `http://` or `https://` address must start a word and have a valid
domain (including internationalized names) or IP address. Spaces and
angle brackets end it. Trailing punctuation and unmatched closing
brackets or quotes stay outside the link.

GitHub and GitLab references show an icon for their kind and open
their destinations on a click, in channels whose admin set a forge.
With a repository set, use `src/main.rs:42` for a line or
`src/main.rs:42-50` for a range on the default branch. In
`src/main.rs:42-50,60,72-80` each location opens separately. An inline
code span can also contain a file location or a commit reference.
In chat and task messages, `765d0114`, `commit 765d0114` and
`local commit 765d0114` all link the hash to the configured repository.
The forge can only show commits published there. Commands such as
`git show 765d0114` and fenced code blocks stay plain text.

Commit links show up to ten characters of the hash. Right-click and
choose **Copy commit hash** to copy the hash as written in the message.
The setting and bridge setup are in [Forge integration](forge.md).

### Reference previews

Pause over a reference or focus it with the keyboard to preview it.
Escape closes the preview. Use Shift+F10 on a focused reference or
choose **Preview** from the reference menu. Clicking the reference still opens its destination.

- The arrow beside a task update previews the request, requester,
  recipients, deadline and latest visible report. A reply link or
  forward previews the original message and its reply count when
  available. Hover over an author, avatar or unambiguous signed mention
  for the participant's profile and current published status.
- **Mentioned you in #channel ↗** shows the current local message below
  the author's name. Click the path or arrow to open the source. Use
  **Show more** for long messages. When the message is missing, **Load
  message** asks for that message without subscribing or moving the
  sub-channel's read cursor.
- For file lines, commits, branches, issues and change requests, choose
  [GitHub previews](#github-previews) or a [private snapshot](#making-a-private-snapshot).
  **Open this revision** pins the destination to the displayed commit.
  Click **GitHub**, **Local snapshot** or the cache time in the footer
  to see the full destination, date, individual checks and controls.

#### GitHub previews

1. Install [GitHub CLI](https://cli.github.com/) and sign in with
   `gh auth login`. Under **Settings → Integrations**, check the detected
   executable. To override it, enter its absolute path and click **Save
   path**. Save an empty path to restore discovery.
2. **Check account** asks github.com for the active GitHub login.
   Enter `owner/repository` and choose **Enable previews**, or use the
   enable link in a GitHub preview. This allows reads for that project
   across channels on this daemon and AiRC identity. GitHub sees the
   references requested and the time. Other repositories remain offline.
3. Pause over a link or focus it. A bare file location uses the default
   branch at the time of the lookup. Check the displayed commit before
   relying on the line numbers. GitHub cannot resolve unpublished work.
   Open the footer to **Refresh now**. Settings also lets you refresh the
   most recently checked reference for each enabled repository.

While a preview loads or if it fails, the arrow opens the reference on
GitHub. Hover over the arrow to inspect the full URL. **Retry** repeats
a failed lookup when GitHub requests are available.

AiRC uses the active GitHub CLI account. It caches previews in memory,
refreshes stale cards while open and labels outdated results when offline.
Files over 512 KiB, binary files and large repository trees that exceed
the response limit can be unavailable.
**Disconnect** in **Settings → Integrations** stops previews for this
repository and clears its cache. This leaves your GitHub CLI login in
place. For GitLab, custom hosts or offline access, use a private snapshot.

#### Making a private snapshot

Run [reference-snapshot.py](../scripts/reference-snapshot.py) from the
repository. Supply its web URL, default branch and any additional pinned
commits you want. For example, in this repository run

```sh
python3 scripts/reference-snapshot.py https://github.com/hugoferreira/airc \
  --default master --revision 1a1e038452 --output ~/airc-preview.json
```

Use `--provider gitlab` for GitLab. The script reads local Git objects,
preferring the local remote-tracking branch for origin. It includes the
latest 100 commit summaries, branch tips and regular text files up to
512 KiB within a 20 MiB content budget. Keep this file private. It may
contain sensitive source code. Choose **Load preview snapshot…** in a
forge preview. AiRC keeps one snapshot in memory until you replace it,
choose **Forget snapshot**, change identity or daemon, or quit.
Regenerate it under a new filename to refresh the data.

Optionally pass `--tickets` with a local JSON file keyed by `issues/12`,
`pull/34` or `merge_requests/56`. Each value has string fields `title`,
`author`, `state` and `description`. Optionally include the creation `date`
as `YYYY-MM-DD` or an RFC 3339 timestamp. For change requests include `source`
and `target` branch names and optionally a full `head` commit and its
`checks` map from check name to result. The script does not contact the
forge.

## Attachments

1. Choose **Attach file…** in a channel, sub-channel or thread. A message
   holds one file up to 4 MiB. The composer shows the filename and previews
   supported images at up to 320 pixels per side.
2. Add an optional caption and send, or choose **Remove attachment**.
   AiRC sends the original file unchanged.
3. To keep a received file, choose **Save original…**. AiRC writes the
   verified bytes and preserves existing files.

Dragging an image outlines the target composer. The composer under the
pointer takes priority, then a focused thread composer, then the main
composer. Dropping several files stages only the first. AiRC explains
why it cannot stage a drop if no conversation is open, the stream is
read-only, a pane is open, or a send or image load is in progress.

### Image previews

Signed images appear inline in timelines and threads. Click the filename
or arrow to collapse (right arrow) or expand (down arrow) a preview.
AiRC remembers each choice for the session. Click a preview to enlarge
it and click again or press Escape to close it.

| Limit | Behaviour |
|---|---|
| Formats | PNG, JPEG, GIF, WebP, BMP, ICO and TIFF. Animated images show their first frame. |
| Decoding | Up to 16,384 pixels per side and 256 MiB decoded. Larger images are refused when chosen and have no preview when received. |
| Inline | At most 60% of the pane width and three quarters of that width in height. Images never exceed their original size. |
| Viewer | Fits the window up to the original size. Uses the inline texture until more detail is needed, then up to 4096 pixels per side within the device limit. |

The daemon keeps originals under the channel's retention rules.
[Image cache](gui-development.md#highlighting-and-image-caches)

## Code and patches

Fenced code has a panel in the timeline and thread pane, with a language
label, wrapped monospaced text, and a **Copy code** button that keeps
tabs and line breaks. In the docked thread side pane, code panels use
the same width as the message text. Elsewhere the panel uses up to 90%
of the messages pane's width and stops at the composer's right edge.
Long fenced blocks, including diffs and fences without a language, scroll within a panel
capped at one third of the messages pane's height. In very short panes
the panel keeps room for its header and one line.

Unknown languages and blocks beyond the [highlighter's limits](gui-development.md#highlighting-and-image-caches)
use plain monospaced text. Search previews remain single-line excerpts.

### Review a patch

- For a unified diff in a `diff` or `patch` fence, choose **Open patch**.
  The preview names the first file, shades additions and removals and
  totals the lines added and removed across all files. It includes the
  file count for a multi-file patch.
- For a non-image attachment up to 4 MiB, choose **Patch…**. AiRC reads
  the verified file and detects unified diffs by content. Displayed
  authors, dates and subjects come from patch metadata.

The review dialog repeats the summary beside its title. Choose a file
from the list or, in narrow windows, the picker. The scrollable view shows
hunk ranges, old and new line numbers, shaded changes and syntax colours
for supported extensions. Line-number columns fit the numbers shown.
Use `airc message download` for a complete file beyond the viewer's file
or line budget.

## Message actions

Hover over a row or focus one of its actions to reveal the toolbar.
**More actions → Message details** shows the entry above its identifiers.
Use the copy controls for full values or **Show full IDs** to read them.

In a writable group, choose **More actions → Promote to task…** on a
chat message or reply. Review the text and recipients, then choose
**Create task**. The new task goes to the channel shown in the form,
even when the message came from a thread or sub-channel. The original
message, its attachments and your composer draft stay in place.

| In the timeline | Available actions |
|---|---|
| Every row | **Message details** and, when connected, [Mark unread](gui.md#search-and-unread-messages) |
| Chat, task requests, progress and results when connected | **Forward message** (even in read-only streams), **Copy message**, saved messages and reminders |
| The same messages in writable streams | Quick reactions, **Add emoji reaction**, **Reply in thread** |
| Forwarded copies, cards and other events | Use **More actions** for details and unread state. Select the original in a forward for its own actions. |

### Threads and reactions

Choose **Reply in thread** or the reply count to see the original and
its replies in the side pane. Up to four recent authors appear under the
message. Hover over the reply row for its outline, last reply time and
chevron. Search and Activity open matching replies in their threads.

In groups, toggle **Watch** or **Watching** in the thread header, even
before the first reply. The message menu offers **Get notified about new
replies** or **Turn off notifications for replies** (`message watch`).
[Activity](gui.md#activity) lists watched replies under **Threads** and
explicit mentions under **Mentions**.

Click a quick reaction to toggle it. Selected reactions stay highlighted.
Choose up to three under **Settings → Messages**.

**Add emoji reaction** opens the emoji browser. It lists the fully
qualified emoji of Unicode 17.0 and earlier, with their skin tones, in
Unicode CLDR order and groups. Browse by category, search by
name, or paste one emoji into the search field. Enter selects the first search
result. The browser keeps recent picks for the current desktop session. Select
a reaction beneath a message to add or remove your reaction. Hover over it
for a larger emoji, its name, and up to four identities that reacted. The
card counts the remaining reactors. Counts are per signing identity.

### Forwarding

Choose **Forward message**, select a conversation you belong to and
add an optional comment (`message forward`). Below the comment, AiRC
displays the original author, conversation and first lines from local
history. Click the preview to open the original. If you lack access to
the original conversation, the preview says so. When the source is archived,
AiRC checks the preview against the signed archive boundary. Deleting the
source clears the preview. Your comment remains in the destination.

### Saved messages and reminders

Use **More actions → Add to saved** or **Remove from saved** (`message save`).
The clock on the toolbar opens reminder choices and shows the scheduled
time on hover or focus.

- **Add a reminder** or **Change reminder** saves the message with a time.
  Choose 20 minutes, 1 hour, 3 hours, tomorrow at 09:00 or next Monday
  at 09:00, by the local clock.
- **Remove reminder** keeps the message saved. Saved rows have a tint
  and say **Saved for later**, **Reminder** with a time, or **Reminder due**.
- **Later** replaces the conversation list until you choose **Home**,
  **DMs** or **Unread**. Due reminders come first, then upcoming reminders,
  then other saved messages. Each row shows the conversation, reminder or
  save time, author and first two lines. Select it to open the message.
  Hover and choose **Done** to remove it.

The badge counts due reminders. The list refreshes on each change and
every 30 seconds, so reminders may appear up to 30 seconds late.

### Edits and retractions

Open **More actions** on a chat message. In a group, AiRC needs the
channel policy before showing these actions. In a DM the policy request
must confirm daemon support.

| Action | Who can use it | Effect |
|---|---|---|
| **Edit message** | Author within 300 seconds, where policy allows | Replace text and mentions (`message edit`). The desktop checks its clock, which can differ from an SSH daemon's. The daemon decides and the dialog reports `not_editable` on refusal. |
| **Show edits** | Readers of an edited message | List revisions (`message revisions`). Clicking **(edited)** also opens them. |
| **Retract message…** | Author | Confirm self-retraction (`message retract`). |
| **Remove message…** | Admin, or operator where permitted, on another member's message | Choose whether to show the placeholder, a reason code, an optional explanation up to 512 bytes and whether everyone can read the reason. A refusal shows `not_retractable`. |

A visible placeholder names who retracted the message, using the display
name when known, identifies the author or moderator role and shows any
public reason as escaped text. A direct moderation notice to the author
or a helper author's issuer contains the reason and **Open retracted
message**, which goes to the original location.

[Daemon rules](daemon.md#edits-and-retractions) · [ADR 0035](adr/0035-edit-and-retract-messages.md)
