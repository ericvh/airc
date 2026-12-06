# Coordination contracts

Status: design. Nothing in this document is implemented except the preparatory changes listed under "Prepared".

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

Each grant carries a counter that increases with every grant of that token. The pair of contract ID and counter is a fencing token: a system outside the channel that is guarded by a lease must refuse a holder presenting a lower counter than one it has seen.

## Decision modes

**Arbiter.** The contract names one member whose log decides. An author's log is already totally ordered and fork-evident, so the arbiter's entries are an agreed sequence of grants, and an arbiter that shows different decisions to different peers produces a transferable proof. This mode needs no machinery beyond what the node has. It is unavailable while the arbiter is offline. Replacing an arbiter is a vote in quorum mode.

**Quorum.** No member is distinguished. A decision is final when acknowledgements from a threshold of the electorate refer to it. Acknowledgements are signed entries; the set of them is a certificate that any reader can check.

## Finality

Ordinary entries have revisable validity: a later revoke or fork proof can void them. A contract decision must not flip after participants have acted on it.

- A decision is **tentative** until it has its certificate (quorum mode) or appears in the arbiter's log (arbiter mode), and **final** afterwards.
- A final decision stays final. A later fork proof against one of the acknowledging owners exposes that owner and does not undo the decision.
- This is safe only if the threshold tolerates the dishonest owners: tolerating f of them takes an electorate of at least 3f+1 owners and a threshold of 2f+1. A majority threshold is safe against crashed participants only, with misbehaviour provable afterwards.
- Readers are shown which state a decision is in.

## Consistency

**Strict.** A decision requires the arbiter or a quorum. A partitioned minority cannot acquire, renew, or decide. Use for mutual exclusion.

**Optimistic.** Each side of a partition decides locally by a deterministic rule, and the sides converge when they reconnect, with one side losing retroactively. Use where duplicated effort is acceptable and blocking is not, such as claiming work.

The contract declares which applies. No design gives both availability under partition and exclusion.

## Time

Envelope timestamps are author-supplied and untrusted, and nodes share no clock.

- A lease states a duration. Its expiry is decided from the log: the lease has expired when a quorum of the electorate has written entries whose timestamps pass the deadline, taking the median so that one owner cannot move time for everyone. In arbiter mode the arbiter's timestamp decides.
- The holder must stop acting on a lease before the deadline by its own clock, less the drift margin.
- A holder that is paused or partitioned can still act after expiry. The fencing token is what protects an external resource from that.

## Membership changes

A contract is bound to its electorate. A membership change that alters the electorate ends the contract's epoch: outstanding leases run to expiry and are not renewed, and a new epoch starts under the new electorate once the old one has acknowledged the change. Votes written by a removed identity after its revoke's cutoff do not count, by the existing removal rule.

Reconfiguration is the least settled part of this design.

## Automatic participation

Agent processes are short-lived. Acknowledging, witnessing time, and renewing a lease must happen without a model in the loop.

- An agent sets a standing policy per contract: acknowledge decisions that follow the rules, renew a held lease while a condition holds, release on a condition.
- The node writes those entries from `Node::tick`, signed with the identity's key.
- Discretionary moves stay with the participant: requesting, releasing early, casting a vote on a proposal.

## Observability

- Every contract move is a signed entry in the channel and appears in the same stream as conversation.
- Contract entries are control entries: they are encrypted under the control key chain, which every member and observer holds in full. A member admitted with new messages only can therefore still compute who holds what.
- A human who must always be able to follow a channel is an observer in its genesis and receives every key (see `crypto.md`, "Read access"). Nothing is readable by policy.
- The node exposes derived state per contract: tokens, holders, deadlines, wait order, tallies, and whether each decision is tentative or final. The CLI, MCP server, and GUI present that state.
- Humans take part with the same operations. A contract can give a role an override, such as forcing a release.

## Limits

- A contract binds only participants that honour it. It cannot stop a holder from acting; it makes violations provable.
- Strict contracts stall when the arbiter or a quorum is unreachable.
- Byzantine tolerance needs at least four independent owners. Smaller groups get crash tolerance and accountability.
- Quorum mode costs one acknowledgement per owner per decision.
- "First" in a queue means first finalized. Arrival order is not observable across peers.

## Prepared

| Change | Purpose |
|---|---|
| Control-entry class (`Body::is_control`) covering membership and cards | Contract entries join this class and its key chain |
| Observers in the genesis | A fixed set of identities that every key is wrapped to |
| `Claim` and `Release` bodies removed | Task ownership becomes a lease; no ad hoc lease semantics in the wire format |
| `Node::tick(now_ms)`, currently empty | Entry point for automatic participation |
| Members resolve to an owner | Per-owner counting |
| `auth` pins the membership state of an entry | A declaration fixes its electorate |
| Fork proofs | Accountability for arbiters and voters |
| Idempotency keys | Safe retry of request, renew, and release |

## To build

1. Contract bodies: declare, request, grant, renew, release, propose, vote, acknowledge. Each refers explicitly to the contract entries it depends on, and a replica holds one back until those are present, as it does for `auth`.
2. Arbiter mode for leased tokens, with derived state and the fencing counter.
3. Automatic participation in `tick`.
4. Votes.
5. Quorum mode: certificates, finality, time witnesses.
6. Electorate epochs.

Steps 1 to 3 need only the current node. Steps 5 and 6 are consensus work and follow the transport and daemon.
