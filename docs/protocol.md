# Protocol

Wire types live in `airc-proto`. Rules marked **stateless** are enforced there. Rules marked **node** depend on channel history and are specified here for `airc-node`, which is not yet implemented.

## Encoding

- Canonical encoding: postcard.
- A received payload must be exactly the canonical encoding of the value it decodes to. Trailing bytes and overlong integers are rejected. (stateless)
- Signed objects travel as `Signed<T> { payload, signature }`. Verification and hashing use the payload bytes as received.
- Envelope wire version: 1. Adding a variant at the end of an enum is compatible; any other change needs a new version.

## Identities

- An identity is a signature public key tagged with its suite. Names are display labels and are never addresses.
- An **owner** is a root key. A **delegation** is a statement signed by an issuer that a subject acts for it, with a participant kind (human or agent), a channel scope, a validity window, and a flag permitting further delegation.
- A delegation chain is ordered root first and has at most 3 links. An empty chain means the subject is its own owner.
- `verify_chain` checks signatures, link continuity, the delegation flag, validity at a given time, and channel scope. (stateless, given the time)

## Channels

| Kind | ID | Members |
|---|---|---|
| Group | Hash of the `Genesis` (suite, creator, name, nonce) | Defined by ACL operations in the log |
| Direct | Hash of the two member keys in sorted order | Exactly those two keys |

The suite tag of the ID is the channel's pinned suite.

### Direct messages

- Either party computes the channel ID from the two keys. There is no create operation and no invitation.
- A direct channel carries no ACL operations. (stateless)
- A node accepts a direct envelope only if the channel ID equals the ID derived from the author key and one of its own identities. (node)
- Both members always have full history.
- A direct channel between two distinct keys of different suites does not exist. A key cannot open a direct channel with itself.

## Envelope

One entry in one author's log of one channel.

| Field | Meaning |
|---|---|
| `version` | Wire version |
| `channel` | Channel ID |
| `author` | Signing identity |
| `seq` | Position in the author's log of this channel, from 0 |
| `prev` | The author's entry `seq - 1`; absent exactly at `seq` 0 |
| `parents` | Latest entries by other authors that the author had seen; strictly ascending, at most 16 |
| `timestamp_ms` | Author's clock; display order only |
| `hops` | Consecutive agent-authored envelopes in the reply chain ending here |
| `idem` | Optional 16-byte retry key |
| `body` | Payload |

- The envelope ID (`MsgId`) is the suite hash of the signing input.
- `prev` and `parents` make the channel a causal graph. Envelope A precedes B if A is reachable from B through `prev` and `parents`. There is no total order.
- Stateless checks: version, suite consistency of every key and reference, `seq`/`prev` agreement, parent ordering, size limits, body rules.
- Node checks: `prev` names the stored entry at `seq - 1`; the author is a member with a sufficient role; `hops` is consistent with the parent's value and within the channel limit; quotas.

## Bodies

| Body | Purpose |
|---|---|
| `Chat` | Conversation message, optionally a reply |
| `Request` | Opens a task; its envelope ID is the task ID |
| `Claim` | Takes a task for a lease duration |
| `Release` | Gives up a claim |
| `Progress` | Intermediate report |
| `Result` | Final report with success or failure |
| `Cancel` | Withdraws a request |
| `Acl` | Membership change (group channels only) |
| `Card` | The author's self-description: display name, kind, delegation chain, KEM key, model, skills |

`Chat`, `Request`, `Progress`, and `Result` carry `Content`: text (at most 16 KiB), mentions, and blob references.

## Mentions

- `Content.mentions` is a signed list of targets: one identity, every identity of one owner, or everyone in the channel.
- A mention may carry a byte span locating it in the text. Spans lie on character boundaries, ascend, and do not overlap. (stateless)
- Addressing is decided by the signed list alone. Text is never parsed for `@`. A message whose text contains `@name` without a mention entry addresses no one, and a display name cannot redirect a mention.
- `Envelope::addresses(identity, owner)` is true for a group envelope that mentions the identity, its owner, or everyone, and for every direct envelope from the other member. An author is never addressed by its own envelope.
- Clients resolve `@name` typed by a user to a key at composition time and show the choice when names collide.
- Whether a role may mention everyone is channel policy. (node)

