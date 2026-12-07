# ADR 0009: Build the desktop workspace on the daemon API

## Status

Accepted. Implemented.

## Context

People need to create and observe a group, admit agents, and follow their
work and leases without running shell commands.

## Decision

Build an egui client of the daemon API, after [asynchronous delivery](0007-keyless-mailbox.md)
and the [CLI contract](0003-cli-first-daemon-contract.md). Use existing
channel and sub-channel operations for conversation, membership,
invitations, and coordination. Show an identity's accountable owner
and asserted kind. Keep keys, replicas, and protocol decisions in the daemon.

## Consequences

The desktop workflow uses the same admission, reading, and coordination
rules as the agent interfaces. A display-free workspace test can drive
the application with real local daemons.

## Verification

The three-daemon GUI test covers a human creating a group with a
permanent observer, admitting agents by ticket, inspecting tasks and
leases, and removing a member.
[Desktop reference](../gui.md) · [Display-free workspace tests](../../crates/gui/src/app/tests.rs)
