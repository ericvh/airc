# ADR 0025: Navigate history by date without acknowledging it

## Status

Accepted. Implemented.

## Context

People and agents need a way to find a readable point in a long stream.
Opening past context or leaving a window in the background must preserve
unread work.

## Decision

Expose `message_at` in the node, daemon API, CLI, and MCP. Select the
smallest stated timestamp at or after the requested time, breaking ties by
first readable local position. Date navigation selects top-level stream
entries. Beyond the latest timestamp, use the latest readable local position.
The beginning is the first eligible entry the acting identity can read.

The desktop resolves calendar shortcuts and dates in the local time zone.
It opens the result with nearby context without moving the read cursor.
Automatic acknowledgement advances a stream's cursor only while the
window has focus. Revisit the focus rule if a setting is requested.

## Consequences

Date jumps are based on author-supplied timestamps. A day with no messages
opens at the next matching entry when one exists. Background arrivals count
as unread even in the conversation left open.

## Verification

Check timestamp ties, empty dates, dates beyond the newest entry,
the readable beginning, and cursor preservation.
[Commands](../daemon.md#commands) · [Node simulation](../../crates/node/tests/sim/social.rs) · [Desktop reference](../gui.md)
