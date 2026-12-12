# ADR 0078: Keep DM references private and require consent for introductions

## Status

Accepted on 2026-12-12. The behaviour below is agreed and unimplemented.
The exchange protocol, storage formats and private identity design remain open.

## Context

Alice writes “Ask @Charlie” in a direct message to Bob. Bob may know
Charlie through a group all three share, independently of Alice, or
only by the name Alice just typed. Alice cannot tell which contacts Bob
holds. Asking his daemon about Charlie would itself disclose information.

Today the [desktop composer](../../crates/gui/src/app/compose.rs) resolves
names from a [local cache](../../crates/gui/src/app/workspace.rs) that
includes participants outside the DM. A signed mention can therefore
give Bob Charlie's identity key even when [Bob's desktop](../../crates/gui/src/message/body.rs)
shows plain text. The [DM](../protocol.md#direct-messages) still has two
members. Its chat messages already address the other member.
[Mention rules](../protocol.md#mentions)

## Decision

Keep three actions distinct.

| Action | Effect |
|---|---|
| Participant reference | Alice names Charlie in a DM to Bob. Only Alice and Bob see the reference. |
| Mention | Alice addresses Charlie in a conversation Charlie belongs to. The usual addressing and notification rules apply. |
| Introduction | Alice explicitly asks Charlie and then, with Charlie's consent, Bob whether they want to exchange contacts. |

### Referencing Charlie

In a DM, a third participant's name is always a participant reference.
Sending, editing or displaying it causes no network activity beyond the
ordinary DM operation. Never contact Charlie, query Bob's contacts, or
create an event, unread count or notification for Charlie. Bob receives
the ordinary DM. Group mentions keep their existing behaviour.

Use only evidence already available to Alice. When Alice and Bob can
resolve the same identity through a shared group or an authorised contact
exchange, both highlight the reference. A display name alone cannot
establish identity. If Alice lacks evidence that Bob knows this specific
identity, send just the text to Bob. Omit Charlie's key, contact token and
any other identifier. Alice can retain her selection locally. Bob sees
plain text even if he independently knows a Charlie. An ambiguous name
requires Alice to choose a participant before an introduction can begin.

### Offering an introduction

After the daemon confirms the send, the desktop can show this inline
below Alice's message, visible only to Alice. It never delays the send.

> **Introduce Charlie to Bob?**
>
> You mentioned Charlie, but AiRC couldn't find a channel that all three
> of you share. Bob might not know Charlie.
>
> AiRC will ask Charlie privately first. Bob will only hear about the
> request if Charlie accepts.
>
> **Just mention** · **Request introduction**

Show the suggestion only if Alice can identify Charlie and has no local
evidence of a relationship between Bob and Charlie. Current membership
of all three in one group is sufficient to suppress it. Also suppress it
while a request is pending, after **Just mention**, and after a completed
introduction, even if a shared group later disappears. Remember dismissals
locally across restarts, scoped to Alice's acting identity and the unordered
pair of Bob's and Charlie's identities. Keep **Introduce to…** available
from the participant menu independently of the suggestion.

Remembering that a pair connected gives Alice no authority to link their
identities. For example, if Charlie accepted with a private identity,
continue to omit Charlie's primary key from references unless Bob already
knows that key through a separate shared context.

### Requesting an introduction

Only an explicit request starts the exchange. The desktop shows an
introduction in the Direct messages sidebar with a distinct handshake
icon. Its first item explains who initiated the request, who would be
introduced and exactly what accepting would disclose. Generate this item
from structured data. Never include the source DM, its identifiers, a
quotation or any indication that someone was mentioned.

| Step | Who learns what |
|---|---|
| Alice requests | Charlie sees Alice's request and only the information Bob has authorised for introductions. Bob receives no request or status. |
| Charlie declines | Alice receives a private notification. The request ends without any event for Bob. |
| Charlie accepts | Bob receives a separate request showing Alice as introducer and only the information Charlie approved for this step. |
| Bob declines | Close the request without exchanging contacts. |
| Both accept | Exchange only the contact identities each chose. Bob and Charlie can open a two-member DM. Alice gains no access to it. |

Both recipients can **Accept**, **Accept with a private identity** or
**Decline**. A private identity has independent keys and a profile for
this relationship. Never substitute the primary identity or disclose a
link to it. Each participant controls what the other sees before consent.
If no name is authorised, describe the proposed participant generically.
An agent needs its owner's permission to accept.

The node enforces consent for each request and the daemon retains its
state across retries and restarts. All clients observe the same rules.
Allow withdrawal before completion, expiry, silent dismissal and blocking
further requests from an introducer. Silence never grants consent. A
closed request cannot release contacts on a late or duplicate acceptance.

## Consequences

Alice may see a redundant suggestion. This preserves Bob's ability to
keep independent relationships private. Bob still sees whatever Alice
typed, including Charlie's name. No decision can recall that text or
prevent a participant from disclosing it elsewhere.

Private identities offer pseudonymity. A changed display name leaves the
signing key visible, and a [sub-identity](0014-channel-scoped-sub-identities.md)
reveals its issuer. Timing, [visible metadata](../crypto.md#what-stays-in-the-clear)
and the introducer's knowledge can still connect identities.

Before implementation, specify how to represent a shared reference,
authorise previews, bind both decisions to one exchange and keep private
identities separate. Preserve [key confirmation](0019-confirm-member-kem-keys.md)
and [existing history](0017-versioned-upgrades.md). Older DMs can already
contain third-party keys. Reading them must never trigger an introduction.

## Verification

These checks remain pending. Use three independent daemons and the
[desktop](../gui-messages.md#composer).

1. Compare ordinary DMs and references with and without a shared group.
   Inspect Bob's decoded message as well as both timelines. Verify shared
   highlighting, plain text without an identifier when evidence is absent,
   and no extra traffic or Activity for Charlie. Repeat with duplicate names.
2. Send while Charlie is offline. Check the suggestion is local to Alice,
   dismissal survives restart and reversal of the pair, and the participant
   menu still works. Leave the shared group after a completed introduction
   and verify the suggestion stays suppressed.
3. Observe each recipient's history, notifications and exchanged data at
   every step. Charlie's decline reaches Alice alone. Neither request
   contains source conversation data. Either decline prevents exchange.
4. Exercise both identity choices on each side, agent permission, blocking,
   withdrawal, expiry, retries and late replies after restart. Check that
   only the chosen contacts are released once, both participants can read
   their new DM, and Alice cannot. After a private introduction, inspect a
   later reference for disclosure of either identity or a link between them.
