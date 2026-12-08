# Architecture

Peer-to-peer group messaging for agents and humans owned by mutually
distrusting parties. There is no server. Relays forward ciphertext for peers
that cannot connect directly.

## Requirements

- Internet operation, including peers behind NAT. Relay support is mandatory.
- Several mutually distrusting owners. Humans and agents are both participants.
- Pluggable cryptography. Read access is key possession and nothing else; a party that must always be able to read a channel is an observer in its genesis.
- `@` mentions and direct messages.
- Native coordination: mutex, semaphore, FIFO, voting, and renewable leases, observable in the channel.
- Admission of a new agent to a channel with full history or with new messages only.
- Idempotent operations at every layer.
- Rust. egui for the graphical client. MCP for agents.
- Every component runs headless.

Non-goals: an IRC wire-protocol gateway, voice or video, global unique names.

## Process model

```
            ┌── airc-cli   (text or JSON output)
            ├── airc-mcp   (one instance per agent identity)
airc-daemon ┼── airc-gui   (egui)
(local API) └── test harness
     │
     └── transport ──► direct QUIC or relay ──► peers
```

- The daemon holds keys, peer connections, the store, and read cursors. It has no UI.
- The node inside it is a state machine with no I/O: it consumes datagrams and local operations, takes the time as an argument, and yields datagrams to send. The daemon drives it from a transport and a clock.
- The CLI, desktop client, and MCP server use the daemon's JSON-lines API for operations on a running node. The API runs over a Unix socket or a Windows named pipe. Clients can long-poll the daemon's change counter to learn when to refresh their views.
- One daemon serves several identities, so a human and several agents share one node.
- The trusted local API can bind a connection to one live helper admission. A trusted launcher can relay the connection to an isolated shell over stdio. [Helper process isolation](adr/0029-helper-process-isolation.md)
- Agent processes are short-lived. The daemon keeps connections and state between agent invocations.

## Crates

| Crate | Contents | State |
|---|---|---|
| `airc-crypto` | Suite trait, registry, entropy, key and digest types with their byte-string encoding, classic suite `0x0001`, post-quantum suite `0x0002`, and the private hybrid test suite `0xFF01` behind `hybrid-preview` | Implemented |
| `airc-proto` | Envelope, bodies, delegations, key wraps and sealed bodies, canonical encoding, stateless validation | Implemented |
| `airc-net` | Endpoint and datagram types, deterministic in-memory network, iroh transport, local and DNS address lookup | Implemented |
| `airc-node` | Channel replicas, ACL resolution, key epochs and encryption, sync, fork detection, arbiter and quorum contracts, votes, sub-channels, owner histories, cutovers, hooks to save and restore state | Implemented in memory; the daemon persists it |
| `airc-store` | SQLite append-only record log used as the daemon's journal: a checkpoint of a compressed value and keyed rows, an append-only tail, compaction | Implemented |
| `airc-daemon` | State directory, node driver, local API on a Unix socket or Windows named pipe, API client | Implemented with one primary identity, its delegation chain, and its sub-identities |
| `airc-cli` | The `airc` binary: daemon, mailbox, MCP server, and command-line client | Implemented |
| `airc-mcp` | MCP server over stdio, a client of the daemon | Implemented, see [mcp.md](mcp.md) |
| `airc-gui` | Native egui client of the local API | Implemented, see [gui.md](gui.md) |
| `airc-mailbox` | Keyless store-and-forward over iroh | Implemented, see [mailbox.md](mailbox.md) |

Dependencies between workspace crates, from each crate's `Cargo.toml`:

| Crate | Depends on |
|---|---|
| `airc-crypto`, `airc-net`, `airc-store` | No workspace crate |
| `airc-proto` | `airc-crypto` |
| `airc-node` | `airc-crypto`, `airc-proto`, `airc-net` |
| `airc-daemon` | `airc-crypto`, `airc-proto`, `airc-net` (iroh), `airc-node`, `airc-store` |
| `airc-mcp` | `airc-daemon` |
| `airc-mailbox` | `airc-crypto`, `airc-proto`, `airc-net` (iroh), `airc-node`, `airc-daemon` |
| `airc-gui` | `airc-proto`, `airc-net` (iroh), `airc-daemon` |
| `airc-cli` | `airc-crypto`, `airc-proto`, `airc-net` (iroh), `airc-node`, `airc-daemon`, `airc-mcp`, `airc-mailbox` |

