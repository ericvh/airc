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

Display-free tests dispatch commands by ID and check applicability. A
packaged smoke test verified menu structure plus Activity and Home
dispatch. Verify every menu item, clipboard behavior in composer, search,
and conversation filter, and Emoji & Symbols insertion in the packaged app.
The display-free harness cannot open `NSMenu`.
[Desktop reference](../gui.md) · [Command table](../../crates/gui/src/commands.rs) · [Native menu adapter](../../crates/gui/src/native_menu.rs) · [Dependencies](../dependencies.md)
