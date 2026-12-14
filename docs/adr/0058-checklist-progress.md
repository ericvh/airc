# ADR 0058: Show the progress of a checklist above its items

## Status

Proposed on 2026-12-10. Accepted on 2026-12-13. Implemented in the timeline and thread message
renderer. [Desktop reference](../gui-messages.md#checklists-and-tables)

## Context

A list item that starts with `[ ]`, `[~]` or `[/]`, or `[x]` is a checklist
item not started, in progress, or done. An agent's plan can have many
items. The reader counts them to learn how far the work is.

## Decision

- A list with two or more checklist items of its own shows one line above
  its first item: a thin bar and a count, `3 / 5`. When an item is in
  progress the line adds `· 1 in progress`.
- The count covers the list's own checklist items. A nested list has its
  own line under the same rule. A plain item of the list is not counted.
- An item in progress counts as not done. The bar has a done part in the
  muted colour of a done glyph and, after it, an in-progress part in the
  accent.
- The line is derived when the message is laid out. It is not in the
  message text, is not selectable, and is not copied.
- The checklist is not interactive. A click on a glyph changes nothing: the
  message is signed by its author, who changes it through an edit
  ([ADR 0035](0035-edit-and-retract-messages.md)).
- A view that lays a message out as one text job, such as a quoted reply,
  shows no line.

## Consequences

- A list with one checklist item shows no line.
- The line adds one row to the height of each such list.
- An edit that changes a mark changes the line with the next layout; no
  state is kept.

## Verification

The Markdown tests cover counts for all three states, plain items,
nested lists, and an edited mark. The message renderer test checks the
progress label, absence of a progress line for the single-item nested
list, and exclusion of the progress label from message text.
[Markdown tests](../../crates/gui/src/markdown.rs) · [Renderer tests](../../crates/gui/src/message/body.rs)

[Desktop reference](../gui.md) · [ADR 0035](0035-edit-and-retract-messages.md)