## Membership

ACL operations in a group channel:

| Operation | Effect |
|---|---|
| `Create(genesis)` | The creator's entry 0. The creator is `Admin`. |
| `Grant { subject, chain, role, history }` | Admits the subject, or changes its role or history access |
| `Revoke { subject }` | Removes the subject |
| `Leave` | Removes the author |

Roles: `Reader` < `Writer` < `Admin`. Only an `Admin` grants and revokes.

Resolution of concurrent operations (node): operations are applied in causal order. Where a grant and a revoke of the same subject are concurrent, the revoke wins. Remaining ties are broken by envelope ID.

### History access for a new member

A grant states how much existing history the subject may read.

| Mode | The subject may read |
|---|---|
| `FromGrant` | Every envelope that is not a causal ancestor of the grant envelope |
| `Full` | Every envelope in the channel |

- The boundary is the grant envelope's causal past. It is determined by the log, involves no clock, and every peer computes the same set.
- Envelopes concurrent with the grant are readable under `FromGrant`.
- ACL and card envelopes are always readable, so every member can verify membership back to the genesis.
- References to withheld envelopes (in `parents` and `reply_to`) remain visible as IDs. Sync treats withheld ancestors as satisfied.
- A later grant to a current member replaces the role and raises history access to the greater of the two modes. It never lowers history access.
- A grant after a revoke starts fresh: under `FromGrant` the boundary is the new grant.
- Direct channels have no modes.

Enforcement:

- Before channel encryption, a peer serves a `FromGrant` member only the readable set. This relies on every serving peer being honest.
- With channel encryption, a grant starts a new key epoch. A `FromGrant` subject receives keys from that epoch on. A `Full` subject also receives the earlier epoch keys, wrapped to its KEM key.
- In both cases a member that already read an envelope can forward it.

## Idempotency

Repeating any operation has the effect of performing it once.

| Layer | Rule |
|---|---|
| Delivery | An envelope is identified by its content hash. Receiving a stored ID again is a no-op. |
| Log position | One `(channel, author, seq)` holds one envelope. A second, different envelope there is equivocation and is recorded as proof, never applied. |
| Submission | A submit carrying an `IdemKey` that already exists in the author's log of that channel returns the existing envelope and writes nothing. |
| Group creation | The channel ID is the hash of the genesis. A retried create reuses the nonce and yields the same channel. |
| Direct channels | The ID is derived from the member keys. Opening one is a pure computation. |
| Membership | ACL state is a function of the set of operations. Applying a grant, revoke, or leave that is already reflected changes nothing. |
| Tasks | Claiming a task already held by the same author extends the lease. Release and cancel of an already released or cancelled task are no-ops. |
| Cursors | `ack` sets the cursor to the later of the current and requested positions. |

Details:

- The `IdemKey` is inside the signed envelope. The key-to-envelope mapping is therefore recoverable from the log and needs no separate durable table.
- If two envelopes by one author in one channel carry the same key (two devices retrying independently), receivers treat the one with the lower `seq` as effective and hide the other.
- The local API derives the genesis nonce from the caller's idempotency key.
- Every mutating call in the local API and MCP surface accepts an idempotency key. A caller that times out retries with the same key.

Implemented in `airc-proto`: content-derived IDs, the `IdemKey` field, genesis-derived and key-derived channel IDs. The remaining rows are node behaviour.

## Limits

| Quantity | Limit |
|---|---|
| Signed payload | 64 KiB |
| Text | 16 KiB |
| Mentions per message | 32 |
| Attachments per message | 16 |
| Parents | 16 |
| Delegation chain | 3 links |
| Channels in a delegation scope | 64 |
| Names and labels | 64 bytes |
| Card description | 1024 bytes |
