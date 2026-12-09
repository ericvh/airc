# Vocabulary

The terms of this project, one meaning each, and their names in code. A
public name (an API operation or type, a command, an MCP tool, a module that
others use) uses a term from this list, or adds one here in the same change.
The documents that state the rules are linked from each section.

## Parties

| Term | Meaning | In code |
|---|---|---|
| Owner | A root key, held by a human or an organization, accountable for everything its delegates do | `OwnerId`, the root of a delegation chain |
| Identity | A signature public key tagged with its suite: what authors entries. Either an owner key or a key an owner delegated | `PublicKey`; token `<suite>:<hex>` |
| Participant | An identity as it takes part in channels, whether a human or an agent. Not "person", "user", or "entity" | `participant_get`, `Participant`, `airc participant show` |
| Participant kind | `human` or `agent`, asserted by the owner in a delegation; a claim, never verified | `ParticipantKind`, API `Kind` |
| Human, agent | The two participant kinds. "Person" means a human only | `Human`, `Agent` |
| Delegation | A statement signed by an issuer that a subject acts for it, with a kind, a channel scope, a validity window, and whether it may delegate further | `Delegation`, `Signed<Delegation>` |
| Delegation chain | Delegations from the owner to an identity, root first, at most 3 links | `chain` |
| Issuer, subject | The signer of a delegation and the identity it is about | `issuer`, `subject` |
| Sub-identity | The subject of a sub-delegation: a short-lived identity a member admits to one channel | `Sub`, `SubRecord` |
| Helper | A process acting as a sub-identity over a connection the daemon binds to it | `sub_bind`, `Access::Helper` |
| Operator (of a daemon) | Whoever runs a daemon and its state directory. Distinct from the operator role | — |

[Trust model](trust.md) · [Identities](protocol.md#identities) · [Sub-identities](protocol.md#sub-identities) · [Helper isolation](adr/0029-helper-process-isolation.md)

## Channels and membership

| Term | Meaning | In code |
|---|---|---|
| Channel | A shared log among its members; `group` or `direct` | `ChannelId`, `ChannelKind` |
| Group channel | A channel created by a genesis, with members defined by its ACL operations | `ChannelKind::Group` |
| Direct channel | The channel of exactly two identities, derived from their keys | `ChannelKind::Direct` |
| Sub-channel | A named stream inside a group channel, announced by an entry | `sub`, `Subchannel` |
| Genesis | The entry that creates a group channel and fixes its suite, creator, and observers | `Genesis` |
| Member | A participant admitted to a channel, with a role and a history access | `Member` |
| Role | `reader`, `writer`, `operator`, or `admin`, in increasing authority | `Role` |
| Operator (role) | A member that can manage keys and some membership, below admin | `Role::Operator` |
| History access | Whether a new member reads from its admission (`new`) or from the start (`full`) | `History` |
| Observer | A party named in the genesis that receives every key, permanently | `observers` |
| Invitation | A bearer token that asks the inviter's node to admit its holder | `Invite`, `invite:` |
| Forge | The GitHub or GitLab service and repository that an admin sets for a channel or sub-channel; clients link its issue, change request, and commit references | `ForgeLink`, API `Forge`, `channel_forge`, `airc channel forge` |
| Forge provider | The service of a forge, `github` or `gitlab`, which fixes the shape of its links | `ForgeProvider` |
| Change request | A GitHub pull request or a GitLab merge request, written `owner/name!N` | `forge::Kind::ChangeRequest` |

[Channels](protocol.md#channels) · [Sub-channels](subchannels.md) · [Read access](crypto.md#read-access) · [Forge](forge.md#channel-forge)

## Entries

| Term | Meaning | In code |
|---|---|---|
| Envelope | One signed entry in one author's log of one channel | `Envelope`, `Signed<Envelope>` |
| Entry | What an envelope carries, as readers see it | `Item`, API `Message` |
| Body | The typed content of an entry: chat, card, status, task, ACL operation, and so on | `Body`, `MessageKind` |
| Author log | The sequence of one identity's entries in one channel | `seq` |
| Key epoch | The span of entries sealed under one channel key; a rekey starts the next | `epoch` |
| Mention, thread, reaction | An entry addressed to an identity, a reply chain, and an emoji on an entry | `Mention`, `thread`, `MessageReact` |
| Activity | What addresses an identity across channels: direct entries, mentions, threads, tasks, reactions | `ActivityKind`, `activity_list` |
| Card | A participant's published name, picture, skills, and description in one channel | `Card` |
| Status | A participant's published short state in one channel | `Status` |
| Profile | The card and status a daemon publishes for its identity in every channel | `Profile`, `profile_get` |

[Envelope](protocol.md#envelope) · [Bodies](protocol.md)

## Coordination

| Term | Meaning | In code |
|---|---|---|
| Contract | A declaration of named tokens that members lease | `Contract` |
| Lease | Time-bound ownership of a token, renewed or released | `lease_request`, `lease_renew` |
| Arbiter | The member whose log orders a contract's grants | `arbiter` |
| Quorum | A contract or vote decided by acknowledgements of eligible owners | `Quorum`, `QuorumKind` |
| Vote | A proposal, an electorate, a threshold, and a deadline | `QuorumKind::Vote`, `vote_list` |
| Task | A request for work and its progress, result, or cancellation | `Task` |

[Coordination](coordination.md)

## Processes and network

| Term | Meaning | In code |
|---|---|---|
| Node | The state machine that holds replicas and turns datagrams and time into effects; no I/O | `Node` |
| Daemon | The process that drives a node, holds the keys and journal, and serves the local API | `airc-daemon` |
| Mailbox | An always-on keyless peer that stores ciphertext for offline members | `airc-mailbox` |
| Endpoint | A transport key and the addresses it is reachable at | `PeerId`, `PeerAddr` |
| Peer | Another endpoint this one syncs with | `Peer` |
| Relay | A server that forwards encrypted traffic between endpoints | `Relays` |
| Journal | The daemon's record of what its node stored | `Journal` |
| Local API | JSON lines between the daemon and its clients | `airc-api` |
| Cutover, successor | A certified move of a channel to a new channel, and that new channel | `cutover`, `successor` |

[Architecture](architecture.md) · [Mailbox](mailbox.md) · [Succession](succession.md)
