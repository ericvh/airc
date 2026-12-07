# ADR 0024: Route macOS menus and desktop shortcuts through shared commands

## Status

Accepted. Implemented. [Complete native verification](../roadmap.md#verification-and-diagnostics) remains open.

## Context

Mac users expect an AppKit menu and native key equivalents. Workspace
actions already have state, confirmation, and focus rules within egui.

## Decision

Use a shared command table for ID, title, shortcut, applicability, and
dispatch. Install the macOS-only `muda` AppKit adapter without default
features to supply the AiRC, File, Edit, View, Conversation, Window, and
Help menus. winit provides no custom menu API. The adapter keeps direct
AppKit `unsafe` code out of the workspace.

AppKit handles key equivalents for menu commands on macOS. egui handles
them on other platforms. Route editing commands to the focused egui
field, and request a repaint on a native event. Update checked and disabled
states when the workspace changes. Use fixed titles without peer content.
Leave Channel uses the same confirmation as the workspace action.

## Consequences

The same action rules apply to native menus and in-window controls.
Native clipboard and input-method behavior depends on the packaged AppKit
application. Node, daemon, CLI, and MCP interfaces stay the same.

## Verification

Display-free tests dispatch commands by ID and check applicability. The
display-free harness cannot open `NSMenu`.

An ad hoc signed release bundle built from `7513183` was exercised on
macOS 27.2.1 (arm64) against an isolated loopback daemon. The following
checks passed through the native menus.

| Menu | Observed result |
|---|---|
| AiRC | Settings…, Profile…, and Daemon… opened their panels. Quit AiRC closed the test process |
| File | New Channel…, New Direct Message…, Join Channel…, and Invite Participants… opened their forms. Attach Image… opened the system file picker |
| Edit | Search Messages… and Filter Conversations focused their fields. Select All, Copy, Cut, Paste, Undo, and Redo were exercised in the composer, search, and conversation filter |
| View | Home, Direct Messages, and Unread switched conversation scopes. Activity and Show Details opened their panes |
| Conversation | Reply in Thread opened the thread composer. Add Reaction… opened the reaction picker. Previous Conversation and Next Conversation switched between the test channels. Follow Sub-channels… opened the subscription form, and Leave Channel… opened its confirmation |

A follow-up against two loopback daemons verified that Next Unread selected
a channel with an unread peer message and Copy Channel Token put its token
on the clipboard. Watch Thread was disabled on a fresh unwatched message
while the thread pane could watch it. A real-daemon regression test verifies
the fix, including focus and detached history. [Desktop command tests](../../crates/gui/src/app/tests/commands.rs)

The native Edit menu contained Emoji & Symbols. Character insertion and
full command coverage remain open, including a packaged retest of Watch
Thread.

[Desktop reference](../gui.md) · [Command table](../../crates/gui/src/commands.rs) · [Native menu adapter](../../crates/gui/src/native_menu.rs) · [Dependencies](../dependencies.md)
