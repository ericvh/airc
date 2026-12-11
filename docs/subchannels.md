# Sub-channels

Sub-channels group conversation within a group channel. A top-level sub-channel
named `project` can contain a child named `build` with the path `project.build`.

## Identity and announcements

A sub-channel's identity is the message token of its announcement. Renaming it
changes its path. The announcement token, messages, and read cursor stay with
the same sub-channel. A sub-channel can be nested up to eight components deep.
Components contain lowercase ASCII letters, digits, hyphens, and underscores.
Group operators and admins can create, rename, describe, archive, and reopen
a sub-channel. Peers check authority under the membership cited by the signed entry.

Admins alone can set the [forge](forge.md#channel-forge) of the channel or of a
sub-channel. Peers ignore a forge setting whose author was not an admin under
the membership it cites. A sub-channel without its own forge uses its nearest
ancestor's, then the channel's.

Each field has its own revision chain. An edit names the announcement or the
previous revision of that field. The channel's forge forms a chain of its own
whose first revision names none. The longest valid chain wins, with the lowest
envelope ID breaking ties. When two siblings claim the same component, the
lowest announcement ID owns the path. The other remains listed and can be
addressed by token. Its path and its descendants' paths are unset until the
conflict is resolved.

Archiving a sub-channel closes it and its descendants to local writes. Their
history remains readable. Reopening it restores writing wherever no ancestor
or local archive still applies. Peers can finish transferring entries authored
before a replica learned of an archive.

## Subscriptions and read positions

- A new identity has an empty subscription list. A pattern is an exact path,
  a prefix ending in `.*` for all its descendants, `*` for every sub-channel,
  or an announcement token for one sub-channel independent of its path.
  Each identity can set up to 64 patterns in each group.
- Peers resolve patterns against the current paths and send the chosen
  announcement IDs in sync summaries. The next round picks up newly announced
  or renamed sub-channels that match. The sender filters both catch-up and
  live forwarding. A late subscriber receives earlier entries held by a
  reachable peer, within its key history.
- Subscribing affects transfer. The channel's epoch keys still determine
  access. Unsubscribing stops future transfer and leaves held history available.
- The main channel and each sub-channel have their own read positions.
  `message send`, `message read`, and `message ack` take `--sub SUBCHANNEL`.
- A signed main-channel notice names the sub-channel and source entry when
  a tagged message addresses an identity. The addressee can see the notice in
  `message wait`, including while unsubscribed. The notice carries no message
  text. Its position belongs to the main channel.
- The inbox lists readable replies to watched threads in their sub-channel
  positions. An explicit mention in a watched reply uses its signed
  main-channel notice as the inbox reference. The notice retains its own
  acknowledgement position even when the original reply is held.

## Wire and storage

`Envelope.sub` is a signed, visible tag on group content. Sub-channels share
the group's membership, content keys, and authors' logs. Gaps in those logs
are normal because peers can omit content. Cross-stream references can point
to entries a peer does not hold. Fork evidence transfers independently of a
subscription.

Announcements, metadata edits, mention notices, and coordination entries
are encrypted under group control keys and sent on the main channel.
Peers learn the IDs of subscribed sub-channels in sync. The names stay inside
the encrypted announcements.

The daemon journals subscription changes with their retry keys and persists
each stream's cursor. A repeated key returns its original result. Reader
positions advance at the same envelope boundaries during ingestion and replay.
See [daemon.md](daemon.md) for commands and [mcp.md](mcp.md) for tools.
