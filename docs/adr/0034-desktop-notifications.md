# ADR 0034: Raise desktop notifications from Activity and keep mutes in the client

## Status

Accepted 2026-12-08. Implemented in `airc-gui`: notifications on macOS,
Linux, and Windows behind one interface, Do Not Disturb, and mute per
channel and sub-channel. Delivery is verified on macOS only by the headless
tests; Linux and Windows builds are compile-checked.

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
  channel that the window reads on a later frame. On macOS one thread drives
  every notification's future with `futures-lite`; on Linux and Windows one
  thread per notification waits for its action, at most 16 at a time.
- **Text.** Titles and bodies are plain text: peer text is escaped as the
  window escapes it, white space is flattened, and the title is cut at 80
  characters and the body at 240. A freedesktop server may read the body as
  markup, so `&`, `<`, and `>` are written as entities there. No text is
  made a link.
- **Clicks.** A click brings the window forward and opens the row's message
  as a click on the Activity row does, marking that row seen. The client
  remembers the targets of its last 64 notifications.

## Consequences

- macOS shows notifications only from `AiRC.app`: `UNUserNotificationCenter`
  needs a bundle identifier, and the client shows nothing when it has none,
  as under `cargo run`. The first launch of the bundle asks for leave to
  notify; the prompt does not hold up the window.
- Clicks on notifications left from an earlier run open nothing but the
  application.
- On Windows a toast without a registered Application User Model ID is
  attributed to PowerShell. The client registers none.
- A person who wants notifications in one sub-channel of a muted channel
  unmutes the channel and mutes the other sub-channels.
- Two desktop clients of one identity keep separate mutes. Review this when
  another client gains notifications.
- `notify-rust` is pinned below 4.19 until the tree moves to `zbus` 6.

## Verification

- Behaviour: [gui.md](../gui.md#notifications). Settings format:
  [gui.md](../gui.md#versions-of-guiyaml).
- Decision rules, ordering, bursts, clicks, and escaping:
  `crates/gui/src/notify/tests.rs`.
- Against two daemons, with a recording notifier in place of the system:
  `crates/gui/src/app/tests/notify.rs` covers a mention, a muted channel,
  Do Not Disturb, the open conversation with and without focus, a hidden
  window that runs no frames, and a click.
- `gui.yaml` version 7 and the upgrade from 6: `crates/gui/src/settings.rs`.
- The backend module compiles for `x86_64-unknown-linux-gnu` and
  `x86_64-pc-windows-msvc`. Delivery on Linux and Windows, and a click on a
  macOS notification in `AiRC.app`, are checked by hand and not recorded
  here yet.
