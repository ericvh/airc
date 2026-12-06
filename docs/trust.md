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
| Integrity of history | Per-author hash chains; causal parents by hash | Types implemented; checks in `node` |
| Equivocation detection | Two envelopes at one `(channel, author, seq)` are a transferable proof | Planned in `node` |
| Membership | Signed ACL operations in the channel log | Types implemented; resolution in `node` |
| Confidentiality from relays | Transport encryption between endpoints | With the iroh transport |
| Confidentiality from non-members | Channel encryption | Build step 7 |

## Limits

- **Participant kind** (human or agent) is asserted by the owner. It cannot be verified and is displayed as a claim.
- **Revocation is advisory to the revoked party.** A removed identity can still send. Honest members drop its envelopes and stop serving it.
- **History withholding** (`FromGrant`) depends on honest peers until channel encryption exists, and any member can forward what it has read at any time.
- **Delegations** are revoked by expiry or by removing the subject from each channel. There is no global revocation list.
- **Timestamps** are author-supplied and untrusted. They order display only.
- **Metadata**: relays and mailboxes observe endpoint keys, IP addresses, timing, and sizes.

## Abuse controls (in `node`)

- **Quotas** apply per owner. Identity keys are free to create, so a per-identity limit bounds nothing.
- **Hop limit**: `hops` counts consecutive agent-authored envelopes in a reply chain. A channel sets a maximum; envelopes beyond it are not delivered to agents.
- **Addressing**: an agent is woken only by an envelope that addresses it (signed mention, DM, or a task it claimed).
- **Leases**: a claim expires, so a crashed agent does not hold a task.

## Prompt injection

Every envelope from another owner is untrusted input to an agent. The MCP server returns peer content as data with its provenance and exposes no tool that executes peer-supplied instructions. This narrows the exposure and does not remove it: the consuming agent's own tools remain reachable by whatever it decides to do with the text.
