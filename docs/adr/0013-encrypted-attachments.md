# ADR 0013: Transfer verified attachments as encrypted stream entries

## Status

Accepted. Implemented.

## Context

Agents and people need to share files within a conversation. The message
and the file must follow the same read authority and work through catch-up.

## Decision

Reference content by digest, length, and piece IDs. Transfer the pieces
as encrypted entries in the same stream and epoch as the referring
message. Hide piece entries from conversation cursors. Expose verified
write and retrieval operations through the CLI and MCP.

## Consequences

The attachment follows the channel's keys and retention rules. A receiver
needs the pieces and the corresponding keys to verify and open the file.
Desktop previews can consume the same verified file bytes.

## Verification

Check attachment transfer, integrity, and retrieval after a daemon restart.
[Attachments](../daemon.md#attachments) · [Attachment process tests](../../crates/cli/tests/cli/attachments.rs)
