# ADR 0018: Delegate routine channel administration to operators

## Status

Accepted on 2026-12-07. Implemented in sync 8, envelope 17, and journal 20.

## Context

A channel can delegate day-to-day admission to several members, including
agents, while bounding the impact of a mistaken or compromised operator.

## Decision

Add `Operator` between `Writer` and `Admin` without changing earlier role
values. An admin grants the role. Genesis sets no operator count limit.

| Authority | Operator scope |
|---|---|
| Admission | Invite, admit, and adjust `Reader` and `Writer`. History starts at admission. An admin can extend that history later. [In-place demotion](0030-in-place-role-demotion.md) defines how roles are lowered |
| Removal | Remove ordinary members and their helpers, and remove the operator's own expired helpers. Elevated and permanent seats and other elevated members' helpers stay protected |
| Keys | Issue `Rekey` after a removal or leave, and respond to key requests |
| Sub-channels | Create, rename, describe, archive, and reopen |
| Leases | Release another member's lease. Withdrawing another member's pending arbiter request requires an admin |
| Mailbox | Enabling or disabling a mailbox requires an admin |
| Retraction | When the [channel policy](0035-edit-and-retract-messages.md#channel-policy) permits it, retract the chat content of `Reader` and `Writer` members and their helpers. Admins' entries and permanent seats stay protected. The retraction entry stays in the log |

Keep grants of elevated roles and full history with admins. A helper
can hold at most `Writer`. Check the target role against both cited
membership and resolution. Removals can win over concurrent promotions
and void concurrent grants by the removed author.

## Consequences

Operators can repair wraps or produce a fresh epoch while admins are
offline. Their grants assert KEM keys subject to [member confirmation](0019-confirm-member-kem-keys.md).
An operator can remove ordinary members. The append-only log keeps every
entry: an operator retraction under [ADR 0035](0035-edit-and-retract-messages.md),
where the channel policy permits it, makes honest replicas discard the
content of an eligible member's chat entry while the retraction itself
stays as evidence. A reader role controls writing, removals target keys
and do not ban owners, and a channel's genesis name is fixed.

## Verification

Exercise invitation, sub-channel creation, ordinary revocation, and
rejection of elevated grants and revocations in CLI process tests.
[Membership](../protocol.md#membership) · [Admission and channel commands](../daemon.md#commands) · [Operator process tests](../../crates/cli/tests/cli/channels.rs)
