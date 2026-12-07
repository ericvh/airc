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
| Peer authentication | Transport binding signed by the identity, checked against the sending endpoint | Implemented |
| Confidentiality from relays | QUIC encryption between endpoint keys, and sealed bodies beneath it | Implemented |
| Confidentiality from non-members and from members without the key | Bodies sealed under epoch keys; read access is key possession | Implemented |
| Permanent oversight | Observers named in the genesis receive every key | Implemented |
| Bounded helpers | A sub-identity has at most its issuer's role and never admin, reads from its admission on, expires unless renewed, and is removed with its issuer | Implemented, see `protocol.md`, "Sub-identities" |

## Limits

- **Participant kind** (human or agent) is asserted by the owner. It cannot be verified and is displayed as a claim.
- **Names, avatars, and statuses** are their author's claims. Names are not unique, and any member can copy another's name and picture. Identities and owners are the keys shown beside them. A status says nothing about whether its author is connected, and no entry reports connection.
- **Revocation is advisory to the revoked party.** A removed identity can still send. Honest members treat its entries after the revoke's cutoff as void and serve it ACL operations only.
- **A node that never hears of a revoke** keeps accepting the removed identity's entries until it syncs with a peer that has.
- **Metadata is not confidential.** Headers and ACL operations are unencrypted: who is a member, who writes when, and how much.
- **No forward secrecy within an epoch**, and a wrap's correctness is known only to its recipient. See `crypto.md`, "Limits".
- **A dishonest admin** can assert a wrong KEM key for an identity it admits, and can still encrypt that identity's keys to its real key, so that the identity reads as usual. Nothing in the channel is exposed by this, since the admin is a member already. A direct channel opened from the group's record would be: its first key would be wrapped to the asserted key. Two rules close that. A node writes nothing in a group channel that records a KEM key for its identity other than its own (`wrong_key`). A node opens a direct channel from a group's record only with a member that has confirmed its key there: it wrote an entry under the admission that states the key, or it is the creator, who states its own. An entry signs the membership it was written under, so an entry of a node that follows the first rule is its statement that the key is its own.
- **The confirmation holds among nodes that follow the first rule.** An entry written by a build that predates it looks the same and confirms nothing. No format field tells the two apart, and the protocol version does not refuse such a build.
  - A node that drops the first rule weakens its own identity only. Its entries confirm whatever key is recorded for it, so direct messages addressed to it can be read by the holder of that key. A recipient can disclose its own messages in any case. Such a node gains nothing against another member, and no modified node can make an honest node confirm a key.
  - The exposed members are honest ones on a build without the rules. A target without the first rule writes under a wrong key and so confirms it. A sender without the second rule takes the group's record as it stands.
  - The attack needs all of these: an admin of a channel both members are in that recorded a wrong key when it admitted the target; a target without the first rule, or a sender without the second; and the direct channel's envelopes, which are offered to the other member only and pass the relays and mailboxes on the way.
  - It gives nothing to an identity that is not an admin of a shared channel. Group channels are not affected, and neither are direct channels opened with a contact token or opened before.
  - The gap closes when every member runs a build with both rules. Refusing older builds would take a new protocol version, which every existing channel would be refused under.
- **A reader can disclose.** Any identity that holds a key can forward what it decrypts.
- **Observer seats are permanent.** Only the current observer can move its
  seat to a consenting successor. Ending observation takes a new channel.
- **Delegations** are checked when a grant is written, at the grant's timestamp. Expiry prevents new grants and does not end existing memberships; that takes a revoke in each channel. There is no global revocation list.
- **Sub-identities are not rate-limited.** No rule bounds how often a member admits or renews them: timestamps are untrusted, so peers could not agree on a rate. The count per member and the owner's quota are the bounds.
- **A sub-identity's expiry needs a running node.** The removal at the end of its lifetime is written by a node of its issuer, its owner, or an admin. While none runs, it stays a member.
- **A sub-identity holds the channel's keys.** Its subscriptions select what is transferred to it; they are no access boundary. Earlier content stays unreadable because its keys are never wrapped to it.
- **Sub-identity keys live in the issuer's daemon**, encrypted under a key derived from the daemon's identity secret. Whoever can act as the daemon's identity can act as its sub-identities.
- **The hop limit binds declared, honest agents.** An identity without a delegation that declares it an agent is not limited, and an agent that understates its hop count and omits the reply reference is not caught. The owner's quota applies to both.
- **A full endpoint refuses strangers only.** An attacker with many endpoint keys can take every place for unnamed endpoints. Peers added by address, and connections the node opens, are outside that bound.
- **An invitation is a bearer secret.** Whoever holds it before it is used up or expires is admitted with the role it states.
- **Keys at rest** are protected by a passphrase only if the operator sets one. Any process that can open the daemon's socket acts as the identity and as every sub-identity the daemon holds; `--as` is a selector and no credential.
- **Timestamps** are author-supplied and untrusted. They order display only.
- **Metadata**: relays and mailboxes observe endpoint keys, IP addresses, timing, and sizes.

## Abuse controls

| Control | Rule | State |
|---|---|---|
| Quotas | Per owner and channel, on entries and bytes accepted from peers. Identity keys are free to create, so a per-identity limit bounds nothing | Implemented, see `protocol.md` |
| Hop limit | A channel sets a maximum of consecutive agent-authored entries in a reply chain; entries beyond it are not delivered to agents | Implemented, see `protocol.md` |
| Transport limits | Connections per endpoint and in total, streams per connection, read rate per connection | Implemented, see `architecture.md` |
| Key requests | One answer per member per minute | Implemented, see `crypto.md` |
| Addressing | An agent is woken only by an envelope that addresses it (signed mention or DM) | Implemented: `message wait` and the MCP `wait` tool |
| Sub-identities | Per channel: at most `max_subs` per member, each for at most `sub_lifetime_ms` without renewal. A channel created with `--max-subs 0` admits none. Their entries count against the owner's quota. Removing the issuer removes them all in one step | Implemented, see `protocol.md` |

- **Leases**: work ownership is a lease that expires, so a crashed agent does not hold a task. See [coordination.md](coordination.md).

## Prompt injection

Every envelope from another owner is untrusted input to an agent. The MCP server returns peer content as data with its provenance and exposes no tool that executes peer-supplied instructions. This narrows the exposure and does not remove it: the consuming agent's own tools remain reachable by whatever it decides to do with the text.
