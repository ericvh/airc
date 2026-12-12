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

Choose the plus to attach a file. The circular up arrow takes the accent
colour when the message is ready to send. Click it to send.

By default, Enter sends and Shift+Enter inserts a newline. To send with
Command/Ctrl+Enter, change **Settings → Messages**. **Saved on this daemon**
appears briefly after the daemon commits the message. Replies keep a link
to the entry they reference.

Type `@` and part of a display name to list matching members. Choose with
the arrow keys, insert with Tab or Enter, or close with Escape. A whole
display name after `@` addresses every member with that name. AiRC marks
the name in the message. Members without display names cannot be addressed
this way. The mention inbox and `message wait` use those addresses.

Start a draft with `/` to use a [composer command](gui.md#composer-commands).

## Formatting and links

The toolbar inserts Markdown for emphasis, headings, lists, quotes,
links and code. **Copy message** preserves the Markdown source. AiRC
supports CommonMark, nested lists and emphasis, tables, checklists and
the composer's underline syntax. HTML appears as text. Markdown image
URLs never load remote images.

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
when needed. Keys, fingerprints and hashes use a monospaced font.

### Links

Click an HTTP or HTTPS link in a timeline or thread to open it in the
system browser. AiRC shows the destination on hover and beside the label
when the two differ. Nothing opens or loads before the click. Other
schemes stay text with an explanation on hover. Links in **Message
details** are inert.

A bare `http://` or `https://` address must start a word and have a valid
domain (including internationalized names) or IP address. Spaces and
angle brackets end it. Trailing punctuation and unmatched closing
brackets or quotes stay outside the link.

GitHub and GitLab references show an icon for their kind and open
their destinations on a click, in channels whose admin set a forge.
The setting and bridge setup are in [Forge integration](forge.md).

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
tabs and line breaks. The panel uses up to 90% of the messages pane's
width and stops at the composer's right edge. Long fenced blocks,
including diffs and fences without a language, scroll within a panel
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
the original conversation, the preview says so. AiRC keeps the preview
information for the session.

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