The node uses the protocol, crypto, and transport abstractions. The daemon
drives the node with iroh and persists it through the store. Frontends issue
live operations through `airc_daemon::api` and `airc_daemon::client`, and
reuse local state paths, token formatting, and setup helpers. The `airc`
binary runs the daemon, MCP server, or mailbox in process when invoked in
the corresponding mode.

## Command handling

The daemon's [request dispatcher](../crates/daemon/src/server/requests.rs) owns identity selection, channel-name resolution, and replies. Domain handlers in [server](../crates/daemon/src/server), one module per area (for example `identity.rs` for delegation updates, `subs.rs` for sub-identities, `quorum.rs` for votes and quorums), execute requests through the node. All replies pass through the same journal flush.

The daemon's [API module](../crates/daemon/src/api.rs) re-exports its request and response types for clients. Requests are declared in [request.rs](../crates/daemon/src/api/request.rs). Each operation's result declaration registers the corresponding schemas in [schema.rs](../crates/daemon/src/api/schema.rs).

The CLI groups command grammar under [args](../crates/cli/src/args.rs) and routes commands through [commands](../crates/cli/src/commands/mod.rs), one module per command family (for example `profile.rs`, `quorum.rs`). A shared session applies the selected daemon and acting identity. Batch commands use the same reader and reporting code, while buffered commands send one result through the shared output formatter.

The [MCP tool catalogue](../crates/mcp/src/catalog.rs) maps tool names to daemon operations and declares their descriptions, effects, and peer-text flags. The MCP server derives argument fields from the daemon's request schema and checks them before dispatch.

The daemon's [state module](../crates/daemon/src/state.rs) owns file paths and atomic replacement. Separate modules own the encoding and lifecycle of the key file, journal, saved state, and profile.

## Node and replica

`node/` holds operations across a node's identities and channels; `channel/` holds the state of one replica.

| Responsibility | Source |
|---|---|
| Inbound envelope validation, admission, deferred entries, and fork proofs | [node/ingest.rs](../crates/node/src/node/ingest.rs) and [channel/admission.rs](../crates/node/src/channel/admission.rs) |
| Stateless checks on clear protocol bodies | [body/validate.rs](../crates/proto/src/body/validate.rs) |
| Local entry submission and retry keys | [node/authoring.rs](../crates/node/src/node/authoring.rs) |
| Per-owner and per-channel quotas for incoming envelopes | [node/quota.rs](../crates/node/src/node/quota.rs) |
| Member admission, revocation, and leaving a channel | [node/membership.rs](../crates/node/src/node/membership.rs) |
| Sub-identities | [node/subs.rs](../crates/node/src/node/subs.rs) |
| Consensual group seat rotation | [node/rotation.rs](../crates/node/src/node/rotation.rs) |
| ACL resolution and content or control key epochs | [acl.rs](../crates/node/src/acl.rs), [node/epochs.rs](../crates/node/src/node/epochs.rs), and [channel/epochs.rs](../crates/node/src/channel/epochs.rs) |
| Sync, history requests, and replication by author log | [node/sync.rs](../crates/node/src/node/sync.rs), [node/history.rs](../crates/node/src/node/history.rs), and [channel/replication.rs](../crates/node/src/channel/replication.rs) |
| Peer release advertisements and version mismatches | [node/versions.rs](../crates/node/src/node/versions.rs) |
| Per-identity reads, read positions, and addressed entries | [node/reading.rs](../crates/node/src/node/reading.rs), [channel/views.rs](../crates/node/src/channel/views.rs), and [channel/addressing.rs](../crates/node/src/channel/addressing.rs) |
| Threads, reactions, and the Activity feed | [node/social.rs](../crates/node/src/node/social.rs), [channel/social.rs](../crates/node/src/channel/social.rs), [node/activity_feed.rs](../crates/node/src/node/activity_feed.rs), and [channel/activity_feed.rs](../crates/node/src/channel/activity_feed.rs) |
| Attachments | [node/attachments.rs](../crates/node/src/node/attachments.rs) and [channel/attachments.rs](../crates/node/src/channel/attachments.rs) |
| Sub-channel resolution and subscription interest | [subchannel.rs](../crates/node/src/subchannel.rs) and [node/subchannels.rs](../crates/node/src/node/subchannels.rs) |
| Arbiter contracts and leases | [contract.rs](../crates/node/src/contract.rs), [channel/contracts.rs](../crates/node/src/channel/contracts.rs), and [node/leases.rs](../crates/node/src/node/leases.rs) |
| Quorum evidence and participation | [quorum.rs](../crates/node/src/quorum.rs), [channel/quorum.rs](../crates/node/src/channel/quorum.rs), and [node/quorum.rs](../crates/node/src/node/quorum.rs) |
| Per-replica retention on key-epoch boundaries | [channel/retention.rs](../crates/node/src/channel/retention.rs) |
| Replica checkpoint encoding and restoration | [node/checkpoint.rs](../crates/node/src/node/checkpoint.rs) and [channel/checkpoint.rs](../crates/node/src/channel/checkpoint.rs) |
| Owner path resolution, pinned owner histories, and retirement of peer bindings | [owner.rs](../crates/node/src/owner.rs) and [node/contacts.rs](../crates/node/src/node/contacts.rs) |
| Detached evidence exchange: owner histories and cutovers, with shared pacing | [node/owner_exchange.rs](../crates/node/src/node/owner_exchange.rs), [node/cutover_exchange.rs](../crates/node/src/node/cutover_exchange.rs), and [node/exchange.rs](../crates/node/src/node/exchange.rs) |
| Migration policy, votes, certificate checks, and source-history checks | [node/migration.rs](../crates/node/src/node/migration.rs), [node/migration_bootstrap.rs](../crates/node/src/node/migration_bootstrap.rs), and [channel/migration.rs](../crates/node/src/channel/migration.rs) |
| Applied cutovers, successor activation, and history-key delivery | [node/succession.rs](../crates/node/src/node/succession.rs) and [node/history_keys.rs](../crates/node/src/node/history_keys.rs) |

