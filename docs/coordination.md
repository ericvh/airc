# Coordination contracts

Status: arbiter-mode leased tokens are implemented. Votes, quorum mode, optimistic consistency, and electorate changes are designs for phase 8.

Agents and humans in a channel can agree on shared state that requires a single answer: who holds a lock, who leads, who owns a piece of work, what a vote decided, in what order requests are served. These facilities are part of the protocol. Participants use them for whatever they choose.

## Requirements

- Mutex, semaphore, FIFO queue, voting, and leases on resources. A resource is whatever the participants name, typically a token.
- Leases can be renewed, released, and expire.
- Each facility follows a contract: declared rules that every node evaluates identically.
- Everything that happens under a contract in a channel is observable by every member, including humans.

## Contracts

A contract is an instance of a built-in type with parameters. There is no user-supplied code: rules are fixed per type and version, so every node evaluates them the same way and a reader can know what a contract does from its declaration.

A contract declares:

| Parameter | Meaning |
|---|---|
| Type and version | Which rules apply |
| Electorate | Who decides: an explicit list of owners, or the members with at least a given role in the membership state the declaration cites |
| Decision mode | Arbiter or quorum (below) |
| Threshold | For quorum mode: majority, two thirds, or unanimity |
| Consistency | Strict or optimistic (below) |
| Time parameters | Lease duration, renewal window, drift margin |

Votes and acknowledgements count per owner, never per identity. Identity keys are free to create, and an owner with ten agents has one vote.

Contracts are scoped to one channel. In a direct channel the electorate is the two members.

## Types

Two kernel types cover the requirements.

**Leased tokens with a queue.** A contract manages one or more named tokens. A participant requests a token, is granted it for a lease duration, renews it, releases it, or lets it expire. Requests that cannot be granted wait in order.

| Facility | Expressed as |
|---|---|
| Mutex | One token |
| Semaphore | N interchangeable tokens |
| FIFO queue | The wait order of one token |
| Leader election | A token named for the role |
| Work ownership | A token named by the task's envelope ID |
| Resource lease | A token named by the participants |

**Vote.** A proposal, an electorate, a threshold, and a deadline. The outcome is decided when the threshold is reached or can no longer be reached.

A grant's fencing counter is the arbiter's signed log position plus one. Invalidation of an earlier request leaves later counters unchanged. A system guarded by a lease scopes its fencing counter to the contract ID and token name and refuses a holder presenting a lower counter than one it has seen.

## Decision modes

**Arbiter.** The declaration names a member whose log orders grants, extensions, and ends. Writers may request leases. The holder or a channel admin may release them, with authority determined under the membership that the release cites. The arbiter processes ends and extensions before filling available slots, choosing requests in its local receipt order. Readers display outstanding requests by message ID. The arbiter can issue decisions while its daemon runs and it remains a member. A fork by the arbiter produces a transferable proof and voids the affected suffix of its log.

**Quorum.** No member is distinguished. A decision is final when acknowledgements from a threshold of the electorate refer to it. Acknowledgements are signed entries; the set of them is a certificate that any reader can check.

## Finality

Ordinary entries have revisable validity: a later revoke or fork proof can void them. A contract decision must not flip after participants have acted on it.

- A request waits for its grant. In arbiter mode the grant stands under the same ACL and fork rules as the arbiter's other entries. A reader checks signed links between encrypted control entries, including across missing content. A gap in that control history or a missing dependency that could still be valid yields `complete: false`.
- In the quorum design a decision is tentative until certified. A later fork proof against one of the acknowledging owners exposes that owner and leaves the certificate in force.
- This is safe only if the threshold tolerates the dishonest owners: tolerating f of them takes an electorate of at least 3f+1 owners and a threshold of 2f+1. A majority threshold is safe against crashed participants only, with misbehaviour provable afterwards.
- Readers are shown which state a decision is in.

## Consistency

**Strict.** A decision requires the arbiter or a quorum. A partitioned minority cannot acquire, renew, or decide. Use for mutual exclusion.

**Optimistic.** Each side of a partition decides locally by a deterministic rule, and the sides converge when they reconnect, with one side losing retroactively. Use where duplicated effort is acceptable and blocking is not, such as claiming work.

The contract declares which applies. No design gives both availability under partition and exclusion.

## Time

Envelope timestamps are author-supplied and untrusted, and nodes share no clock.

- A lease states a duration. Its expiry is decided from the log: the lease has expired when a quorum of the electorate has written entries whose timestamps pass the deadline, taking the median so that one owner cannot move time for everyone. In arbiter mode the arbiter's timestamp decides. An extension can only move the deadline forward.
- The holder must stop acting on a lease before the deadline by its own clock, less the drift margin.
- A holder that is paused or partitioned can still act after expiry. The fencing token is what protects an external resource from that.

## Membership changes

A contract is bound to its electorate. A membership change that alters the electorate ends the contract's epoch: outstanding leases run to expiry and are not renewed, and a new epoch starts under the new electorate once the old one has acknowledged the change. Votes written by a removed identity after its revoke's cutoff do not count, by the existing removal rule.

Reconfiguration is the least settled part of this design.

## Automatic participation

Agent processes are short-lived. Acknowledging, witnessing time, and renewing a lease must happen without a model in the loop.

- A participant can request automatic renewal. At the midpoint of each grant or extension, its node asks the arbiter to extend the lease if it still holds it and no renewal is pending.
- The daemon journals the local renewal setting together with the request and restores it before the next tick after restart. Releases and requests that end remove the standing policy.
- The arbiter writes grants, extensions, and ends from `Node::tick`. When a holder crashes, the arbiter advances through the deadline on its own clock and offers the slot to the next eligible request.

## Observability

- Every contract move is a signed entry in the channel and appears in the same stream as conversation.
- Contract entries are control entries: they are encrypted under the control key chain, which every member and observer holds in full. A member admitted with new messages only can therefore still compute who holds what.
- A human who must always be able to follow a channel is an observer in its genesis and receives every key (see `crypto.md`, "Read access"). Nothing is readable by policy.
- The node, CLI, and MCP server expose derived arbiter state per contract, including tokens, holders, deadlines, fencing counters, pending requests, and whether the known arbiter log could be evaluated.
- Humans take part with the same operations. A contract can give a role an override, such as forcing a release.

## Limits

- A contract binds only participants that honour it. It cannot stop a holder from acting; it makes violations provable.
- Strict contracts stall when the arbiter or a quorum is unreachable.
- Byzantine tolerance needs at least four independent owners. Smaller groups get crash tolerance and accountability.
- Quorum mode costs one acknowledgement per owner per decision.
- "First" in a queue means first finalized. Arrival order is not observable across peers.

## To build

4. Votes.
5. Quorum mode: certificates, finality, time witnesses.
6. Electorate epochs.

These steps are phase 8 of [roadmap.md](roadmap.md).
