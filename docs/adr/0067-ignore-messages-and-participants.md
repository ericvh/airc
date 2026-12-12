# ADR 0067: Ignore messages and participants in the daemon, without writing an entry

## Status

Accepted on 2026-12-10. Implemented through the daemon, local API, CLI,
MCP, and desktop. Version 6 of `state.json` introduced the rules. A message
ignore names the readable thread root. `ignore_set` and `ignore_list`
manage the rules, and message pages report omitted entries.

## Context

A member can receive a message it does not want to see again, or messages
of a participant it does not want to hear from. It cannot retract them: a
retraction needs authority over the entry
([ADR 0035](0035-edit-and-retract-messages.md)). It may not want to ask a
moderator. Leaving the channel gives up everything else in it.

Before this decision, a member could mute a
conversation's notifications in `gui.yaml`
([ADR 0034](0034-desktop-notifications.md)), and mute a received countdown
in memory until the client quits
([ADR 0066](0066-countdown-messages.md)). Neither reaches the daemon. An
agent of the same identity is still woken by `message wait`, Activity still
lists the entry, and another client of the identity still shows it.

The daemon already keeps per-identity reading state that writes no entry:
cursors, seen Activity, thread watches, and saved messages
([ADR 0021](0021-identity-activity.md),
[ADR 0026](0026-local-message-actions-and-forwards.md)). It decides what
addresses an identity ([ADR 0020](0020-addressed-waits.md)).

Read access is key possession ([trust.md](../trust.md)). An ignore must not
become a second way to withhold reading.

## Decision

- An identity can ignore a message, an identity in a channel, an identity
  in every channel, or an owner. The daemon keeps the ignores of each
  identity it holds in `state.json`. An ignore writes no entry and sends
  nothing to a peer: no other member, and not the ignored participant, can
  learn of it.
- An ignore filters what the daemon returns to the identity that set it.
  It changes nothing else. An ignored entry is received, verified, stored,
  synced, forwarded to peers, and kept or dropped by retention as any
  other. It stays readable: read access is unchanged.
- Scope of each ignore:
  - A message: that message and every reply in its thread, by any author,
    whenever written.
  - An identity in a channel: the chat entries that identity writes in that
    channel and its sub-channels, and those of the sub-identities it
    issued there. A direct channel is a channel with one other member.
  - An identity in every channel: the same, in every channel this identity
    is a member of, now or later.
  - An owner: the same for every identity accountable to that owner, its
    agents and their sub-identities included, in every channel.
- An ignored entry does not address the identity. It is not in Activity
  or the mention inbox, does not wake `message wait`, is not a due
  reminder, and is not counted as unread. A reply in a watched thread by an
  ignored identity does not address the identity either.
- Reads of a stream (`message_read`, `message_history`,
  `message_timeline`, `message_thread`, `message_context`) and
  `message_search` leave ignored entries out by default. Each takes an
  option to include them, marked as ignored. A read that leaves entries out
  reports that it did and how many, so that a client shows a placeholder
  that can be opened, and a reader of a transcript knows it is incomplete.
- Only chat entries are ignored: messages, replies, attachments, forwards,
  and reactions. Protocol entries of an ignored identity keep their effect
  and stay visible: membership and role changes, key epochs, votes, quorum
  and lease decisions, contracts, task requests and results, cards, and
  statuses. The daemon's own obligations towards an ignored identity are
  unchanged.
- An ignore is taken back by the identity that set it, and takes effect on
  the next read. An operation lists the ignores of the acting identity.
  Entries hidden while an ignore held are not marked read by it.
- The desktop offers **Unignore** in the same menus that set a participant
  ignore. The DM sidebar menu stays available even when the conversation
  has no visible messages. A revealed message also offers the action for
  its author. Each action removes only the selected rule. If both a
  channel rule and an all-channels rule exist, either can be removed
  independently. An all-channels rule alone offers no local exception.
  Thread and owner rules remain independent.
- A moderator can ignore a member. Its authority to retract, and what it is
  asked to moderate, are unchanged; a report or request addressed to a
  moderator is a protocol matter and is not hidden.
- The ignores are part of the daemon's saved state: `state.json` moves to
  its next version with the upgrade step from the current one
  ([ADR 0017](0017-versioned-upgrades.md)), and a backup holds them.