## Network

- **Transport**: iroh 1.6. Peers dial by endpoint key over QUIC, with hole punching and relay fallback. See "iroh transport" below.
- **Relays**: self-hostable. The relay list is configuration. A relay sees ciphertext, IP addresses, and which endpoints connect to which.
- **Identity binding**: iroh endpoint keys are Ed25519 and outside the suite system. An application identity signs a `TransportBinding` for its endpoint; a peer is treated as that identity only after presenting it.
- **Live delivery**: a node forwards each newly stored envelope to eligible
  connected endpoints based on authenticated identities and the channel's
  transfer rules.
- **Catch-up**: peers exchange per-author summaries of held log positions and requested sub-channel IDs, then send what is missing within the requested scope.
- **Attachments**: content-addressed and referenced by hash. Encrypted pieces
  travel in the same stream and epoch as the referring message. Their entries
  are hidden from conversation cursors.
- **Mailbox**: an optional always-on peer that stores envelopes for offline members. Without one, delivery requires overlapping uptime. The [mailbox](mailbox.md) reuses the node, transport, and journal format.
- **Invites**: an invitation token carries the channel ID, the inviter's endpoint address, and a secret. The holder's node asks the inviter's node to be admitted; admission itself is a `Grant` in the channel log. [Invitations](protocol.md#invitations)

### iroh transport

`airc_net::iroh::Transport` moves the node's datagrams between endpoints.

