# Sub-channels

Status: design. Nothing in this document is implemented except the preparatory changes listed under "Prepared".

A sub-channel groups entries of a channel around a purpose, so that work and side conversations do not crowd the channel itself. `#random.memes` is a sub-channel of `#random`.

## Requirements

- Every member of the channel has access to every sub-channel.
- A member chooses which sub-channels to subscribe to. Subscribing at any point delivers that sub-channel's entries, including earlier ones.
- A subscription can name a pattern: `#random.*` covers every sub-channel of `#random`, including ones created later.
- Sub-channels are always announced on the channel. Their lifecycle and metadata are announced there as well.
- A sub-channel is not a means of secrecy from the channel.

## Model

A sub-channel is a label on entries of its channel. It is not a channel of its own.

| Aspect | Sub-channel |
|---|---|
| Membership | The channel's. There is no sub-channel ACL |
| Keys | The channel's epochs. There is no sub-channel key |
| Logs | Entries sit in their authors' logs of the channel, at the channel's positions |
| Identity | The envelope ID of the entry that announced it |
| Name | Metadata in the announcement; can change without changing the identity |

Each entry of a sub-channel carries its identity in the envelope's `sub` field. The field is in the unencrypted, signed header.

Because the keys are the channel's, every identity that can read the channel can read every sub-channel, and no identity can be given a sub-channel without the channel. Secrecy from the channel is therefore not expressible. Observers hold every key and can subscribe to anything.

## Announcements

Creating, renaming, describing, archiving, and reopening a sub-channel are control entries on the channel itself, with no `sub` tag. Every member receives them whatever it subscribes to and holds their keys whatever its history access.

- The name is in the encrypted announcement and never in a header.
- A sub-channel can name a parent sub-channel. `a.b.c` is a path of announcements.
- The state of the set of sub-channels (names, parents, open or archived) is derived by every node from these entries by fixed rules. Two members that concurrently announce the same name produce two sub-channels with different identities; the rule that picks which one keeps the name is part of the resolver. This is the same kind of deterministic evaluation that coordination contracts need (see [coordination.md](coordination.md)).
- Who may create and archive is a parameter of the channel, decided when this is built: any writer, or admins only.

## Subscription

A subscription is a statement by an identity about what it wants to be sent. It affects transfer and display, and nothing else.

- A node tells a peer its identities' subscriptions in the sync exchange. The peer leaves out entries whose `sub` tag is not covered. Untagged entries and ACL operations are always sent.
- A pattern is resolved locally against the announced names into a set of identities, and is resolved again when a new announcement arrives.
- Leaving entries out is the same mechanism as leaving out content a member holds no key for: a replica already holds author logs with gaps and accepts entries whose predecessors it lacks.
- On subscribing, the node asks for the sub-channel's entries in the next exchange and receives what its peers hold.
- Read positions are kept per identity and per sub-channel.

## Limits

- **Earlier entries are bounded by keys.** A member admitted with new messages only that subscribes later reads the sub-channel from the epoch of its grant. Subscription delivers ciphertext; reading it takes the key.
- **The tag is visible.** Whoever is sent an entry sees which sub-channel it belongs to, as it sees the author and the time. Names are not visible.
- **Availability follows subscription.** Earlier entries come from peers that hold them. A sub-channel that no reachable peer subscribes to cannot be fetched until an author, a subscriber, or a mailbox is reachable.
- **Causal references cross sub-channels.** `parents` may name an entry of a sub-channel the reader does not hold. Such references are left unresolved, as they are for content without a key.

## Open decisions

- **Mentions of a member that is not subscribed.** Mentions are in the encrypted body, so a peer cannot route by them. Options: the author's node also writes a control entry on the channel that names the mentioned identity and the entry; or addressees move to the header and become visible metadata.
- **Coordination contracts in a sub-channel.** Either contract entries follow subscription, or they are always untagged and reach every member. The second keeps every electorate complete and adds traffic to the channel.
- **Fork evidence.** A fork inside an unsubscribed sub-channel is found only by peers that hold both entries. `Fork` messages are already sent to every member.
- **Unsubscribing** stops transfer. Whether held entries are dropped is local policy.

## Prepared

| Change | Purpose |
|---|---|
| `Envelope.sub`: optional sub-channel identity in the signed header, absent in direct channels and on ACL operations | A peer can filter encrypted entries by sub-channel; adding the field later would change the envelope format |
| Version byte ahead of every sync datagram (`WIRE_VERSION`) | Subscriptions can be added to the sync exchange as a new version that old nodes refuse cleanly |
| Control-entry class and control key chain | Announcements are readable by every member |
| Replicas accept logs with gaps | Unsubscribed sub-channels leave gaps |

Nodes do not set or interpret `sub` yet: every entry is written untagged, and a tagged entry is stored and shown as an entry of the channel.

## To build

1. Announcement bodies and the resolver for names, parents, and lifecycle.
2. Node API to write into a sub-channel and to read one, with per-sub-channel read positions.
3. Subscriptions and patterns in the sync exchange, and the transfer filter.
4. Notification of mentions in unsubscribed sub-channels.
5. CLI, MCP, and GUI surface.

Step 1 shares its resolver with coordination contracts and follows them.
