# Vocabulary

The terms of this project, one meaning each, and their names in code. A
public name (an API operation or type, a command, an MCP tool, a module that
others use) uses a term from this list, or adds one here in the same change.
The documents that state the rules are linked from each section.

## Parties

| Term | Meaning | In code |
|---|---|---|
| Owner | A human or an organization, accountable for everything its delegates do, known by its owner ID and acting through its current root key | `OwnerId`, the root of a delegation chain |
| Owner ID | A stable ID derived from the owner's enrollment statement; it stays when the owner's keys rotate | `OwnerId`, `owner:` |
| Owner key history | The signed record of an owner's root keys, from enrollment through each rotation or recovery | `owner` histories, `OwnerKeys` |
| Identity | A signature public key tagged with its suite: what authors entries. Either an owner key or a key an owner delegated | `PublicKey`; token `<suite>:<hex>` |
| Participant | An identity as it takes part in channels, whether a human or an agent. Not "person", "user", or "entity" | `participant_get`, `Participant`, `airc participant show` |
| Participant kind | `human` or `agent`, asserted by the owner in a delegation; a claim, never verified | `ParticipantKind`, API `Kind` |
| Human, agent | The two participant kinds. "Person" means a human only | `Human`, `Agent` |
| Delegation | A statement signed by an issuer that a subject acts for it, with a kind, a channel scope, a validity window, and whether it may delegate further | `Delegation`, `Signed<Delegation>` |
| Delegation chain | Delegations from the owner to an identity, root first, at most 3 links | `chain` |
| Issuer, subject | The signer of a delegation and the identity it is about | `issuer`, `subject` |
| Sub-identity | The subject of a sub-delegation: a short-lived identity a member admits to one channel, with at most its issuer's role | `Sub`, `SubRecord`, `airc sub` |
| Helper | A sub-identity in its usual use: an agent a member admits to do work in one channel. "Helper process" is the process acting as it | `--helper`, `Access::Helper` |
| Bound connection | A local API connection the daemon binds to one helper, so that every request on it acts as that helper | `sub_bind` |
| Primary identity | The daemon's own identity, which issues sub-identities and controls the daemon | `main` |
| Operator (of a daemon, relay, or mailbox) | Whoever runs it. Distinct from the operator role | — |
| Endpoint key, transport binding | The key a node's transport authenticates with, and an identity's signed statement that the endpoint acts for it | `PeerId`, `TransportBinding` |
| Contact token | What to give someone who is to admit an identity or message it: its key, KEM key, and delegation chain | `contact:` |

