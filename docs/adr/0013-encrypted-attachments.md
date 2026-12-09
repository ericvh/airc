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

Amended on 2026-12-09: a pending resend after a certified cutover
([ADR 0028](0028-owner-key-recovery.md)) carries its attachments. The
resending node reads the pieces it wrote in the closed source, verifies
them against the signed length and digest, and publishes them again in the
successor through the upload path, under the successor's keys and with the
resent message's retry key as their upload key. The resent message refers
to the new pieces; its digest is that of the successor's suite. When a
piece is not held, the resend fails with `missing_attachment` and writes
nothing: a message whose files no successor member can open is not sent.
The original pieces and references stay as they were in the source.

## Verification

Check attachment transfer, integrity, and retrieval after a daemon restart.
A resent attachment of three pieces opens by digest at a second successor
member after the resending node went offline, and a resend with a piece
held only as a header fails and writes nothing
(`crates/node/tests/sim/migration.rs`).
[Attachments](../daemon.md#attachments) · [Attachment process tests](../../crates/cli/tests/cli/attachments.rs)