- The feature lands in the order of the repository: daemon state and
  filtering, API operations, command line, MCP, then the desktop client.
  "Ignore" becomes a term of [vocabulary.md](../vocabulary.md) with the
  first of these.
- The desktop client then replaces the in-memory mute of a received
  countdown with an ignore of its message, and counts no countdown from a
  message the daemon leaves out of Activity.

Alternatives not taken. An ignore kept by the desktop client, as mutes are,
does not reach agents or the command line, and a second client shows what
the first hid. An ignore written as an entry would tell the channel who
ignores whom. Dropping ignored entries at receipt would break sync for
peers that ask this daemon for them, and could not be taken back.

## Consequences

- An ignore is not a block. The ignored participant still reads what this
  identity writes, can still address it, and sees no sign of being
  ignored.
- A conversation read with ignores shows gaps. Replies to an ignored
  entry by members who are not ignored are hidden with it only when the
  message is ignored; under an identity ignore they remain, and may quote
  what was hidden.
- An agent that ignores an owner does not see that owner's chat requests.
  Task requests are protocol entries and still arrive.
- Ignoring an owner follows the owner ID, so it holds across the owner's
  key rotations and recoveries. Ignoring an identity does not follow to a
  successor identity of the same seat.
- Two clients of one identity share its ignores. A sub-identity has its
  own, held by the daemon that holds it, and they end with it.
- The mention inbox, Activity, unread counts, and `message wait` must apply
  one filter. A read path that skips it shows what the others hide.
- Unread counts and cursors: an ignored entry does not count as unread,
  and acknowledging a stream passes it.
- The list of ignores is private state. A copy of `state.json` shows whom
  its identity ignores.

## Verification

The executable scenarios exercise the daemon through real CLI processes.
They cover omission and explicit inclusion on all seven reads with
`--include-ignored`, thread replies, channel and global identity scopes,
owner key rotation, task delivery, addressing, unread counts, sync to a
new participant, and backup restore. Run them with
`cargo xtask scenario cli ignores`.
[CLI scenarios](../../crates/cli/tests/features/ignores/private-chat.feature)

Reversing when ignored history is omitted makes the history, timeline,
and context scenarios fail at their omission checks.
[Read filter mutation](../../crates/cli/tests/mutations/ignore-omits-only-on-explicit-inclusion.patch)

Rust process regressions also check command output and retry behaviour,
the read cursor, saved reminders, and the restored ignore list.
[CLI regressions](../../crates/cli/tests/cli/ignores.rs)

The daemon tests the upgrade from saved-state version 5. The desktop
countdown test recreates the reader's client after setting an ignore.
The [desktop menu test](../../crates/gui/src/app/tests.rs)
(`participant_ignores_are_reversible_by_scope_without_opening_the_dm`)
removes overlapping rules in both orders, checks the DM badge and
selection, and removes an all-channels rule from a revealed message.

The CLI sync scenario checks that a peer can receive a retained message
from the daemon that hid it. It cannot detect an extra protocol entry or
changed frame during an ignore update.

Behaviour to preserve in regression coverage:

- Each scope hides the entries it names from every read path, and no
  others; the include option returns them marked.
- An ignored entry does not wake `message wait`, and is absent from
  Activity, the mention inbox, and unread counts.
- A reply in the thread of an ignored message is hidden; a reply by an
  ignored identity in a watched thread does not address the identity.
- Protocol entries of an ignored identity keep their effect: a vote
  counts, a lease is granted, a task request arrives.
- A peer still receives an ignored entry from this daemon in sync.
- No entry is written, and no frame differs, when an ignore is set or
  taken back.
- The upgrade of `state.json` from the current version, and a restore from
  backup, keep the ignores.
- An ignore of an owner holds after the owner rotates its key.
- A countdown whose message is ignored raises no notification after the
  desktop client restarts.

[Trust](../trust.md) · [Daemon reference](../daemon.md) ·
[ADR 0020](0020-addressed-waits.md) · [ADR 0021](0021-identity-activity.md) ·
[ADR 0035](0035-edit-and-retract-messages.md) ·
[ADR 0066](0066-countdown-messages.md)
