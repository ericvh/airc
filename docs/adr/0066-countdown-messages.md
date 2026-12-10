# ADR 0066: Carry a countdown's end in one message and notify at each desktop

## Status

Proposed on 2026-12-10. Implemented in the desktop client: the argument,
the message line, and the counted countdowns in
`crates/gui/src/countdown.rs`; the send in `crates/gui/src/app/compose.rs`;
the notification in `crates/gui/src/notify.rs` and
`crates/gui/src/app/notify.rs`; the line under a message in
`crates/gui/src/message.rs`. `gui.yaml` is at version 11.

## Context

`/countdown` starts a countdown to a time and notifies when it ends:
oneself, the channel, or named members. Something must act at the end.

The daemon holds private reminders, each attached to a saved message
(`message save --remind-in`). It writes nothing at a later time. A message
written at the end needs a writer that runs then: the daemon, with a new
operation and a kept schedule, or the desktop client, which may be closed.

A reader's client that acts on a time in a message acts on text of another
participant. That text is data and is never acted on
([AGENTS.md](../../AGENTS.md)).

## Decision

- A countdown for other members is one chat message, written when the
  countdown starts. Its text starts with `⏳`, one space, and the end as an
  RFC 3339 time in UTC to the second. The countdown's text follows on the
  next line. Nothing is written when the countdown ends.
- The message addresses its members through the `mentions` of
  `message_send`, as a mention does: the members named `@Name` in the
  text, or, for `@channel` as a word, every other member of the open
  channel. The daemon, the protocol, the command line, and MCP are
  unchanged, and read the message as a chat message.
- A countdown whose text addresses nobody is not sent. The client that
  started it keeps it.
- `gui.yaml` keeps the countdowns started in a client until they end, in
  `countdowns`: the end, the text, and, for a sent one, its channel and
  message. The author's client notifies from this list, also for an end
  that passed while it did not run.
- A desktop client reads a countdown from a message under one rule: the
  text starts with the mark, a space, and an RFC 3339 time, and white space
  or the end of the text follows the time. It reads nothing else from the
  message.
- Under every such message the client shows a line derived from the time
  and the reader's clock. The line is not part of the message, is not
  selectable, and is not copied.
- A reader's client shows one notification at the end of a countdown of
  another participant when the message is an unread Activity row of kind
  direct or mention, which is the daemon's decision that it addresses this
  identity. The text of the message decides the time of that one
  notification and nothing else: it starts no write, saves nothing, and
  changes no state that outlasts the run. Do Not Disturb, a muted channel,
  and the notification content preference apply as to other notifications.
  A client counts at most 64 such countdowns.
- The message is the countdown. A countdown ends without a notification
  when its message is retracted, by anyone, or edited so that it carries
  no countdown; an edit of its time or text changes it. A client applies
  this when a conversation shows the message, and, before it notifies,
  reads the message once more from the daemon's local history
  (`message_fetch` without waiting for a peer). It notifies only of a
  countdown the message still carries and whose time has passed. A message
  that cannot be read then does not hold the notification back.
- Cancelling depends on whose countdown it is. The author cancels a sent
  countdown by retracting its message, which ends it for everyone. A
  reader mutes a received countdown: the reader's client stops counting
  it, the message is unchanged, and no other client learns of it. A
  countdown without a message is cancelled in the client that keeps it.
  The list `/countdown` opens without an argument offers the three.

Alternatives not taken. A daemon operation that sends a message at the end
fires with the desktop closed and serves agents, at the cost of a new API
operation, a kept schedule in `state.json`, and a daemon that writes signed
entries without a request at that time. A desktop client that sends the
message at the end sends it late when it was closed.

## Consequences

- An addressed member is notified twice: of the mention when the countdown
  starts, and at its end.
- A reader on the command line or through MCP receives the time and no
  notification at the end. `message wait` does not wake at the end.
- A reader's client that starts after the end, or that never read the
  message from unread Activity, raises nothing at the end. Only countdowns
  started in a client survive its restart.
- A countdown for oneself exists in one client. Another client of the same
  identity does not know it.
- A reader's client first learns the end from the message's first line as
  the daemon's Activity excerpt gives it.
- Any participant can write the mark and a time by hand. The line under
  the message then shows, and an addressed reader is notified at that
  time, within the bound above.
- A member can be addressed only by a display name or by `@channel`.
  `@channel` addresses the members of the open channel as the client last
  read them.
- A sent countdown is cancelled by retracting its message, under the
  rules of retraction ([ADR 0035](0035-edit-and-retract-messages.md)): its
  author can, and a moderator can. A reader cannot cancel one for
  everyone.
- A mute is held in memory. After a restart the client counts a muted
  countdown again if its message is still unread in Activity.
  [ADR 0067](0067-ignore-messages-and-participants.md) proposes an ignore
  held by the daemon in its place.
- A retraction the reader's daemon has not received by the end does not
  stop that reader's notification.
- A message removed by retention, or of a channel left, cannot be read at
  the end: its countdown notifies.
- A change to the mark or the time form needs readers of the earlier form
  kept, since messages written with it stay in channels.

## Verification

Recorded: unit tests in `crates/gui/src/countdown.rs` cover durations,
times and dates in the clock's zone, refused arguments, the message line
and its reading from an excerpt, the time left, `@channel`, taking ended
countdowns once, the decision at the end for a message as sent, retracted,
edited, moved later, and unreadable, and following a retraction or an edit
a conversation shows. `countdowns_read_back` and the upgrade test in
`crates/gui/src/settings.rs` cover version 11 of `gui.yaml` and the step
from version 10.
`a_countdown_notifies_its_author_and_the_members_it_addresses_when_it_ends`
in `crates/gui/src/app/tests/notify.rs` runs two clients against live
daemons: the sent message and its mentions, the kept entry, the line under
the message, the notification at both clients, a countdown for oneself
that writes no message, a retracted countdown that notifies neither
client, a countdown its reader muted, and the list with the cancelling of a countdown for oneself.

Checks still required: the line and the notification in a running window
on macOS; Do Not Disturb, a muted channel, and generic content at the end;
a click on the notification; an end that passes while the client is
closed; a countdown across a daylight-saving change; a countdown in a
direct channel and in a thread; an edit of the time from another client;
**Open** and **Retract…** in the list.

[Desktop reference](../gui.md#countdowns) ·
[ADR 0065](0065-composer-slash-commands.md) ·
[ADR 0034](0034-desktop-notifications.md)
