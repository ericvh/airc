# ADR 0034: Raise desktop notifications from Activity and keep mutes in the client

## Status

Accepted 2026-12-08. Implemented in `airc-gui`: notifications on macOS,
Linux, and Windows behind one interface, Do Not Disturb, mute per
channel and sub-channel, and a generic content mode (amended 2026-12-09).
Delivery and clicks are verified by hand in `AiRC.app` on macOS; Linux and
Windows builds are compile-checked. The generic mode is not checked by
hand.

[ADR 0074](0074-mcp-message-delivery.md#keep-follow-watch-mute-and-ignore-distinct)
supersedes the client-local mute decision below. The desktop uses the
daemon's notification mutes and keeps unimported legacy rules as fallback.

## Context

The desktop client showed unread counts and the Activity pane, and nothing
outside its window. A person with the window hidden learned of a direct
message or a mention only by looking.

What addresses an identity is already decided by the daemon: a direct
message, an explicit mention, and a reply in a thread the identity watches
(`message wait`, [ADR 0020](0020-addressed-waits.md)). Activity lists these
per identity, ordered by local arrival, with a seen mark
([ADR 0021](0021-identity-activity.md)).

Two constraints of the desktop client bound the choice of a notification
library:

- A frame must not run a nested event loop. On macOS winit aborts the
  process when native UI spins the run loop from inside a frame (see
  [gui.md](../gui.md#rendering)). A permission prompt or a wait for a click
  must not block the main thread.
- The workspace forbids `unsafe`. On macOS a click on a notification is
  reported to a `UNUserNotificationCenterDelegate`, whose definition with
  `objc2` needs `unsafe` in the defining crate.

Crates compared, as of December 2026:

| Crate | macOS | Linux | Windows | Fit |
|---|---|---|---|---|
| `notify-rust` 4.19 | `NSUserNotification` (deprecated) through `mac-notification-sys`, or a preview of `UNUserNotificationCenter` | D-Bus through `zbus` 6 | WinRT toasts through `tauri-winrt-notification` | Its synchronous macOS calls spin the run loop; 4.19 adds a second `zbus` beside the 5.19 that AccessKit uses |
| `notify-rust` 4.18.2 | as above | D-Bus through `zbus` 5 | as above | Shares `zbus` 5 and `windows` 0.62 with the tree |
| `mac-notification-sys` 0.6 | `NSUserNotification`, Objective-C built by `cc`; a click is awaited by spinning `NSRunLoop` | — | — | Deprecated API, nested run loop |
| `mac-usernotifications` 0.3.1 (MIT or Apache-2.0) | `UNUserNotificationCenter` through `objc2` 0.6, on a worker thread of its own; async authorization; clicks reported by request identifier | — | — | No nested run loop when only its async functions are used; shares `objc2` 0.6 with the tree |
| `user-notify` 0.4.2 (LGPL-3.0-or-later) | `UNUserNotificationCenter`; its handler must be registered on the main thread | through `notify-rust` | WinRT with `windows` 0.61 | Licence, a second `windows`, no release since January 2026 |
| `objc2-user-notifications` 0.3 directly | `UNUserNotificationCenter` | — | — | The click delegate needs `unsafe` |

## Decision

- **Source.** Notifications are raised from the unread Activity of the kinds
  that address the identity: `direct`, `mention`, and `thread`. Task
  updates and reactions do not notify. The client adds no rule of its own
  about what addresses an identity.
- **What is new.** The first answer after the client connects marks where
  new Activity starts; rows present then raise nothing. A later row raises a
  notification once, when its arrival is newer than every row read before.
  At most three notifications are shown for one answer; the rest are summed
  up in one.
- **What is held back.** Nothing is shown while Do Not Disturb is on, for a
  muted conversation, or for the conversation open in a window that has
  keyboard focus and can be seen. Unread counts and Activity are unchanged
  in every case.
- **Hidden window.** The client reads Activity for notifications while its
  window is minimised or occluded; the other views stay suspended. eframe
  calls `App::logic` in place of a frame while the window is hidden, and the
  client handles answers there.
- **Mute is client state.** Mutes are kept in `gui.yaml` (version 7) beside
  Do Not Disturb. A muted channel mutes its sub-channels. Mute changes no
  read cursor, no Activity, and no `message wait` result, so no other
  client of the identity reads it; daemon state would need a `state.json`
  upgrade, an API operation, a command, and an MCP tool for no reader.
  Thread watches stay daemon state because they change what addresses the
  identity.
- **Library.** `mac-usernotifications` 0.3.1 without its blocking wrappers on
  macOS, and `notify-rust` pinned to 4.18.2 on Linux and Windows. Both are
  reached only from a thread of the client's own; clicks come back on a
  channel that the window reads on a later frame. On macOS and Linux one
  thread drives the wait of every notification with `futures-lite`; on
  Windows, where `notify-rust` offers no asynchronous wait, one thread per
  toast waits for its click, at most 16 at a time.
- **Bounded wait.** A wait for a click ends after 30 minutes, and at most 64
  notifications are followed. A buttonless macOS notification reports no
  dismissal, so `mac-usernotifications` checks the delivered list every
  500 ms while it waits; the bound ends that check. A later click brings
  the window forward and opens nothing.
- **Withdrawal.** A notification whose row is no longer unread, read here
  or by another client of the identity, is taken back: on macOS from
  Notification Center, on Linux by `CloseNotification`. The withdrawal also
  ends its wait. A row is counted read when it is missing from the unread
  page and is newer than the page's oldest row, or the page holds every
  unread row. Windows toasts are not taken back.
- **Text.** Titles and bodies are plain text: peer text is escaped as the
  window escapes it, white space is flattened, and the title is cut at 80
  characters and the body at 240. A freedesktop server may read the body as
  markup, so `&`, `<`, and `>` are written as entities there. No text is
  made a link.
- **Content.** A preference in `gui.yaml` (version 9,
  `preferences.notification_content`) chooses what the system receives.
  `full`, the default, sends the title and body described under **Text**.
  `generic` sends the title `AiRC` and the body `New message`: no author
  name or key, no channel, sub-channel, or direct-channel name, and no
  text. The summary of a burst counts rows in either mode. The
  notification identifier is the Activity event token with full content,
  and an opaque per-notification number (`airc-N`) with generic content. A
  click still opens the row, whose target the client keeps. Amended
  2026-12-09 after the [architecture decision review](../adr-review.md#unintended-information-disclosure):
  the OS notification service keeps what it receives, outside the
  client's control, and may show it on the lock screen.
- **Clicks.** A click brings the window forward and opens the row's message
  as a click on the Activity row does, marking that row seen. The client
  remembers the targets of its last 64 notifications.

## Consequences

- macOS shows notifications only from `AiRC.app`: `UNUserNotificationCenter`
  needs a bundle identifier, and the client shows nothing when it has none,
  as under `cargo run`. The first launch of the bundle asks for leave to
  notify; the prompt does not hold up the window.
- Clicks on notifications left from an earlier run, and clicks after the
  30-minute wait, open nothing but the application. One click handler for
  the whole application would open them; on macOS it needs a delegate that
  `mac-usernotifications` does not expose, and defining one with `objc2`
  needs `unsafe`. Review when the crate offers a handler for unclaimed
  responses.
- Notifications left from an earlier run are not taken back when their rows
  are read.
- On Windows a toast without a registered Application User Model ID is
  attributed to PowerShell. The client registers none.
- A person who wants notifications in one sub-channel of a muted channel
  unmutes the channel and mutes the other sub-channels.
- Two desktop clients of one identity keep separate mutes. Review this when
  another client gains notifications.
- `notify-rust` is pinned below 4.19 until the tree moves to `zbus` 6.
- With `full` content, decrypted text, the author's display name, and the
  conversation name reach the OS notification service and whatever it
  shows, including a lock screen. `generic` content tells a viewer only
  that something arrived. Neither mode hides how many notifications
  arrived or when.

## Verification

- Behaviour: [gui.md](../gui.md#notifications). Settings format:
  [gui.md](../gui.md#versions-of-guiyaml).
- Decision rules, ordering, bursts, clicks, and escaping:
  `crates/gui/src/notify/tests.rs`.
- Against two daemons, with a recording notifier in place of the system:
  `crates/gui/src/app/tests/notify.rs` covers a mention, a muted channel,
  Do Not Disturb, the open conversation with and without focus, a hidden
  window that runs no frames, and a click.
- `gui.yaml` version 7 and the upgrade from 6, and version 9 and the
  upgrade from 8: `crates/gui/src/settings.rs`.
- Generic content: `crates/gui/src/notify/tests.rs` checks that the
  notices handed to the notifier carry no author name or key, channel,
  sub-channel, direct-channel name, or text, and that a click still opens
  the row. The payload a packaged client submits to the OS and lock-screen
  presentation are not verified by hand.
- Withdrawal and the bounded wait: `crates/gui/src/notify/tests.rs` and
  `crates/gui/src/app/tests/notify.rs`.
- The backend module compiles, without clippy warnings, for
  `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`. Delivery on Linux
  and Windows is not verified.
- Recorded by hand on 2026-12-08, arm64 macOS 27.2, ad hoc signed
  `AiRC.app`, two loopback daemons, judged by `usernoted`'s log of presented
  notifications: the authorization prompt left the window running; a
  mention notified with another conversation open, with the window
  minimised, and not in the open conversation of the focused window, a
  muted channel, or under Do Not Disturb; a click restored the minimised
  window, opened the message, and marked its row seen.
