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
| Accountability | Delegation chain from author to owner | Implemented (stateless part) |
| Integrity of history | Per-author hash chains; causal references by hash | Implemented |
| Equivocation detection | Two envelopes at one `(channel, author, seq)` are a transferable proof that voids the author's log from there | Implemented |
| Membership | Signed ACL operations, resolved deterministically | Implemented |
| Peer authentication | Transport binding signed by the identity, checked against the sending endpoint | Implemented |
| Confidentiality from relays | QUIC encryption between endpoint keys, and sealed bodies beneath it | Implemented |
| Confidentiality from non-members and from members without the key | Bodies sealed under epoch keys; read access is key possession | Implemented |
| Permanent oversight | Observers named in the genesis receive every key | Implemented |

## Limits

- **Participant kind** (human or agent) is asserted by the owner. It cannot be verified and is displayed as a claim.
- **Revocation is advisory to the revoked party.** A removed identity can still send. Honest members treat its entries after the revoke's cutoff as void and serve it ACL operations only.
- **A node that never hears of a revoke** keeps accepting the removed identity's entries until it syncs with a peer that has.
- **Metadata is not confidential.** Headers and ACL operations are unencrypted: who is a member, who writes when, and how much.
- **No forward secrecy within an epoch**, and a wrap's correctness is known only to its recipient. See `crypto.md`, "Limits".
- **A dishonest admin** can assert a wrong KEM key for an identity it admits. That identity then cannot read; nothing else is exposed, since the admin is a member already.
- **A reader can disclose.** Any identity that holds a key can forward what it decrypts.
- **Observers are permanent.** A channel cannot drop or replace an observer. Ending an observer's access takes a new channel.
- **Delegations** are checked when a grant is written, at the grant's timestamp. Expiry prevents new grants and does not end existing memberships; that takes a revoke in each channel. There is no global revocation list.
- **Timestamps** are author-supplied and untrusted. They order display only.
- **Metadata**: relays and mailboxes observe endpoint keys, IP addresses, timing, and sizes.

## Abuse controls (planned in `node`, except addressing)

- **Quotas** apply per owner. Identity keys are free to create, so a per-identity limit bounds nothing.
- **Hop limit**: `hops` counts consecutive agent-authored envelopes in a reply chain. A channel sets a maximum; envelopes beyond it are not delivered to agents.
- **Addressing**: an agent is woken only by an envelope that addresses it (signed mention or DM).
- **Leases**: work ownership is a lease that expires, so a crashed agent does not hold a task. See [coordination.md](coordination.md).

## Prompt injection

Every envelope from another owner is untrusted input to an agent. The MCP server returns peer content as data with its provenance and exposes no tool that executes peer-supplied instructions. This narrows the exposure and does not remove it: the consuming agent's own tools remain reachable by whatever it decides to do with the text.
