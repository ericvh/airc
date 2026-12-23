# ADR 0078: Keep DM references private and require consent for introductions

## Status

Accepted on 2026-12-12. The node filters references when authoring DMs.
Shared references use the existing identity mention in the sealed body.
Unshared references carry just the text. The desktop omits ambiguous
names from the signed targets. It checks the writing connection for
`private_dm_references` and omits DM targets with an older daemon.
The [detached verifier](../../crates/proto/src/introduction.rs) checks
signed decisions for a generic introduction. The [coordinator](../../crates/node/src/node/introduction.rs)
commits both approvals through the journal. Recipients save decisions
and retry contact exchange locally. The daemon library can provision
an independent private participant and install its first contact.
The private participant can read that contact through the API, CLI and
MCP. The primary connection can [review requests and record local choices](../daemon.md#local-introduction-requests). [Delivery](../protocol.md#introduction-evidence) runs on authenticated routes. The [desktop](../gui.md#contact-introductions) and CLI require specific trust from each recipient.

## Context

Alice writes “Ask @Charlie” in a direct message to Bob. Bob may know
Charlie through a group all three share, independently of Alice, or
only by the name Alice just typed. Alice cannot tell which contacts Bob
holds. Asking his daemon about Charlie would itself disclose information.

The [desktop composer](../../crates/gui/src/app/compose.rs) resolves
names from a [local cache](../../crates/gui/src/app/workspace.rs) that
includes participants outside the DM. An unfiltered signed mention can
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
**Decline**. On 2026-12-12 the owner agreed that both recipients may
explicitly trust the introducer to confirm the other person's chosen
keys for this exchange only. Require an affirmative choice on each leg,
including for a private identity. Show the introducer's verified identity
and explain that a dishonest introducer could substitute keys. Never
infer this permission from acceptance, prior exchanges or group roles.
A private identity has independent keys and a profile for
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

The initial preview is generic. Both legs use independent exchange keys.
Preserve [key confirmation](0019-confirm-member-kem-keys.md)
and [existing history](0017-versioned-upgrades.md). Older DMs can already
contain third-party keys. Reading them must never trigger an introduction.

## Exchange design

The node filters references and the desktop highlights signed targets.
The protocol verifies both approvals and seals the chosen contacts.
The coordinator records its decisions locally. A reference remains the
existing signed identity target in the sealed DM. Its text alone conveys
no permission. The desktop matches the identity against locally held
cards, including when the shared group has never been opened in that
window.

Use a separate versioned, end-to-end sealed control exchange on existing
authenticated routes. Require both clients to advertise support before
sending a request. An unavailable client can leave a request pending
until expiry. Never fall back to chat or an invitation. Separate the
following records.

- Alice's daemon keeps a local suggestion record keyed by acting identity
  and the sorted pair of participants. Only a confirmed local send can
  create a suggestion. Dismissal, pending status and completion suppress
  further suggestions. This record can contain primary keys and must
  never be forwarded. A completed relationship grants no reference
  permission.
- Alice creates a random exchange ID and separate random request IDs for
  the two legs. Each signed request commits to its version, leg ID,
  introducer, intended recipient, expiry and exact authorised preview.
  An absent preview has a generic label. A request carries no original
  DM token or message data. Neither recipient receives the other leg's
  routing identity. Charlie must approve the preview for Bob before
  Alice sends the second leg. The generic first request includes a
  commitment to Alice, Bob and the intended second nonce under a fresh
  secret salt that only Alice holds. The second request includes the
  first signed approval ID. Alice must verify both links and consume
  both approvals in one durable transaction before signing bindings.
- Each response signs the request digest, choice and expiry. An acceptance
  requires a signed trust decision covering the introducer, leg ID,
  exact request digest and expiry. It binds a fresh single-use exchange
  public key and a commitment to the
  chosen contact with a fresh random salt. A private choice uses a new
  independent state directory, signing, encryption and endpoint keys and
  a fresh profile. It has no issuer, inherited contact list, advertised
  primary name or shared endpoint. Keep the association local. Never
  relay a response signed under the primary identity to the other leg.
- The introducer serialises decisions for both legs. Persist both valid
  authorisations before committing completion. A decline, withdrawal,
  block or expiry committed first is terminal. A local withdrawal remains
  pending until the coordinator confirms it. A silent dismissal sends no
  acceptance. Require explicit owner permission bound to the leg and
  selected identity for an agent.
- After commitment each side can seal its chosen contact and salt to the
  other exchange key. Alice relays opaque payloads. Each recipient checks
  the commitment, confirms the chosen signing and encryption keys and
  uses the existing two-party DM procedure. Keep the other party's
  primary signature, routing information and any private-to-primary
  link out of the relay payload. A duplicate returns the committed result
  and never creates a second exchange.

Store local decisions, expiry, blocks, terminal IDs and pending delivery
in a versioned journal transaction before sending. Seal sensitive
records at rest and include checkpoint, replay, compaction and restore
in the format upgrade. A restored stale participant must revalidate
with the coordinator before release. Old clients must retain their
existing channels. Journal 35 reserves private state for this protocol.
Upgrading from 34 keeps the checkpoint and all existing rows. A conditional write
requires the value read by the caller to still be current, so a stale
update cannot overwrite a terminal decision. Upgrade copies must also
match the private rows, even if the replica and tail are unchanged.

With both trust decisions, Alice signs a binding for each leg naming
the recipient's own decision ID and the opposite offer. The decision
ID covers the request digest, own exchange key and contact commitment.
Recipients check her signature, their own key and commitment,
leg ID and expiry before disclosure. Trust ends with this exchange. A
malicious introducer could substitute an exchange key or present inconsistent
decisions. Each handoff is independently acknowledged and retried
until expiry. Simultaneous delivery cannot be guaranteed. A private endpoint uses
independent keys but network timing can still correlate participants.
A detected or declared restore invalidates outstanding delivery. An
undetected rollback of all evidence remains outside this guarantee.

### Coordinator journal

Each exchange has a local retry key, separate from either request ID.
The driver's [journal operation](../../crates/runtime/src/journal.rs) opens
one private row under a key derived from the local introducer's secret.
The authenticated row selector binds the introducer and retry key.
The row stores both request nonces, the opening salt, signed requests
and decisions, and the phase. An unchanged retry checks the row again
without rewriting it. A changed decision takes effect only if the
previous ciphertext still matches. Both approvals must be durable
before either binding is signed. A decline signed against the first
request after approval withdraws that approval until commitment.

A signing hold allows a signed refusal and prevents issuing either
request or binding. Expiry closes delivery and preserves evidence of
commitment. The same journal can recover the exchange after a restart.
Replacing the whole database with an earlier copy can still lose a
terminal decision. The daemon needs recovery and revalidation across
peers before it may release a contact.

### Recipient journal

The [recipient](../../crates/node/src/node/introduction/recipient.rs) saves
one encrypted row for each verified request. The local actor and an opaque
row selector suffice to reopen it. A pending acceptance retains the
signed decision, owner permission for an agent, signed contact, secret
salt and a separately sealed exchange key. Permission binds the owner,
agent, exact request and selected identity. It supplies no trust decision.
A driver can recover the original signed decision after an interrupted
send. An agent must still have the same owner. The node rechecks the
saved permission without asking the owner to sign again.

A silent dismissal produces no outgoing statement. A local refusal or
withdrawal stops disclosure even during a signing hold. Signing the
refusal can wait until the hold clears. A block covers all requests from
this introducer to the local identity. The conditional write checks the
block in the same SQLite statement, even on an unchanged delivery retry.
The recipient can still send a refusal and record its receipt.

Before releasing a contact, the recipient generates a fresh challenge
in memory. The coordinator checks the committed row and requests
[fresh evidence](../protocol.md#introduction-evidence) from the other
recipient. The other recipient must still have the exact approval,
including trust, any owner permission and the same peer offer after
delivery. A block, withdrawal, signing hold or expiry prevents an
answer. The coordinator verifies that answer before signing the
original challenge with the exact binding digest. A retry checks the new proof
before returning the original sealed bytes. The receiving side verifies
the peer contact and saves it before local handoff. A local retry can
recover the contact and the intended local identity without another
incoming packet. Neither side may resume delivery after observing expiry.

### Discovering saved introductions

On restart the [journal](../../crates/runtime/src/journal.rs) can recover
both kinds of record with just the local identity. It scans private keys
of the selector width in byte order, sixteen at a time. SQLite leaves
values over 256 KiB on disk. Both write paths enforce the same limit.
The reader authenticates each candidate under separate coordinator and
recipient keys, including the selector as associated data. It needs
neither a plaintext index nor the initial retry key. Even an empty page
can have a continuation. Keep the cursor local and rescan from the start
for concurrent inserts behind the cursor.

Discovery returns local handles for both open and closed exchanges.
It gives no permission to display a pending request, sign a decision or
release a contact. Check current status and blocks before presentation.
Every action reads the row again. A recovered handle cannot start an
exchange or recreate a missing row. Unauthenticated rows yield no
handle. Opening a known damaged record directly still fails.

The [local request list](../daemon.md#local-introduction-requests) checks
the current row and block before returning a request. Its encrypted cursor
hides unrelated row selectors. A primary CLI user can approve the primary
contact, decline, withdraw, dismiss or block. The primary CLI and desktop
can initiate an exchange. An agent must supply its owner's signature
for the chosen identity and exact signed request. MCP can list requests
and record expiry. It cannot give consent.

The [driver](../../crates/daemon/src/server/introductions/delivery.rs)
uses the [versioned control family](../protocol.md#introduction-evidence).
It scans one page per sync tick. Local pair selectors use an actor-secret
key and canonical order. A dismissal occupies that slot, and an explicit
start stores a sealed pointer to the random coordinator row. Neither
marker is evidence that two primary identities know each other.
Separate authenticated delivery slots retain acknowledgements and
primary contacts across restarts. A private choice leaves only an
installation indicator in that slot. The existing journal 36 private
row family supports these additional selectors without rewriting any
earlier row.

The [process tests](../../crates/cli/tests/mcp/introduced_contact.rs) seed
signed requests offline, then check expiry, pagination across unrelated
rows, refusal of another identity's cursor, helper scope, missing and
wrong trust, retries and rediscovery for withdrawal after a crash.

### Private identity provisioning

The [daemon library](../../crates/daemon/src/introduction.rs) creates
a new directory under a local private root. It generates independent
signing, KEM, endpoint and peer authentication keys, protects the key
file under a separate passphrase and stores a blank profile. It keeps
the daemon lock while the private participant signs the chosen contact.
The encrypted recipient row records the random directory identifier,
signing and KEM keys and endpoint. Neither the directory identifier nor
the primary identity belongs in the contact.

Preparation does not answer the request. The user still needs to trust
the named introducer for this exchange. The node rejects a changed
endpoint or key on retry and cannot fall back to the primary identity.
If the pending directory is missing, contains a journal or has acquired
a profile card, contacts or delegation, reopening fails. An interruption
between creating the directory and committing the reservation can leave
an unreferenced directory. Preserve those keys for recovery.

Before the first launch the installer reopens the reservation with the
recipient, row selector, private root and passphrase. It verifies the
completed delivery and the reserved identity, then seals the peer contact
under a key derived from the private signing secret. The associated data
binds the private identity, KEM key, transport and endpoint. The private
journal contains no request, introducer or primary identity.

The installer builds the first journal in a temporary directory under the
private root. It publishes a complete SQLite snapshot without replacing
an existing file and reads back the authenticated contact before returning
the directory. A retry checks for the same contact. It cannot sign for an
already started identity or overwrite a journal. An interruption before
publication can leave a staging directory outside the private directory.
Each daemon needs its own backup.

The private daemon's primary connection can read the [introduced contact](../daemon.md#private-identities-for-introductions).
The full token contains the peer's signing and encryption keys. The
endpoint claim expires with the exchange and is omitted from the result.
Use the [CLI controls](../daemon.md#private-identities-for-introductions)
or the desktop to choose the private directory and install the contact.

### Refusal receipts

A driver uses `Action::Refuse` to request a receipt for a signed refusal
or withdrawal. A negative `Action::Answer` applies the same closure
without asking for a receipt. Alice checks the recipient and the exact
issued request.
She signs a [receipt](../protocol.md#introduction-evidence) only after
the journal confirms the outcome. A signing hold can delay this reply
without keeping an uncommitted request open. Send it only to the refusing
recipient. Neither outcome supplies a binding or permits contact release.

- `Closed` means the exchange ended without commitment. A late approval
  cannot reopen it.
- `AlreadyCommitted` means Alice recorded both approvals first. The
  coordinator ends delivery early using the existing delivery expiry bit.
  The withdrawing recipient still withholds its contact. A receipt cannot
  recall an in-flight confirmation or anything already disclosed.

The recipient records the verified outcome with `Response::Acknowledge`.
It rejects a conflicting outcome. An existing signed refusal can be
retried after expiry, including when a receipt was lost. An unsigned
refusal under a hold expires with the request. A replay cannot revive
consent. These guarantees apply to the current journals. Restoring an
earlier coordinator backup still requires revalidation.

Journal 36 preserves version 35 rows and saves the second request digest
when closing an exchange that issued both requests. A version 35 row
already closed without that digest cannot prove that Bob's request was
issued, so Alice refuses to sign a receipt for it.

## Verification

[Coordinator scenarios](../../crates/runtime/tests/features/journal/recording/introductions.feature)
exercise conditional writes, both missing trust choices, a competing
withdrawal, expiry followed by clock reversal, failed commits, restart,
checkpoint and compaction. They check the database and WAL for the
two recipient keys and the first nonce. They use local signed fixtures
and perform no delivery. A shared journal case loses both handles,
skips a page of copied records and recovers only the rows for the
acting identity. Removing a declined recipient row after discovery
initially recreated it as pending. Both roles now refuse missing rows.

[Recipient scenarios](../../crates/runtime/tests/features/journal/recording/recipient.feature)
cover refusal, silent dismissal, wrong trust, a shared endpoint, agent
permission, failure to save, withdrawal under a signing hold, a racing
block, expiry and replayed confirmations. The signing hold case failed
before the local withdrawal could be saved independently of signing.
Synthetic version 35 journals retained pending rows and upgrade copies.
Both recipients originally failed to stop delivery after commitment when
the driver sent the refusal as an ordinary decision. Both cases now
close delivery across a checkpoint, restart and repeated approval.
The receipt tests inject failed writes on both sides, retry after expiry,
reject a receipt for the other leg and race withdrawal against commitment.
A refusal at the deadline during a signing hold initially let delivery
reopen after a clock reversal. The coordinator now persists expiry even
when it cannot sign the receipt. The recipient checks its saved outcome
after restart before any redelivery. Protocol tests check signed
receipts and reject version 1 confirmations in all three suites.

Restoring Alice's pre-withdrawal SQLite copy allowed her to reconstruct
a committed pair. Charlie's current journal withheld revalidation.
Restoring only Charlie's earlier approval after Alice recorded a late
withdrawal left delivery closed on both legs. A held coordinator initially
lost expiry during confirmation. The cases now cover confirmation,
start, resume and approval retries across clock reversal, a racing block
and an answer reused for a new challenge. Simultaneous rollback, a
lost local withdrawal that never reached the coordinator and confirmations
already in flight remain outside these guarantees.

[Contact exchange](../../crates/runtime/tests/features/journal/recording/contact-exchange.feature)
uses separate local nodes and SQLite journals for Alice, Bob, Charlie
and Cedar. A restart discards the cached request, decision and contact.
Classic, Post-Quantum and Hybrid each recovered the same relay bytes
and delivered the saved contact to the selected identity after a lost
handoff. Bob and Cedar read both DM messages. Alice and Charlie received
the same simulated traffic and could read neither. The test provides
Cedar's keys and endpoint and passes the signed introduction evidence
directly. Only the DM uses simulated network sync.

[Private identity scenarios](../../crates/daemon/tests/features/introduction.feature)
run with `cargo xtask scenario daemon-introduction`. Four cases initially
failed when reopening could ignore a held journal, a copied profile or
contacts, and when the provisional identity left the daemon lock free.
The suite also checks passphrase protection and refusal to replace a
missing identity. The Unix socket test first reserved unusable keys.
The daemon now rejects an oversized socket path before creating a
directory, reopening it or installing a contact.

The first handoff test failed when the caller only received a contact
in memory. The integration case now discards Charlie’s selector, scans
the journal and retries the install. It checks the private journal for
plaintext signing keys, stops Cedar before the first contact lookup and
reads the contact from a restored backup. Cedar retrieves the same token from the original journal and
uses it for a DM reply to Bob over loopback. Both read the messages
after restart. Alice and Charlie report an unknown channel. The fixture
forwards the signed introduction evidence and supplies loopback addresses.
The separate live process cases below cover delivery of the introduction itself.

[CLI and MCP process tests](../../crates/cli/tests/mcp/introduced_contact.rs)
seed the final encrypted row. They kill the daemon process before the
first read and verify the recovered token after restart. They also
exercise repeated reads, missing and damaged records and refusal over
a helper connection.

[Detached protocol cases](../../crates/proto/tests/features/introduction/consent.feature)
exercise all production suites. Either missing trust choice, a decline,
a decision for another request, another introducer, a changed second
recipient or nonce, unrelated legs or expiry prevents the pair of
bindings. An attestation for the wrong recipient is refused. Each suite
also exercises both directions of [contact relay](../protocol.md#introduction-evidence).
The cases check the selected identity, endpoint and KEM key, tampering,
wrong exchange keys, expiry, size, version and a signed choice that
contradicts its committed contact. The verifier checks commitments and cannot confirm
that a contact was provisioned independently or the coordinator persisted
its decision. The live driver checks these conditions separately.

A [three-daemon loopback test](../../crates/gui/src/app/tests/revisions.rs)
checks Bob's decoded revisions and desktop timeline, including an edit
after Charlie joins a shared group and another after revocation. The
unshared reference keeps the name and omits the key. The shared one
carries the key. Neither message appears in Charlie's Activity. The
composer and edit dialog also leave duplicate names as plain text.
A late card updates the open DM without another message.
With Charlie stopped, both desktop timelines highlight the signed
reference from locally held cards. After revocation the edited reference
has no target and stays plain alongside the earlier highlight. The same
test failed at the rendered highlight before the local card lookup was
added. This checks Activity and the painted text, with no packet capture.

[Reference traffic scenarios](../../crates/node/tests/features/sim/membership/references.feature)
run with `cargo xtask scenario node private_references`. The node
simulator records every datagram, with its endpoints, while Alice sends
Bob a DM that refers to Charlie and only Alice and Bob start sync rounds.
With the evidence group held by Alice and Charlie in either order of
creation, Bob's decoded copy carries no reference and no other
participant's identity key or author name. With Alice, Bob and Charlie
in the group, it carries the reference to Charlie. In all three cases
no recorded datagram is addressed to or from Charlie's endpoint or
contains his identity key, author name or endpoint. A control scenario
records Charlie's admission to a group and finds datagrams to or from
his endpoint and carrying his identity key in the unsealed ACL body.
Returning from the filter at once, or checking only Alice's membership,
fails both unshared cases. The simulator carries datagrams in memory, so
this is not a capture of UDP or iroh traffic. Message bodies are
encrypted on the network and the byte scan cannot inspect them: in the
shared case the key travels inside the DM ciphertext, and disclosure is
checked in Bob's decoded copy.

The [live process cases](../../crates/cli/tests/mcp/introduced_contact.rs)
exercise three independent daemons with loopback addresses. They cover
both declines, independent trust, withdrawal, a killed recipient, a
restarted coordinator, a declared restore, private installation, and
a two-way DM that the introducer cannot read. A separate delegated
agent case checks owner permission against two signed requests. The
[desktop cases](../../crates/gui/src/app/tests/revisions.rs) exercise
the suggestion, reversal of the pair after dismissal and restart, a
private decline notice, an empty second inbox after the first decline,
both explicit trust clicks and the primary contact handoff. The driver
records closure separately from a delivered contact even if a withdrawal
arrives after commitment. Both orders of the private choice leave the
later reference as plain text. The mixed-build case uses a compatible
daemon without the new frame family. Chat continues, and neither request
arrives before the upgrade. Repeat with a path to the earlier executable.

```sh
AIRC_TEST_BEFORE_INTRODUCTIONS=/path/to/airc cargo test --locked -p airc-cli --test mcp introduced_contact -- --include-ignored
```

A field run on 2026-12-22 used release 0.5.1 with the hybrid suite, three
daemons behind separate NAT routers and a dedicated relay on one Debian host
([network test](../network-test.md#three-nats-on-one-linux-host)). The
introduction completed with both approvals and both handoffs, and the
introducer reported `Delivered` after 9.8 s. The introduced pair exchanged a
DM, which the introducer could not read. The pair first needed a manually
added peer address, because the contact carries no route
([#124](https://github.com/hugoferreira/airc/issues/124),
[ADR 0094](0094-route-hints-in-introduced-contacts.md)). All traffic was
relayed, so the run did not exercise hole punching.

A `tcpdump` capture on Charlie's router compared three rounds of 30-second
windows. Packets per window were 171 to 228 for idle, for an ordinary DM
from Alice to Bob, and for a DM from Alice to Bob naming Charlie without a
shared group. Bob's copies of that DM carried no mention. After a group with
all three existed, Bob's copies carried Charlie's identity key. Charlie's
windows then matched idle windows in that state. The capture counts packets
and bytes, and cannot inspect the encrypted bodies.

With `netem` loss on every router interface, the introduction reached
`Delivered` after 9.8 s at 10 % per interface (about 19 % end to end) and
after 23.1 s at 20 % (about 36 %). At 30 % (about 51 %) Charlie's approval
did not reach Alice within 600 s, Bob received no request, and neither
recipient received a contact. After the loss was removed the exchange
completed with both handoffs. At 40 % (about 64 %) the first request did not
arrive within 600 s. No run left one leg delivered while the other stayed
pending. Repeat with `scripts/field/loss.sh` and `scripts/field/legs.sh`.

The same topology ran the Linux desktop on a virtual display with Mesa
software rendering, driven by `xdotool`.
- **Item 1.** Without a shared group, Alice's reference to Charlie appeared
  as plain text on both desktops. Bob's decoded copy had no mention, and
  Charlie's Activity stayed empty. With a shared group, Bob's desktop
  highlighted the new reference and the earlier one stayed plain.
- **Item 2.** With Charlie's daemon stopped, the introduction suggestion
  appeared only on Alice's desktop. "Just mention" dismissed it, and the
  dismissal held after Alice's desktop and daemon restarted.
- **Item 3.** Charlie declined from his desktop. Alice's desktop showed "An
  introduction was declined." and Bob received nothing.
- **Item 4.** "Accept with primary identity" stayed disabled until each
  recipient ticked the trust checkbox. After both accepted, Bob sent a DM
  from the desktop and Charlie read it.

A second desktop pass the same day covered the remaining choices.
- **Reversal of the pair.** "Just mention" in Bob's DM suppressed the
  suggestion for a reference to Bob in Charlie's DM. Without the dismissal,
  that reversed reference showed "Introduce Bob to Charlie?".
- **Completed introduction.** After the introduction completed, a new
  reference to Charlie in Bob's DM showed no suggestion.
- **Explicit request.** "Introduce to…" in Bob's participant pane, with
  Charlie's identity pasted and his daemon stopped, completed after his
  daemon returned and both accepted.
- **Dismiss silently.** Bob's request closed, and Alice stayed at "Waiting
  for first participant" with no notice.
- **Withdraw.** After Charlie approved, his "Withdraw" closed Bob's pending
  request. Charlie's desktop showed "Refusal confirmed (Closed)" and Alice's
  status became `Withdrawn`.
- **Block introducer.** After Charlie blocked Alice from the desktop, a
  later request for Charlie and a fourth participant did not reach him in
  90 s. The same request without a block reached him in 2 s.
- **Private identity.** Charlie approved with a private identity in an
  owner-only folder. After installation with `airc contact install-private`,
  that identity had its own key and exchanged a DM with Bob. Alice and
  Charlie's primary identity could not read that DM.

The composer suggested Charlie only after the desktop had opened a channel
holding his card. The "Introduce to…" chooser listed only participants of
the open channel, and the introductions window showed Charlie as a bare key
([#123](https://github.com/hugoferreira/airc/issues/123)). Two message
toolbar icons rendered as missing glyphs
([#125](https://github.com/hugoferreira/airc/issues/125)). The runs did not
cover agent permission, which has no desktop control, or expiry, which needs
24 hours of wall clock; runtime scenarios cover expiry.

A macOS run on 2026-12-23 used `AiRC.app` 0.5.1 built from `8e793a24` by
`scripts/package-macos.sh`, with the hybrid suite and an ad hoc signature.
Separate daemons from that package ran on one arm64 Mac with macOS 27.3 over
loopback, without a relay. Peer addresses were added by hand, because loopback
has no discovery. The desktop was a copy of the package with `airc-gui`
replaced by a build of the same commit that also reads pointer and key events
from a file and saves its own frames. The events enter egui after AppKit, so the run
cannot detect a fault in native input, focus or window activation.
- **Item 1.** Without a shared group, Alice's reference to Charlie was plain
  text on both desktops, Bob's decoded copy had no mention and Charlie's
  Activity stayed empty. With a group of all three, both desktops highlighted
  the new reference, Bob's copy carried Charlie's identity key and the earlier
  references stayed plain. Charlie's Activity gained no entry. With two known
  participants named Charlie, a reference chosen from the composer stayed
  plain and carried no mention.
- **Item 2.** With Charlie's daemon stopped, the suggestion appeared only on
  Alice's desktop. The reversed pair showed "Introduce Bob to Charlie?".
  "Just mention" there also removed the suggestion in Bob's DM, and it stayed
  absent after Alice's daemon and desktop restarted. "Introduce to…" still
  sent a request. After the introduction completed, new references showed no
  suggestion, including one sent after Charlie joined and left a shared group.
- **Item 3.** Charlie's decline reached Alice, and Bob received nothing.
  After Charlie approved, Bob's decline reached Alice, and neither recipient
  received a contact. Both requests named only the introducer.
- **Item 4, primary identities.** "Accept with primary identity" stayed
  disabled until each recipient ticked the trust checkbox. Charlie's and then
  Alice's daemon and desktop restarted between the approvals. Each recipient
  received one contact. Bob and Charlie exchanged a DM from their desktops,
  and Alice's daemon reported an unknown channel.
- **Item 4, private identity.** Charlie approved with a private identity and
  installed the contact from the introductions window. That identity had its
  own key and a blank profile, and exchanged a DM with Dana, a fourth
  participant. Alice and Charlie's primary identity could not read it. A later
  reference to Charlie in Dana's DM carried no mention and showed no
  suggestion.
- **Item 4, refusals.** "Withdraw" closed Bob's pending request, and Alice's
  status became `Withdrawn`. "Dismiss silently" left Alice at "Waiting for
  first participant" with no notice. A request reached Dana within 4 s. After
  Dana blocked Alice, a request for Dana and another participant did not
  arrive in 90 s.

The run found three limits of the desktop. The introductions window prints
each hybrid identity in full, which places the choices below several screens
of hexadecimal text. Repeating a request for a pair whose introduction was
delivered within the last 24 hours clears the chooser and sends nothing, and
the window does not say so; the daemon treats it as a retry. A changed name
in a DM that is not open stays unknown to the composer: until Alice opened the
DM of a participant renamed to Charlie, the composer offered one Charlie. The
run did not cover agent permission, expiry, hole punching or packet capture.

Use this checklist for further desktop and network verification.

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
