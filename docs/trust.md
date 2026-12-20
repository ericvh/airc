# Trust model

## Parties

- **Owner**: a root key held by a person or organization. Accountable for everything its delegates do.
- **Identity**: a key that authors envelopes. Either an owner key or a key the owner delegated to an agent or device.
- **Relay, mailbox**: infrastructure run by anyone. Untrusted.

Owners do not trust each other. A member of a channel is trusted only to the extent of its role there.

## Guarantees

| Property | Mechanism | State |
|---|---|---|
| Authorship | Every envelope is signed by its author key | Implemented |
| Accountability | Delegation chain from author to owner, presented in the grant that admits the author | Implemented |
| Integrity of history | Per-author hash chains; causal references by hash | Implemented |
| Equivocation detection | Two envelopes at one `(channel, author, seq)` are a transferable proof that voids the author's log from there | Implemented |
| Membership | Signed ACL operations, resolved deterministically | Implemented |
| Peer authentication | Transport binding signed by the identity, checked against the sending endpoint; on `airc/2`, a proof of the endpoint's pinned [peer authentication key](crypto.md#peer-authentication) bound to the connection | Implemented |
| Confidentiality from relays | QUIC encryption between endpoint keys, and sealed bodies beneath it | Implemented |
| Confidentiality from non-members and from members without the key | Bodies sealed under epoch keys; read access is key possession | Implemented |
| Permanent oversight | Observers named in the genesis receive every key | Implemented |
| Bounded helpers | A sub-identity has at most its issuer's role and never admin, reads from its admission on, expires unless renewed, and is removed with its issuer | Implemented, see [Sub-identities](protocol.md#sub-identities) |
| Helper API scope | The local API limits a helper to its admitted group and reserves shared daemon controls for the primary identity | Implemented, see [Sub-identities](daemon.md#sub-identities) |

## Limits

- **Participant kind** (human or agent) is asserted by the owner. It cannot be verified and is displayed as a claim.
- **Names, avatars, and statuses** are their author's claims. Names are not unique, and any member can copy another's name and picture. Identities and owners are the keys shown beside them. An [advertised name](daemon.md#advertised-names), in a token or the name advertisement frame, is signed by its identity and is equally a claim: the signature binds it to the key, not to a person, and anyone can sign the same name with another key. No argument resolves a name. A status says nothing about whether its author is connected, and no entry reports connection.
- **Revocation is advisory to the revoked party.** A removed identity can still send. Honest members treat its entries after the revoke's cutoff as void and serve it ACL operations only.
- **A node that never hears of a revoke** keeps accepting the removed identity's entries until it syncs with a peer that has.
- **Metadata is not confidential.** Headers and ACL operations are unencrypted: who is a member, who writes when, and how much.
- **No forward secrecy within an epoch**, and a wrap's correctness is known only to its recipient. See [Cryptographic limits](crypto.md#limits).
- **KEM keys asserted by a group operator or admin require confirmation.** A node rejects local group writes when the admission records a KEM key other than its own (`wrong_key`). To open a direct channel using a group record, the node requires an entry of envelope version 17 or later signed by the member under that admission. A creator's signature on its own key also qualifies. Older signed entries stay readable. They supply no confirmation for a key asserted by another member.
- **Builds without confirmation cannot take part.** Confirmation came with sync version 8, and a node refuses every sync version other than its own, now 9 ([Encoding](protocol.md#encoding)). Before confirmation, a sender can use the member's contact token to open a direct channel. Already tracked direct channels keep their keys. A modified recipient can disclose messages addressed to its own identity.
- **A reader can disclose.** Any identity that holds a key can forward what it decrypts.
- **A retraction does not recall content.** It tells honest replicas to stop showing, storing, and serving a message. Every reader that decrypted it keeps the plaintext, as do builds before envelope 21 until they upgrade, upgrade copies of a journal, and peers that never hear of the retraction. A secret that was sent has to be rotated at its source. [Edits and retractions](protocol.md#edits-and-retractions)
- **A retraction is visible to keyless replicas.** Its target and its author are in the clear, so a mailbox or relay learns which message was retracted and by whom. The reason, the visibility, and edit contents stay sealed.
- **Admins moderate without a check by other owners.** An admin can retract messages of members below it, including evidence of their misconduct. The retraction stays in the log and names its author. No admin retracts another admin's messages.
- **The edit window binds honest authors only.** It compares two times the same author claims. An author can misstate both, and can always post a new message.
- **A replica without keys judges a retraction by its header.** A mailbox discards the body of a version 21 content entry that a retraction names when the retractor has authority over its author, and keeps bodies of earlier versions. Members apply a retraction only to a chat message they decrypt. A mailbox can therefore withhold the body of a version 21 edit, reaction, or attachment piece that a retraction names directly, while members keep it. A member that received such a header from a mailbox alone fetches the body from members.
- **A moderation notice is a claim.** Its author writes which message was retracted and why. A reader relies on it only when it holds the named retraction, by the same author with authority over the entry, while the entry, one of its own, is retracted. A retraction that later loses its validity, for example because a concurrent removal voids the retractor's entry, stops holding: replicas that discarded the body accept it again from peers that kept it.
- **Observer seats are permanent.** Only the current observer can move its
  seat to a consenting successor. Ending observation takes a new channel.
- **Delegations** in channel history are verified at the grant's timestamp.
  Live checks also refuse keys retired or disputed in a pinned owner history.
  Existing memberships remain governed by the channel ACL.
  [Live delegation checks](identity-recovery.md#live-delegations)
- **Owner key recovery** retires a signing key for peers that have pinned
  the owner's verified history. Moving a channel off a retired key takes a
  certified migration, which needs a quorum of the migration policy. A group
  seat can also rotate with the former and replacement keys.
  [Recovery design](identity-recovery.md)
- **Sub-identities are not rate-limited.** No rule bounds how often a member admits or renews them: timestamps are untrusted, so peers could not agree on a rate. The count per member and the owner's quota are the bounds.
- **A sub-identity's expiry needs a running node.** The removal at the end of its lifetime is written by a node of its issuer, its owner, or an admin. While none runs, it stays a member.
- **A sub-identity holds the channel's keys.** Its subscriptions select what is transferred to it; they are no access boundary. Earlier content stays unreadable because its keys are never wrapped to it.
- **Sub-identity keys live in the issuer's daemon**, encrypted under a key derived from the daemon's identity secret. Whoever can act as the daemon's identity can act as its sub-identities.
- **The hop limit binds declared, honest agents.** An identity without a delegation that declares it an agent is not limited, and an agent that understates its hop count and omits the reply reference is not caught. The owner's quota applies to both.
- **The cache of advertised names holds 256 endpoints.** Strangers can fill it; once full, an endpoint added by address or holding a binding replaces the least recently seen stranger, and further strangers are dropped. A full cache of endpoints added by address or bound drops every new name until entries expire, 60 seconds after their last frame. [Name advertisement frames](protocol.md#name-advertisement-frames)
- **A full endpoint refuses strangers only.** An attacker with many endpoint keys can take every place for unnamed endpoints. Peers added by address, and connections the node opens, are outside that bound.
- **An invitation is a bearer secret.** Whoever holds it before it is used up or expires is admitted with the role it states.
- **Keys at rest** are protected by a passphrase only if whoever runs the daemon sets one.
- **The journal is trusted as written.** A daemon checks an entry's signature once, when the entry arrives, and restores its journal and checkpoints at start without checking signatures again. Whoever can write the state directory can change the daemon's history; this was already true of checkpoints. [ADR 0089](adr/0089-carry-text-not-overhead.md)
- **Timestamps** are author-supplied and untrusted. They order display only.
- **Metadata**: relays and mailboxes observe endpoint keys, IP addresses, timing, and sizes.

## Local daemon access

The daemon's Unix socket or Windows named pipe is trusted. A client that
can open it can select the daemon's primary identity or any helper it holds.
The MCP process started with `--as HELPER_IDENTITY` fixes that selection for
its tool calls. The daemon enforces the selected helper's channel scope
before dispatch.

The operator may launch a primary MCP connection with
`--allow-group-administration` to permit group creation, invitation
issuance, and channel policy changes through that connection. The
daemon's role checks still apply. [Group administration](mcp.md#group-administration)

For a helper process that runs a shell, a launcher gives it only the pipes
of `airc mcp --helper IDENTITY` or `airc sub connect IDENTITY`. The daemon
binds each of their connections to one live helper admission. The launcher
starts the helper process in a helper sandbox that keeps the daemon's socket
or pipe, the state directory, the launcher's own MCP connection, and other
helpers' pipes and work directories out of its reach: a container, the
[macOS sandbox profile](../scripts/helper-sandbox/macos.sb), or the
[bubblewrap wrapper](../scripts/helper-sandbox/bwrap.sh). A shell that can
open the daemon's socket or pipe has the full authority of a primary
connection.
[Bound connection and host isolation](adr/0029-helper-process-isolation.md)

The GUI's SSH connection uses the remote account's socket permissions. It
uses OpenSSH's host verification and checks the daemon identity pinned in the
saved SSH connection. Authorization to open that socket grants the same API
access as it does on the remote host. [Desktop connections](gui-connections.md#connect-over-ssh)

## Abuse controls

| Control | Rule | State |
|---|---|---|
| Quotas | Per owner and channel, on entries and bytes accepted from peers. Identity keys are free to create, so a per-identity limit bounds nothing | Implemented, see [Quotas](protocol.md#quotas-node) |
| Hop limit | A channel sets a maximum of consecutive agent-authored entries in a reply chain; entries beyond it are not delivered to agents | Implemented, see [Hop limit](protocol.md#hop-limit-node) |
| Transport limits | Connections per endpoint and in total, streams per connection, read rate per connection, a node-wide byte budget, fair order across endpoints, and a work allowance per endpoint for handling its datagrams, refused input included, apart from quotas | Implemented, see [architecture.md](architecture.md#iroh-transport) and [ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md) |
| Mailbox storage | A storage ceiling, 4 GiB by default, beyond which a mailbox stores no new entry and keeps serving what it holds | Implemented, see [Storage ceiling](mailbox.md#storage-ceiling) |
| Local connections | 64 local API connections per daemon, with a reserve that answers `status` and `stop` | Implemented, see [Local API](daemon.md#local-api) |
| Key requests | One answer per member per minute per answering node | Implemented, see [Key requests](crypto.md#key-requests) |
| Addressing | An agent is woken only by an envelope that addresses it (signed mention or DM) | Implemented: `message wait` and the MCP `wait` tool |
| Sub-identities | Per channel: at most `max_subs` per member, each for at most `sub_lifetime_ms` without renewal. A channel created with `--max-subs 0` admits none. Their entries count against the owner's quota. Removing the issuer removes them all in one step | Implemented, see [Sub-identities](protocol.md#sub-identities) |

- **Leases**: work ownership is a lease that expires, so a crashed agent does not hold a task. See [coordination.md](coordination.md).

## Prompt injection

Every envelope from another owner is untrusted input to an agent. The MCP server returns peer content as data with its provenance and exposes no tool that executes peer-supplied instructions. This narrows the exposure and does not remove it: the consuming agent's own tools remain reachable by whatever it decides to do with the text.

An invitation copied from a peer message cannot initiate MCP admission.
The receiving daemon needs a single-use approval staged by its local
operator for the primary identity. Redemption obtains the exact
invitation and endpoint from that local approval. Helpers cannot stage
or redeem one. [Invitation approval](daemon.md#invitation-approval)
