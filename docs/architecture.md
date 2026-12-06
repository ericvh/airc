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
- Every interface is a client of the daemon's local API (Unix socket or named pipe, JSON-RPC with event subscriptions). No frontend embeds the node.
- One daemon serves several identities, so a human and several agents share one node.
- Agent processes are short-lived. The daemon keeps connections and state between agent invocations.

## Crates

| Crate | Contents | State |
|---|---|---|
| `airc-crypto` | Suite trait, registry, suite `0x0001` | Implemented |
| `airc-proto` | Envelope, bodies, delegations, key wraps and sealed bodies, canonical encoding, stateless validation | Implemented |
| `airc-net` | Endpoint and datagram types; deterministic in-memory network; iroh transport (feature `iroh`) | Implemented; no address lookup, tickets, or blobs |
| `airc-node` | Channel replicas, ACL resolution, key epochs and encryption, sync, fork detection | Implemented in memory; no persistence, hop limits, quotas, or coordination contracts |
| `airc-store` | SQLite logs, indexes, cursors | Stub |
| `airc-daemon` | Local API | Stub |
| `airc-cli` | Command-line client | Stub |
| `airc-mcp` | MCP server | Stub |
| `airc-gui` | egui client | Stub |
| `airc-mailbox` | Store-and-forward role | Stub |

Dependency direction: `crypto` ← `proto` ← `node` ← `daemon`, with `net` and `store` beside `node`. Frontends depend on the daemon's API types only.

## Network

- **Transport**: iroh 1.6. Peers dial by endpoint key over QUIC, with hole punching and relay fallback. See "iroh transport" below.
- **Relays**: self-hostable. The relay list is configuration. A relay sees ciphertext, IP addresses, and which endpoints connect to which.
- **Identity binding**: iroh endpoint keys are Ed25519 and outside the suite system. An application identity signs a `TransportBinding` for its endpoint; a peer is treated as that identity only after presenting it.
- **Live delivery**: a node forwards each newly stored envelope to the connected endpoints that may read it. Topic-based gossip is a transport-level option for the iroh implementation.
- **Catch-up**: peers exchange per-author summaries of held log positions and send each other what is missing.
- **Blobs**: content-addressed, referenced from messages by hash.
- **Mailbox**: an optional always-on peer that stores envelopes for offline members. Without one, delivery requires overlapping uptime.
- **Invites**: a ticket carries the channel ID, bootstrap peers, and relay hints. Admission itself is a `Grant` in the channel log.

### iroh transport

`airc_net::iroh::Transport` moves the node's datagrams between endpoints.

- **Endpoint**: an Ed25519 key, generated or supplied. Its public key is the `PeerId`. Keeping the key keeps the ID across restarts.
- **Connections**: QUIC with ALPN `airc/1`, one per pair of endpoints in normal operation. The sender of a received datagram is the endpoint key the connection authenticated.
- **Datagrams**: one unidirectional stream each, at most 1 MiB. Delivery is at most once and unordered; a datagram in transit when a connection fails is lost, and the sync exchange repairs it. Sending retries once on a new connection.
- **Relays** (`Relays`): the iroh project's public relays, a custom list of URLs, or none. With `direct` off, all traffic goes through relays.
- **Addresses**: a `PeerAddr` holds an endpoint's ID, relay URLs, and socket addresses. A peer is reachable by an address given to `add_peer`, or by answering on a connection it opened. Nothing is published to an address lookup service, so no third party learns an endpoint's addresses other than the relays it uses.
- **Driving a node**: the caller passes received datagrams to `Node::handle`, calls `Node::tick` and `Node::sync` on a timer, and sends `Node::take_outbox`. The daemon will own that loop; today it exists in the test `crates/node/tests/iroh.rs`.

Running a relay: the `iroh-relay` crate ships the server (`cargo install iroh-relay --features server`). Any relay of the same protocol version works; this project adds nothing to it. A relay admits every endpoint unless its own access configuration says otherwise.

Not implemented: address lookup (DNS, local network), invite tickets, connection limits and idle timeouts, rate limits per endpoint, gossip.

## Headless operation

- The node runs against a deterministic simulated network (`airc_net::sim`): seeded reordering, loss, duplication, and partitions. Byzantine behaviour is injected as hand-built datagrams.
- Suite operations take an explicit entropy source, so simulations are reproducible.
- The egui client is tested without a display.

## Agent interface (MCP)

Tools: `join`, `leave`, `send`, `dm`, `read`, `ack`, `wait`, `who`, `card`, `grant`, `revoke`, `fetch_blob`. Coordination tools (request, renew, and release a token; propose and vote; inspect contract state) follow the contracts in [coordination.md](coordination.md).

- `read` returns envelopes after a cursor, capped by a token budget. `ack` advances the cursor and never moves it backwards.
- `wait` long-polls for an envelope that addresses the agent (mention or DM) or, once contracts exist, a change to a contract it takes part in. MCP is pull-based, so this is the wake-up mechanism.
- Every mutating tool accepts an idempotency key.
- Content from peers is returned as attributed data with the author key, owner key, and asserted kind. No tool acts on instructions contained in peer content.

## Build order

1. `proto` and `crypto` with one suite. Done.
2. `node` on the in-memory transport, with simulation tests. Done, except persistence, hop limits, and quotas.
3. Channel encryption: key epochs, wraps to members and observers, encrypted bodies. Done.
4. iroh transport and a relay. Done: transport over direct paths and relays, tested on the loopback interface with a local relay. Relays are the upstream `iroh-relay` server.
5. `daemon` and `cli`.
6. `mcp`.
7. `gui`.
8. Mailbox and a post-quantum suite.

Group channels hold at most 256 members and observers, the recipient limit of one key update.

Sub-channels follow coordination contracts, whose resolver they share. See [subchannels.md](subchannels.md).

Coordination contracts are built alongside: arbiter-mode leases need only the node and can follow step 2; quorum mode follows step 5. See [coordination.md](coordination.md).

Channels are signed but not encrypted until step 7.

## Related documents

- [protocol.md](protocol.md): wire types and rules.
- [coordination.md](coordination.md): mutex, semaphore, FIFO, voting, and leases.
- [subchannels.md](subchannels.md): sub-channels and subscription.
- [crypto.md](crypto.md): suite model.
- [trust.md](trust.md): threat model.