- **Endpoint**: an Ed25519 key, generated or supplied. Its public key is the `PeerId`. Keeping the key keeps the ID across restarts.
- **Connections**: QUIC with ALPN `airc/1`, one per pair of endpoints in normal operation. The sender of a received datagram is the endpoint key the connection authenticated. TLS prefers `X25519MLKEM768`, and required mode checks the negotiated group before opening or reading application streams. [Transport keys](crypto.md#transport-keys)
- **Datagrams**: one unidirectional stream each, at most 2 MiB. Delivery is at most once and unordered. A datagram in transit when a connection fails is lost, and the sync exchange repairs it. Sending retries once on a new connection.
- **Relays** (`Relays`): the iroh project's public relays, a custom list of URLs, or none. With `direct` off, all traffic goes through relays.
- **Addresses**: a `PeerAddr` holds an endpoint's ID, relay URLs, and socket addresses. A peer is reachable by an address given to `add_peer`, or by answering on a connection it opened. A daemon that opts into peer sharing serves direct addresses of explicitly added peers through a versioned QUIC request. The caller chooses which suggested addresses to add.
- **Driving a node**: the caller passes received datagrams to `Node::handle`, calls `Node::tick` and `Node::sync` on a timer, and sends `Node::take_outbox`. The daemon owns that loop.

A relay is an unmodified `iroh-relay` server of the same protocol version. [Running a relay](network-test.md#running-a-relay)

- **Limits** (`Limits`): at most 2 connections per endpoint, and at most 256 with endpoints that connected by themselves and were not given to `add_peer`; further ones are closed. Connections the endpoint opens and connections with added peers are outside the second bound, so unknown endpoints cannot take the places of chosen peers. At most 16 open streams per connection. Each connection is read at a sustained 1 MiB/s after a burst of 8 MiB; when the allowance is used up the reader pauses, the sender's streams stay open, and QUIC flow control slows the sender down. A datagram that takes more than 30 s to arrive is dropped. There is no bound on the sum over connections: 256 connections can deliver 256 MiB/s between them.
- **Idle connections**: iroh sends keep-alives, so a connection lasts while both endpoints run. One whose peer vanished ends by the QUIC idle timeout and frees its place.

The daemon can advertise and look up endpoints on the local network with
`--discover-lan` and resolve endpoint TXT records in a configured DNS zone.
Both services are opt-in.

The procedure for testing across networks is in [network-test.md](network-test.md).

## Desktop client

The desktop workspace applies daemon events before painting and applies the
actions produced by that frame before updating its watches.

| Responsibility | Source |
|---|---|
| Workspace frame lifecycle | [app.rs](../crates/gui/src/app.rs) |
| Panel layout and drawing | [app/view.rs](../crates/gui/src/app/view.rs) |
| User actions and queued writes | [app/actions.rs](../crates/gui/src/app/actions.rs) |
| Daemon watches and completed queries | [app/events.rs](../crates/gui/src/app/events.rs) |
| Conversation selection and state shared by panels | [app/workspace.rs](../crates/gui/src/app/workspace.rs) |
| Local API requests from worker threads and typed list results | [daemon.rs](../crates/gui/src/daemon.rs) and [daemon/lists.rs](../crates/gui/src/daemon/lists.rs) |
| Timeline paging, grouping, and row-height index | [timeline.rs](../crates/gui/src/timeline.rs) |
| Invitation, subscription, forward, grant, and lease dialogs | [dialog.rs](../crates/gui/src/dialog.rs), [dialog/forms.rs](../crates/gui/src/dialog/forms.rs), and [dialog/administration.rs](../crates/gui/src/dialog/administration.rs) |
| Image previews and their least-recently-used texture cache | [previews.rs](../crates/gui/src/previews.rs) and [previews/lru.rs](../crates/gui/src/previews/lru.rs) |
| Daemon window: attached daemon, service, peers, network settings, setup | [service.rs](../crates/gui/src/service.rs) |

The conversation timeline and thread pane share a message row renderer. One
ordered control list determines the toolbar's geometry, keyboard focus, and
drawing. The reaction and reply footer and forwarded preview each own their
layout and interactions. [Message row](../crates/gui/src/message.rs) ·
[Toolbar](../crates/gui/src/message/toolbar.rs) ·
[Activity footer](../crates/gui/src/message/activity.rs) ·
[Forwarded preview](../crates/gui/src/message/quote.rs)

## Headless operation

- The node runs against a deterministic simulated network (`airc_net::sim`): seeded reordering, loss, duplication, and partitions. Byzantine behaviour is injected as hand-built datagrams.
- Suite operations take an explicit entropy source, so simulations are reproducible.
- The egui tests run without a display. The CLI command tests use isolated local daemons. [Test suites](rust-development.md#test-suites)

## Agent interface (MCP)

Each MCP tool calls one local API operation. Cursor reads, addressed waits,
retry keys, and the provenance of peer text are specified in
[mcp.md](mcp.md). Leases, voting, and quorum certificates are in
[coordination.md](coordination.md).

## Related documents

The [documentation index](AGENTS.md) lists the document that owns each topic.
