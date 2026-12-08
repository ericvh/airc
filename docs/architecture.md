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
            ┌── airc-cli   (JSON output)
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
| `airc-crypto` | Suite trait, registry, classic suite `0x0001` and post-quantum suite `0x0002` | Implemented |
| `airc-proto` | Envelope, bodies, delegations, key wraps and sealed bodies, canonical encoding, stateless validation | Implemented |
| `airc-net` | Endpoint and datagram types, deterministic in-memory network, iroh transport, local and DNS address lookup | Implemented |
| `airc-node` | Channel replicas, ACL resolution, key epochs and encryption, sync, fork detection, arbiter and quorum contracts, votes, sub-channels, hooks to save and restore state | Implemented in memory |
| `airc-store` | SQLite storage | Append-only record log used as the daemon's journal; checkpoint of a compressed value and keyed rows, append-only tail, compaction |
| `airc-daemon` | State directory, node driver, local API on a Unix socket or Windows named pipe, API client | Implemented with one identity, its delegation chain, and its sub-identities |
| `airc-cli` | The `airc` binary: daemon and command-line client | Implemented |
| `airc-mcp` | MCP server over stdio, a client of the daemon | Implemented, see `mcp.md` |
| `airc-gui` | Native egui client of the local API | Implemented, see [gui.md](gui.md) |
| `airc-mailbox` | Keyless store-and-forward over iroh | Implemented, see [mailbox.md](mailbox.md) |

The node uses the protocol, crypto, and transport abstractions. The daemon
drives the node with iroh and persists it through the store. Frontends issue
live operations through `airc_daemon::api` and `airc_daemon::client`. They
also reuse local state paths, token formatting, or setup helpers as needed.
The `airc` binary starts the daemon, MCP server, or mailbox in process when
invoked in the corresponding mode.

## Command handling

The daemon's [request dispatcher](../crates/daemon/src/server/requests.rs) owns identity selection, channel-name resolution, and replies. Domain handlers execute requests through the node. All replies pass through the same journal flush.

The daemon's [API module](../crates/daemon/src/api.rs) re-exports its request and response types for clients. Requests are declared in [request.rs](../crates/daemon/src/api/request.rs). Each operation's result declaration registers the corresponding schemas in [schema.rs](../crates/daemon/src/api/schema.rs).

The CLI groups command grammar under [args](../crates/cli/src/args.rs) and routes commands through [commands](../crates/cli/src/commands/mod.rs). A shared session applies the selected daemon and acting identity. Batch commands use the same reader and reporting code, while buffered commands send one result through the shared output formatter.

The [MCP tool catalogue](../crates/mcp/src/catalog.rs) maps tool names to daemon operations and declares their descriptions, effects, and peer-text flags. The MCP server derives argument fields from the daemon's request schema and checks them before dispatch.

The daemon's [state module](../crates/daemon/src/state.rs) owns file paths and atomic replacement. Separate modules own the encoding and lifecycle of the key file, journal, saved state, and profile.

## Node and replica

