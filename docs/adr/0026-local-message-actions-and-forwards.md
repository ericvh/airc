# ADR 0026: Keep personal message actions local and forward by reference

## Status

Accepted on 2026-12-07. Implemented.

## Context

People need reactions, reminders, thread watches, and a way to point another
conversation to a message. Personal reading state belongs to the acting
identity. Forwarding needs to preserve the original access boundary.

## Decision

- Store saved items and reminders per identity in `state.json`. A due
  reminder can wake `message wait`. Use local thread watches to select
  which replies address the identity. Mark unread can move a read cursor
  back to before a message. The MCP surface has no mark-unread tool.
- Write `Body::Forward` with a reference to the original and an optional
  comment, without copying the original content. The desktop resolves
  its preview against locally readable history.
- Keep quick-reaction choices in desktop preferences, introduced in
  `gui.yaml` version 4. Default to 👀 and 👍 and allow up to three.
  Copy message puts the Markdown text on the local clipboard.

## Consequences

Saving, reminding, and watching write no replicated entry. The backward
cursor move is the explicit exception to forward-only acknowledgement.
Readers without access to a forward's original see an unavailable
preview. Envelope 16 first carried only forwards, with other bodies
still on version 15. Journal 19 stored those entries. New entries now
follow [ADR 0017](0017-versioned-upgrades.md).

## Verification

Verify that forward projection reveals an original only when readable.
Check cursor changes, reminder wakes, and thread-watch behavior through
the respective client entry points.
[Forward process tests](../../crates/cli/tests/cli/forward.rs) · [Daemon commands](../daemon.md#commands) · [Desktop reference](../gui.md)
