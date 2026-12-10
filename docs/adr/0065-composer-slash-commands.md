# ADR 0065: Run slash commands from the composer of the desktop client

## Status

Proposed on 2026-12-10. Implemented in the desktop client: the command
table and the reading of a draft in `crates/gui/src/slash.rs`, the dispatch
in `crates/gui/src/app/compose.rs`, and the list of commands in
`crates/gui/src/composer.rs`.

## Context

The desktop client reaches its commands through the application menu, its
keyboard shortcuts, and controls in the window. A person writing in the
composer leaves the keyboard's home row, or learns a chord, to join a
channel, search, or mark a conversation as read.

A typed command shares the composer with message text. The rule that tells
the two apart decides which texts a person can no longer send as typed, and
whether a mistyped command reaches the channel. Text from another
participant is data and is never acted on; a command syntax in message text
must not weaken that.

## Decision

- A draft is read as a command when it starts with `/` and one or more
  ASCII letters, and white space or the end of the draft follows the
  letters. The letters are the name, read without regard to case. The rest
  of the draft, trimmed, is the argument. `/usr/bin` and `/2` name no
  command and are sent as typed.
- A draft that starts with `//` is sent as a message without its first
  character.
- A draft is read when it is sent, by the composer of the participant who
  wrote it. Nothing reads a command from a received or stored message, and
  a command is not sent to the channel.
- A name that is not in the table is refused. So is an argument after a
  command that takes none, and a command that does not apply to the
  conversation. A refused draft is kept, with the reason above the
  composer. It is not sent as a message.
- A slash command runs a desktop command of `crates/gui/src/commands.rs`,
  under the rule that enables that command in the menu. An argument fills
  the field of the window the command opens. A slash command adds no
  operation the menu and the settings window lack. `/status` is the one
  command without a desktop command: it sets the profile's status text
  through `profile_status`, as the settings window does. `/countdown` is
  the one command that can write to a channel:
  [ADR 0066](0066-countdown-messages.md).
- The table has one row per command: name, the argument's label if it takes
  one, a one-line summary, and what it runs. The composer's list and the
  reading of a draft use the same table. The initial rows are `join`,
  `new`, `dm`, `invite`, `leave`, `follow`, `search`, `details`, `read`,
  `attach`, `token`, `status`, `countdown`, `profile`, `settings`, `daemon`,
  and `help`.
- While the cursor ends the name, the composer lists the commands that
  start with the typed letters, in the list that completes `@` names, with
  the same keys. Enter on a name typed in full sends the draft.
- The commands belong to the desktop client. The daemon API, the command
  line, and MCP are unchanged.

Sending an unknown `/name` as a message would need no `//`, and would put a
mistyped command in the channel, where it cannot be withdrawn without a
retraction.

## Consequences

- A message whose first word is `/` and letters alone needs `//` to be
  sent. The refusal of an unknown name states this.
- A command is available where the composer is. A conversation the
  participant cannot write in offers no commands.
- A command that acts on a message (reply, reaction, watch) has no row: a
  typed command names no message.
- `/status` with text replaces the status, including its emoji and expiry.
  The daemon's refusal arrives after the draft is cleared, and is shown as
  a note in the window.
- A new row needs a desktop command first. A row that would write to a
  channel with parsed arguments, such as a task or a vote, is a change to
  this decision and has a record of its own, as `/countdown` has.

## Verification

Recorded: unit tests in `crates/gui/src/slash.rs` cover the reading of a
draft, the `//` escape, refusals, and the names listed for typed letters.
A unit test in `crates/gui/src/composer.rs` covers the list at the cursor
and the text a chosen row writes.
`a_draft_that_starts_with_a_slash_runs_a_command_and_is_not_sent` in
`crates/gui/src/app/tests/commands.rs` runs `/token` and `/search` against
a live daemon, and checks that a refused draft is kept and unsent and that
`//nope` is sent as `/nope`.

Checks still required: the list's layout in a running window, in the
conversation's composer and in a thread's; each row other than `token` and
`search` run once; `/status` with text the daemon refuses.

[Desktop reference](../gui.md) · [ADR 0009](0009-desktop-daemon-client.md)