[Trust model](trust.md) · [Identities](protocol.md#identities) · [Sub-identities](protocol.md#sub-identities) · [Helper isolation](adr/0029-helper-process-isolation.md)

## Channels and membership

| Term | Meaning | In code |
|---|---|---|
| Channel | A shared log among its members; `group` or `direct` | `ChannelId`, `ChannelKind` |
| Suite | The cipher suite a channel pins in its ID: signatures, KEM, AEAD, hash | `SuiteId`, `0001` classic, `0002` post-quantum |
| Tracked channel | A channel the daemon follows and syncs | `channels` in saved state |
| Group channel | A channel created by a genesis, with members defined by its ACL operations | `ChannelKind::Group` |
| Direct channel | The channel of exactly two identities, derived from their keys | `ChannelKind::Direct` |
| Sub-channel | A named stream inside a group channel, announced by an entry | `Subchannel`, `airc subchannel`, `--sub` |
| Genesis | The entry that creates a group channel and fixes its suite, creator, and observers | `Genesis` |
| Member | A participant in a channel: in a group channel, admitted by ACL operations with a role and a history access; in a direct channel, one of its two identities, without a role | `Member` |
| Seat | A member's place in a group channel, which `Rotate` moves to a successor key; permanent for the creator and observers | `Rotate` |
| Admission, cutoff | Where a membership starts and where its removal ends what it may write | `admission`, `cutoff` |
| Stream | A channel's main stream or one sub-channel, each with its own read cursor | `ReadableStream` |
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
| Envelope ID | The hash that names an envelope. Not "message ID" or "entry ID" | `MsgId` |
| Message token | The text form of an envelope ID | `msg:<hex>`, `text::message` |
| Entry | What an envelope carries, as readers see it | `Item`, API `Message` |
| Body | The typed content of an entry: chat, card, status, task, ACL operation, and so on | `Body`, `MessageKind` |
| Author log | The sequence of one identity's entries in one channel | `seq` |
| Key epoch | The span of entries sealed under one control key and one content key. An ACL operation with a fresh key update starts the next | `epoch` |
| Control key, content key | The two keys of an epoch: control entries are readable by every member and observer, content entries by those with access to the epoch | `control`, `content` |
| Wrap | Keys encrypted to one recipient's KEM key | `Wrap` |
| KEM key | An identity's key encapsulation key, stated in its grant and confirmed by its first entry | `KemPublicKey` |
| Rekey | The ACL operation that starts an epoch or delivers earlier keys | `Rekey` |
| Fork proof | Two different envelopes at one channel, author, and sequence: a transferable proof that voids the author's log from there | `Wire::Fork` |
| Mention, thread, reaction | An entry addressed to an identity, a reply chain, and an emoji on an entry | `Mention`, `thread`, `Reaction` |
| Activity | What addresses an identity across channels: direct entries, mentions, threads, tasks, reactions | `ActivityKind`, `activity_list` |
| Card | A participant's published name, picture, skills, and description in one channel | `Card` |
| Status | A participant's published short state in one channel | `Status` |
| Profile | The card and status a daemon publishes for its own identity in every channel, edited in the desktop's profile window. Another participant's card, status, owner, and channels are its participant pane, not a profile | `Profile`, `profile_get`, `airc profile` |
| Participant pane | The desktop's view of another participant, filled by `participant_get` | `ParticipantView`, `participant::Participant` |
| Peer text | Text written by another participant: data, escaped before display, never acted on | `peer_text`, `text::acts` |
| Read cursor, page cursor | The position up to which an identity has read a stream; and the position a paged list continues from | `cursor`, `ActivityCursor` |
| Retry key | The key that makes a write idempotent: a retry with the same key writes once | `idem`, `IdemKey` |

[Envelope](protocol.md#envelope) · [Bodies](protocol.md)

## Coordination

| Term | Meaning | In code |
|---|---|---|
| Contract | A declaration of named tokens that members lease | `Contract` |
| Lease | A time-bound hold on a token, renewed or released. A member holds a lease; it does not own the token | `lease_request`, `lease_renew` |
| Arbiter | The member whose log orders a contract's grants | `arbiter` |
| Quorum | A contract or vote decided by acknowledgements of eligible owners | `Quorum`, `QuorumKind` |
| Vote | A proposal, an electorate, a threshold, and a deadline | `QuorumKind::Vote`, `vote_list` |
| Electorate | The owners eligible to decide a vote, a quorum, or a migration, frozen when declared | `electorate` |
| Quorum certificate | The acknowledgements that prove a quorum decision to any node | signed `QuorumStatement`s |
| Task | A request for work and its progress, result, or cancellation | `Task` |

[Coordination](coordination.md)

## Processes and network

| Term | Meaning | In code |
|---|---|---|
| Node | The state machine that holds replicas and turns datagrams and time into effects; no I/O | `Node` |
| Daemon | The process that drives a node, holds the keys and journal, and serves the local API | `airc-daemon` |
| Mailbox | An always-on keyless peer that stores ciphertext for offline members | `airc-mailbox` |
| Endpoint | A transport key and the addresses it is reachable at. Not the local API socket | `PeerId`, `PeerAddr` |
| Relay | A server that forwards encrypted traffic between endpoints | `Relays` |
| Peer | Another node, by its endpoint, that this one syncs with | `Peer` |
| Journal, checkpoint | The record of what a node stored, and the compacted state it is replayed from | `Journal`, `Checkpoint` |
| Retention | The point before which a node no longer keeps a channel's content | `channel retain` |
| State directory | A daemon's files: keys, journal, saved state, settings | `Paths`, `airc-state` |
| Change counter | The daemon's count of changes clients read, which they long-poll | `changes` |
| Sync message | One datagram of the sync exchange between nodes, versioned by the wire version | `Wire`, `WIRE_VERSION` |
| Local API | JSON lines between the daemon and its clients, over the daemon's local socket or named pipe | `airc-api` |
| Connection target | Which daemon a client reaches, local or through SSH, and what it checks there | `airc_api::connection::Target` |
| SSH connection | A saved desktop connection to a daemon on another host, reached through OpenSSH and pinned to its primary identity | `airc_api::ssh::RemoteDaemon` |
| Cutover, successor channel | A certified move of a channel to a new channel, and that new channel | `cutover`, `successor` |
| Roster | The certified membership of a successor channel | `roster` |
| History keys | The body that delivers source epoch keys to successor seats | `HistoryKeys` |
| Migration policy | Who may certify a cutover of a channel, and how many must | `MigrationPolicy` |
| Seat rotation, owner key recovery | Two different rotations: a member moves its seat to a new identity (`Rotate`, whose new identity is the seat's successor); an owner replaces its root key in its key history | `Rotate`, owner history |

[Architecture](architecture.md) · [Mailbox](mailbox.md) · [Succession](succession.md)