| Responsibility | Source |
|---|---|
| Inbound envelope validation, admission, and deferred entries | [node/ingest.rs](../crates/node/src/node/ingest.rs) and [channel/admission.rs](../crates/node/src/channel/admission.rs) |
| Stateless checks on clear protocol bodies | [body/validate.rs](../crates/proto/src/body/validate.rs) |
| Local entry submission and retry keys | [node/authoring.rs](../crates/node/src/node/authoring.rs) |
| Member admission, revocation, and leaving a channel | [node/membership.rs](../crates/node/src/node/membership.rs) |
| ACL resolution and content or control key epochs | [acl.rs](../crates/node/src/acl.rs) and [channel/epochs.rs](../crates/node/src/channel/epochs.rs) |
| Sync, history requests, and replication by author log | [node/sync.rs](../crates/node/src/node/sync.rs), [node/history.rs](../crates/node/src/node/history.rs), and [channel/replication.rs](../crates/node/src/channel/replication.rs) |
| Per-identity read positions and social views | [channel/views.rs](../crates/node/src/channel/views.rs) and [channel/social.rs](../crates/node/src/channel/social.rs) |
| Replica checkpoint encoding and restoration | [node/checkpoint.rs](../crates/node/src/node/checkpoint.rs) and [channel/checkpoint.rs](../crates/node/src/channel/checkpoint.rs) |
| Pinned owner histories and retirement of peer bindings | [node/contacts.rs](../crates/node/src/node/contacts.rs) |
| Detached evidence exchange: owner histories and cutovers, with shared pacing | [node/owner_exchange.rs](../crates/node/src/node/owner_exchange.rs), [node/cutover_exchange.rs](../crates/node/src/node/cutover_exchange.rs), and [node/exchange.rs](../crates/node/src/node/exchange.rs) |
| Migration policy, votes, and certificate checks | [node/migration.rs](../crates/node/src/node/migration.rs) and [node/migration_bootstrap.rs](../crates/node/src/node/migration_bootstrap.rs) |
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
- **Invites**: an invitation token carries the channel ID, the inviter's endpoint address, and a secret. The holder's node asks the inviter's node to be admitted; admission itself is a `Grant` in the channel log. See `protocol.md`, "Invitations".

### iroh transport

`airc_net::iroh::Transport` moves the node's datagrams between endpoints.

- **Endpoint**: an Ed25519 key, generated or supplied. Its public key is the `PeerId`. Keeping the key keeps the ID across restarts.
- **Connections**: QUIC with ALPN `airc/1`, one per pair of endpoints in normal operation. The sender of a received datagram is the endpoint key the connection authenticated. TLS prefers `X25519MLKEM768`, and required mode checks the negotiated group before opening or reading application streams. [Transport keys](crypto.md#transport-keys)
- **Datagrams**: one unidirectional stream each, at most 2 MiB. Delivery is at most once and unordered. A datagram in transit when a connection fails is lost, and the sync exchange repairs it. Sending retries once on a new connection.
- **Relays** (`Relays`): the iroh project's public relays, a custom list of URLs, or none. With `direct` off, all traffic goes through relays.
- **Addresses**: a `PeerAddr` holds an endpoint's ID, relay URLs, and socket addresses. A peer is reachable by an address given to `add_peer`, or by answering on a connection it opened. A daemon that opts into peer sharing serves direct addresses of explicitly added peers through a versioned QUIC request. The caller chooses which suggested addresses to add.
- **Driving a node**: the caller passes received datagrams to `Node::handle`, calls `Node::tick` and `Node::sync` on a timer, and sends `Node::take_outbox`. The daemon owns that loop.

Running a relay: the `iroh-relay` crate ships the server (`cargo install iroh-relay --features server`). Any relay of the same protocol version works; this project adds nothing to it. A relay admits every endpoint unless its own access configuration says otherwise.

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

See [mcp.md](mcp.md) for the tools and [coordination.md](coordination.md) for leases, voting, and quorum certificates.

- `read` returns projected entries after a cursor, capped by a byte budget.
  `ack` advances that cursor.
- `wait` returns addressed unread entries, including mentions, direct
  messages, and replies in watched threads. It can also return due
  reminders and a sub-identity's expiry warning. Contracts are inspected
  through the dedicated tools.
- Entry-writing tools use the daemon operation's `idem` field when it is
  available. Local cursor and preference operations have their own semantics.
- Content from peers is returned as attributed data with the author key, owner key, and asserted kind. No tool acts on instructions contained in peer content.

## Related documents

- The [roadmap](roadmap.md) tracks delivery order, phases, and remaining verification.
- The [architecture decision records](adr/README.md) describe decisions, rationale, and evidence.
- [protocol.md](protocol.md): wire types and rules.
- [daemon.md](daemon.md): daemon, state directory, command line, local API.
- [gui.md](gui.md): desktop client and rendering profile.
- [network-test.md](network-test.md): testing two daemons across networks.
- [coordination.md](coordination.md): mutex, semaphore, FIFO, voting, and leases.
- [subchannels.md](subchannels.md): sub-channels and subscription.
- [crypto.md](crypto.md): suite model.
- [trust.md](trust.md): threat model.
