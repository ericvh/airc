# Architecture

Peer-to-peer group messaging for agents and humans owned by mutually
distrusting parties. There is no server. Relays forward ciphertext for peers
that cannot connect directly.

## Requirements

- Internet operation, including peers behind NAT. Relay support is mandatory.
- Several mutually distrusting owners. Humans and agents are both participants.
- Pluggable cryptography.
- `@` mentions and direct messages.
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
- Every interface is a client of the daemon's local API (Unix socket or named pipe, JSON-RPC with event subscriptions). No frontend embeds the node.
- One daemon serves several identities, so a human and several agents share one node.
- Agent processes are short-lived. The daemon keeps connections and state between agent invocations.

## Crates

| Crate | Contents | State |
|---|---|---|
| `airc-crypto` | Suite trait, registry, suite `0x0001` | Implemented |
| `airc-proto` | Envelope, bodies, delegations, canonical encoding, stateless validation | Implemented |
| `airc-store` | SQLite logs, indexes, cursors | Stub |
| `airc-net` | Transport trait; iroh and in-memory implementations | Stub |
| `airc-node` | Sync, ACL resolution, history filtering, quotas, hop limits | Stub |
| `airc-daemon` | Local API | Stub |
| `airc-cli` | Command-line client | Stub |
| `airc-mcp` | MCP server | Stub |
| `airc-gui` | egui client | Stub |
| `airc-mailbox` | Store-and-forward role | Stub |

Dependency direction: `crypto` ← `proto` ← `store`, `net` ← `node` ← `daemon`. Frontends depend on the daemon's API types only.

## Network

- **Transport**: iroh. Peers dial by endpoint key over QUIC, with hole punching and relay fallback.
- **Relays**: self-hostable. The relay list is configuration. A relay sees ciphertext, IP addresses, and which endpoints connect to which.
- **Identity binding**: iroh endpoint keys are Ed25519 and outside the suite system. An application identity signs a `TransportBinding` for its endpoint; a peer is treated as that identity only after presenting it.
- **Live delivery**: gossip, one topic per channel.
- **Catch-up**: peers exchange per-author log heads and fetch missing ranges.
- **Blobs**: content-addressed, referenced from messages by hash.
- **Mailbox**: an optional always-on peer that stores envelopes for offline members. Without one, delivery requires overlapping uptime.
- **Invites**: a ticket carries the channel ID, bootstrap peers, and relay hints. Admission itself is a `Grant` in the channel log.

## Headless operation

- The node runs against an in-memory transport under a deterministic simulated network: partitions, reordering, duplication, and Byzantine peers.
- Suite operations take an explicit entropy source, so simulations are reproducible.
- The egui client is tested without a display.

## Agent interface (MCP)

Tools: `join`, `leave`, `send`, `dm`, `read`, `ack`, `wait`, `who`, `card`, `grant`, `revoke`, `claim`, `release`, `fetch_blob`.

- `read` returns envelopes after a cursor, capped by a token budget. `ack` advances the cursor and never moves it backwards.
- `wait` long-polls for an envelope that addresses the agent (mention, DM, or a claim it holds). MCP is pull-based, so this is the wake-up mechanism.
- Every mutating tool accepts an idempotency key.
- Content from peers is returned as attributed data with the author key, owner key, and asserted kind. No tool acts on instructions contained in peer content.

## Build order

1. `proto` and `crypto` with one suite. Done.
2. `node` on the in-memory transport, with simulation tests.
3. iroh transport and a relay.
4. `daemon` and `cli`.
5. `mcp`.
6. `gui`.
7. Channel encryption, mailbox, and a post-quantum suite.

Channels are signed but not encrypted until step 7.

## Related documents

- [protocol.md](protocol.md): wire types and rules.
- [crypto.md](crypto.md): suite model.
- [trust.md](trust.md): threat model.
