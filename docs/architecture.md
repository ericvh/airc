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
| `airc-crypto` | Suite trait, registry, entropy, key and digest types with their byte-string encoding, classic suite `0x0001`, post-quantum suite `0x0002`, and hybrid suite `0x0003` | Implemented |
| `airc-proto` | Envelope, bodies, delegations, key wraps and sealed bodies, canonical encoding, stateless validation | Implemented |
| `airc-net` | Endpoint and datagram types, deterministic in-memory network, iroh transport with peer authentication, local and DNS address lookup | Implemented |
| `airc-node` | Channel replicas, ACL resolution, key epochs and encryption, sync, fork detection, arbiter and quorum contracts, votes, sub-channels, owner histories, cutovers, hooks to save and restore state | Implemented in memory; the daemon persists it |
| `airc-store` | SQLite append-only record log used as the daemon's journal: a checkpoint of a compressed value and keyed rows, an append-only tail, compaction | Implemented |
| `airc-state` | State directory: paths, atomic file replacement, locks, upgrade backups, settings files, and their error type. No SQLite, credential store, or transport | Implemented |
| `airc-keys` | Key file: identity, KEM, and endpoint secret keys in clear, under a passphrase, or in the system credential store | Implemented |
| `airc-runtime` | What drives a node in a process: the journal, recording and sending after each event, the shutdown signal | Implemented; used by the daemon and the mailbox |
| `airc-api` | Local API contract: request and response types and schema, client, Unix socket or Windows named pipe, registry of running daemons, text forms of tokens; blocking connection targets and reconnecting connections, typed list calls, the participant assembly, and daemons on remote hosts through OpenSSH | Implemented |
| `airc-daemon` | The daemon: node driver loop, request handlers, saved local state, sub-identities, profile, offline delegation | Implemented with one primary identity, its delegation chain, and its sub-identities |
| `airc-cli` | The `airc` binary: daemon, mailbox, MCP server, and command-line client | Implemented |
| `airc-mcp` | MCP server over stdio, a client of the daemon | Implemented, see [mcp.md](mcp.md) |
| `airc-browser` | WASM login and conversation client of a separate WebSocket listener | [Browser guide](browser.md) |
| `airc-conversation` | Shared egui row header, wrapping and composer submission | Implemented |
| `airc-web` | Browser proof and restricted protocol | Implemented |
| `airc-gui` | Native egui client of the local API | Implemented, see [gui.md](gui.md) |
| `airc-mailbox` | Keyless store-and-forward over iroh | Implemented, see [mailbox.md](mailbox.md) |
| `airc-testing` | Runner and shared step-argument parsing for executable Gherkin features; a development dependency only | Implemented, see [ADR 0047](adr/0047-shared-behaviour-test-crate.md) |
| `xtask` | Development tasks run as `cargo xtask`: workspace check, scenario selection, mutation runs; no part of a release | Implemented, see [crate rules](../crates/xtask/AGENTS.md) |

Dependencies between workspace crates, from each crate's `Cargo.toml`:

| Crate | Depends on |
|---|---|
| `airc-crypto` | No workspace crate |
| `airc-proto` | `airc-crypto` |
| `airc-net` | No workspace crate; `airc-crypto` and `airc-proto` with the `iroh` feature, for peer authentication |
| `airc-state` | `airc-crypto`, `airc-net` |
| `airc-store` | `airc-state`; `airc-testing` in tests |
| `airc-node` | `airc-crypto`, `airc-proto`, `airc-net`; `airc-testing` in tests |
| `airc-keys` | `airc-crypto`, `airc-state` |
| `airc-runtime` | `airc-crypto`, `airc-net`, `airc-node`, `airc-proto`, `airc-state`, `airc-store` |
| `airc-api` | `airc-crypto`, `airc-net`, `airc-proto`, `airc-state` |
| `airc-daemon` | `airc-api`, `airc-web`, `airc-keys`, `airc-runtime`, `airc-crypto`, `airc-net` (iroh), `airc-node`, `airc-proto`, `airc-state`, `airc-store` |
| `airc-mcp` | `airc-api`, `airc-state` |
| `airc-mailbox` | `airc-runtime`, `airc-state`, `airc-store`, `airc-crypto`, `airc-net` (iroh), `airc-node`, `airc-proto`; `airc-testing` in tests |
| `airc-browser` | `airc-conversation`, `airc-web`, `airc-crypto` |
| `airc-conversation` | None |
| `airc-web` | `airc-crypto` |
| `airc-gui` | `airc-api`, `airc-conversation`, `airc-state`, `airc-proto`, `airc-net`; `airc-daemon` in tests |
| `airc-cli` | `airc-api`, `airc-web`, `airc-daemon`, `airc-state`, `airc-mcp`, `airc-mailbox`, `airc-crypto`, `airc-proto`, `airc-net` (iroh); `airc-node` and `airc-testing` in tests |
| `airc-testing` | No workspace crate |

`airc-net` builds its iroh transport only with the `iroh` feature; its
address and configuration types need no feature. The MCP server and the
desktop therefore link no iroh, SQLite, credential store, node, or daemon.

The node uses the protocol, crypto, and transport abstractions. The daemon
and the mailbox drive their nodes with iroh through `airc-runtime`, which
records them in the store. Frontends issue live operations through
`airc_api::api` and `airc_api::client`, and reuse state paths from
`airc-state` and token formatting, identity shortening, and relative times
from `airc_api::text`. The `airc`
binary runs the daemon, MCP server, or mailbox in process when invoked in
the corresponding mode.

## Command handling

The daemon's [request dispatcher](../crates/daemon/src/server/requests.rs) owns identity selection, channel-name resolution, and replies. Its `requests!` table is the one list of requests: the authority each needs, whether it changes local state without storing an entry, which advances the change counter, and the handler that answers it. The table generates both `classify` and the dispatch. Domain handlers in [server](../crates/daemon/src/server), one module per area (for example `identity.rs` for delegation updates, `subs.rs` for sub-identities, `quorum.rs` for votes and quorums), execute requests through the node, one function per operation. Datagrams received and work on the daemon's schedule (the node's tick, sync rounds, successions, admission through issued invitations, repeated join requests, the peer contact history) are in [background.rs](../crates/daemon/src/server/background.rs). All replies pass through the same journal flush.

Outside `server`, [owner_contacts.rs](../crates/daemon/src/owner_contacts.rs) reads `owner-contacts.yaml` and builds the transportless node that offline delegation and migration voting check owner evidence with. Its `offline_writer` opens a stopped daemon's journal under the state directory lock for an offline owner submission and for migration voting. [check.rs](../crates/daemon/src/check.rs) runs `airc daemon check`, and [backup.rs](../crates/daemon/src/backup.rs) `airc daemon backup`. `airc_daemon::Error::code`, `CheckError::code`, and `BackupError::code` give the error codes of a failed start or check; `airc_state::Error::code` those of state-directory files.

The [API module](../crates/api/src/api.rs) of `airc-api` holds the request and response types for clients. Requests are declared in [request.rs](../crates/api/src/api/request.rs). Each operation's result declaration registers the corresponding schemas in [schema.rs](../crates/api/src/api/schema.rs). [presentation.rs](../crates/api/src/presentation.rs) gives the kind and English summary of a protocol body that a `Message` carries; [attachment.rs](../crates/api/src/attachment.rs) reads a file within a limit and builds `message_attach`; [limits.rs](../crates/api/src/limits.rs) re-exports the protocol limits clients check. Message, channel, and quorum kinds are enums that serialize to their strings, with an `unknown` fallback for a kind a newer daemon adds. Blocking clients connect through [connection.rs](../crates/api/src/connection.rs): a `Target` (a local state directory, or a socket pinned to an expected primary identity and API version) and a `Connection` that reopens after a transport failure. [lists.rs](../crates/api/src/lists.rs) decodes list results; [participant.rs](../crates/api/src/participant.rs) assembles the `Participant` that `participant_get` returns, which the daemon and a client of a daemon without that operation share; [ssh.rs](../crates/api/src/ssh.rs) forwards a local socket to a daemon on a remote Unix host and finds the remote user's daemons with a script built from the state directory names of `airc-state` and the registry names of [discovery.rs](../crates/api/src/discovery.rs). The desktop uses the SSH module; the CLI and the MCP server offer no SSH options. [process.rs](../crates/api/src/process.rs) runs a child process within a time limit, for the SSH discovery and the desktop's calls of the `airc` command.

The CLI groups command grammar under [args](../crates/cli/src/args.rs) and routes commands through [commands](../crates/cli/src/commands/mod.rs), one module per command family (for example `profile.rs`, `quorum.rs`, `owner.rs`, `migration.rs`). A shared session applies the selected daemon and acting identity. Batch commands use the same reader and reporting code, while buffered commands send one result through the shared output formatter.

The [MCP tool catalogue](../crates/mcp/src/catalog.rs) maps tool names to daemon operations and declares their descriptions, effects, and peer-text flags. Each operation of `airc_api::api::Operation`, which the API generates with `Request` exhaustively matched, has one tool or is listed in `WITHOUT_TOOL`; a test checks this, so a new operation needs a decision about MCP. The MCP server derives argument fields from the daemon's request schema and checks them before dispatch.

[`airc-state`](../crates/state/src/lib.rs) owns file paths, atomic replacement, locks, and upgrade backups. Its [settings](../crates/state/src/settings.rs) module holds the versioned YAML engine and the `SettingsFile` trait that `daemon.yaml` and the desktop's `gui.yaml` implement, and [settings/daemon.rs](../crates/state/src/settings/daemon.rs) the `daemon.yaml` schema with the relay options of `daemon run` and `mailbox run`. `check_version` is the version check of the JSON state files `keys.json` and `state.json`. `version_of_json` reads the version of `signing.json`, `profile.json`, and `subs.json` through the same check. [`airc-keys`](../crates/keys/src/lib.rs) owns the key file, whose format and upgrades are in [file.rs](../crates/keys/src/file.rs), and [`airc-runtime`](../crates/runtime/src/journal.rs) the journal. The daemon's [state module](../crates/daemon/src/state.rs) owns the encoding and lifecycle of the saved state, sub-identities, profile, and signing marker, and `finish_upgrades` completes the upgrades of those files and the key file once the node is restored.

## Node and replica

`node/` holds operations across a node's identities and channels; `channel/` holds the state of one replica.

| Responsibility | Source |
|---|---|
| Local identities, delegation chains, and KEM key confirmation | [node/identities.rs](../crates/node/src/node/identities.rs) and [channel/epochs.rs](../crates/node/src/channel/epochs.rs) |
| Inbound envelope validation, admission, deferred entries, and fork proofs | [node/ingest.rs](../crates/node/src/node/ingest.rs) and [channel/admission.rs](../crates/node/src/channel/admission.rs) |
| Stateless checks on clear protocol bodies | [body/validate.rs](../crates/proto/src/body/validate.rs) |
| Local entry submission and retry keys | [node/authoring.rs](../crates/node/src/node/authoring.rs) |
| Per-owner and per-channel quotas for incoming envelopes | [node/quota.rs](../crates/node/src/node/quota.rs) |
| Member admission, revocation, and leaving a channel | [node/membership.rs](../crates/node/src/node/membership.rs) |
| Sub-identities | [node/subs.rs](../crates/node/src/node/subs.rs) |
| Consensual seat rotation | [node/rotation.rs](../crates/node/src/node/rotation.rs) |
| ACL resolution and content or control key epochs, key requests, and key entitlement | [acl.rs](../crates/node/src/acl.rs), [acl/ancestry.rs](../crates/node/src/acl/ancestry.rs), [node/epochs.rs](../crates/node/src/node/epochs.rs), and [channel/epochs.rs](../crates/node/src/channel/epochs.rs) |
| Sync, history requests, and replication by author log | [node/sync.rs](../crates/node/src/node/sync.rs), [node/history.rs](../crates/node/src/node/history.rs), and [channel/replication.rs](../crates/node/src/channel/replication.rs) |
| Peer release advertisements and version mismatches | [node/versions.rs](../crates/node/src/node/versions.rs) |
| Advertised names: the name advertisement frame sent and the names received. `SignedName` and the frame are in `airc-proto`; the daemon's choice of name and its precedence are in [server/names.rs](../crates/daemon/src/server/names.rs) | [node/names.rs](../crates/node/src/node/names.rs) |
| Per-identity reads, read positions, addressed entries, and text search | [node/reading.rs](../crates/node/src/node/reading.rs), [channel/views.rs](../crates/node/src/channel/views.rs), and [channel/addressing.rs](../crates/node/src/channel/addressing.rs) |
| Threads, reactions, and the Activity feed. Activity rows carry an `ActivityPreview`; the daemon writes the text of events ([server/activity.rs](../crates/daemon/src/server/activity.rs)) | [node/social.rs](../crates/node/src/node/social.rs), [channel/social.rs](../crates/node/src/channel/social.rs), [node/activity_feed.rs](../crates/node/src/node/activity_feed.rs), and [channel/activity_feed.rs](../crates/node/src/channel/activity_feed.rs) |
| Attachments. The content digest is `airc_proto::attachment_digest` | [node/attachments.rs](../crates/node/src/node/attachments.rs) and [channel/attachments.rs](../crates/node/src/channel/attachments.rs) |
| Sub-channel resolution and subscription interest. Depth and pattern bounds are in `airc_proto::limits` | [subchannel.rs](../crates/node/src/subchannel.rs) and [node/subchannels.rs](../crates/node/src/node/subchannels.rs) |
| Arbiter contracts and leases | [contract.rs](../crates/node/src/contract.rs), [channel/contracts.rs](../crates/node/src/channel/contracts.rs), and [node/leases.rs](../crates/node/src/node/leases.rs) |
| Quorum evidence and participation. The roster ID is `airc_proto::roster_id` | [quorum.rs](../crates/node/src/quorum.rs), [channel/quorum.rs](../crates/node/src/channel/quorum.rs), and [node/quorum.rs](../crates/node/src/node/quorum.rs) |
| Per-replica retention on key-epoch boundaries | [channel/retention.rs](../crates/node/src/channel/retention.rs) |
| Edits, retractions, the channel policy, and moderation notices: effective revisions, retraction authority, and discarding bodies | [node/revisions.rs](../crates/node/src/node/revisions.rs) and [channel/revisions.rs](../crates/node/src/channel/revisions.rs) |
| Replica checkpoint encoding and restoration | [node/checkpoint.rs](../crates/node/src/node/checkpoint.rs) and [channel/checkpoint.rs](../crates/node/src/channel/checkpoint.rs) |
| Journal records (`Stored`) and their replay | [node/stored.rs](../crates/node/src/node/stored.rs) |
| The signing hold after a restore from an older copy ([ADR 0037](adr/0037-resume-signing-after-restoring-state.md)); the daemon's detection through `signing.json` is in [state/signing.rs](../crates/daemon/src/state/signing.rs) | [node/signing_hold.rs](../crates/node/src/node/signing_hold.rs) |
| Errors of local operations | [error.rs](../crates/node/src/error.rs) |
| Owner path resolution, pinned owner histories, and retirement of peer bindings | [owner.rs](../crates/node/src/owner.rs) and [node/contacts.rs](../crates/node/src/node/contacts.rs) |
| Detached evidence exchange: owner histories and cutovers, with shared pacing | [node/owner_exchange.rs](../crates/node/src/node/owner_exchange.rs), [node/cutover_exchange.rs](../crates/node/src/node/cutover_exchange.rs), and [node/exchange.rs](../crates/node/src/node/exchange.rs) |
| Migration policy, votes, certificate checks, and source-history checks | [node/migration.rs](../crates/node/src/node/migration.rs), [node/migration_bootstrap.rs](../crates/node/src/node/migration_bootstrap.rs), and [channel/migration.rs](../crates/node/src/channel/migration.rs) |
| Abandoned migration proposals and the unlock of split votes | [node/migration_unlock.rs](../crates/node/src/node/migration_unlock.rs) |
| Applied cutovers, successor activation, and history-key delivery | [node/succession.rs](../crates/node/src/node/succession.rs) and [node/history_keys.rs](../crates/node/src/node/history_keys.rs) |
| Pending resends after a cutover, attachments included | [node/continuity.rs](../crates/node/src/node/continuity.rs) |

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
- **Connections**: QUIC, one per pair of endpoints in normal operation. A dialer offers ALPN `airc/2` and `airc/1`; on `airc/2` each end first proves possession of its peer authentication key, bound to the connection's TLS exporter. Earlier builds offer only `airc/1`, which carries no proof. [Peer authentication](protocol.md#peer-authentication) The sender of a received datagram is the endpoint key the connection authenticated. TLS prefers `X25519MLKEM768`, and required mode checks the negotiated key exchange group before opening or reading application streams. [Transport keys](crypto.md#transport-keys)
- **Datagrams**: one unidirectional stream each, at most 2 MiB. Delivery is at most once and unordered. A datagram in transit when a connection fails is lost, and the sync exchange repairs it. Sending retries once on a new connection.
- **Relays** (`Relays`): the iroh project's public relays, a custom list of URLs, or none. With `direct` off, all traffic goes through relays.
- **Addresses**: a `PeerAddr` holds an endpoint's ID, relay URLs, and socket addresses. A peer is reachable by an address given to `add_peer`, or by answering on a connection it opened. A daemon that opts into peer sharing serves direct addresses of explicitly added peers through a versioned QUIC request. The caller chooses which suggested addresses to add.
- **Driving a node**: the caller passes received datagrams to `Node::handle`, calls `Node::tick` and `Node::sync` on a timer, and sends `Node::take_outbox`. The daemon owns that loop. It handles one datagram per lock of the shared core and, before each, lets local requests being dispatched and callers waiting for the core go first for up to 20 ms; a request writing its answer does not count. Local connections are accepted by a task of their own.

A relay is an unmodified `iroh-relay` server of the same protocol version. [Running a relay](network-test.md#running-a-relay)

- **Limits** (`Limits`): at most 2 connections per endpoint, and at most 256 with endpoints that connected by themselves and were not given to `add_peer`; further ones are closed. Connections the endpoint opens and connections with added peers are outside the second bound, so unknown endpoints cannot take the places of chosen peers. At most 16 open streams per connection. Each connection is read at a sustained 1 MiB/s after a burst of 8 MiB; when the allowance is used up the reader pauses, the sender's streams stay open, and QUIC flow control slows the sender down. A datagram that takes more than 30 s to arrive is dropped. [ADR 0038](adr/0038-bound-node-wide-ingress-and-verification-work.md) bounds the sum: `recv` hands over at most 16 MiB/s from all connections after a burst of 32 MiB.
- **Ingress** (`iroh/ingress.rs`): each endpoint is a flow with at most one datagram waiting per open connection; a connection reads its next stream only once its datagram is taken. `recv` serves flows by start-time fair queueing over each datagram's bytes and the work the caller reports with `Transport::charge`. Endpoints given to `add_peer` or dialed, and all others, are two classes that share the service equally while both have a flow they may serve; a connection's class is fixed when it opens, so adding an address takes effect at the endpoint's next connection. A flow ends with its last connection and datagram; an unpaid work debt, at most one burst, is kept apart until paid, for at most 4,096 endpoints. An endpoint is charged the time the node took for its datagrams, accepted or refused; one over 500 ms per second after a burst of 4 s is not read until its allowance refills. The daemon and the mailbox charge every datagram.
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
| User actions | [app/actions.rs](../crates/gui/src/app/actions.rs) |
| Queued writes and what their results change | [app/writes.rs](../crates/gui/src/app/writes.rs) |
| Composer submissions: send requests, mentions, staged images | [app/compose.rs](../crates/gui/src/app/compose.rs) |
| Daemon watches and completed queries | [app/events.rs](../crates/gui/src/app/events.rs) |
| Conversation selection and state shared by panels | [app/workspace.rs](../crates/gui/src/app/workspace.rs) |
| Worker threads, watches, and repaint over `airc_api::connection` connections | [daemon.rs](../crates/gui/src/daemon.rs) |
| Timeline paging and row-height index | [timeline.rs](../crates/gui/src/timeline.rs) |
| Day and author grouping, rows kept across a refreshed page | [timeline/chronology.rs](../crates/gui/src/timeline/chronology.rs) |
| Invitation, subscription, forward, grant, and lease dialogs | [dialog.rs](../crates/gui/src/dialog.rs), [dialog/forms.rs](../crates/gui/src/dialog/forms.rs), and [dialog/administration.rs](../crates/gui/src/dialog/administration.rs) |
| Image previews and their least-recently-used texture cache | [previews.rs](../crates/gui/src/previews.rs) |
| Bounded decoding, downsampling, and encoding of images | [imaging.rs](../crates/gui/src/imaging.rs) |
| Sidebar model: filter, sort, sub-channel tree, next conversation | [panels/sidebar.rs](../crates/gui/src/panels/sidebar.rs) |
| A participant from `participant_get`, ordered for the window, and the glance | [participant/model.rs](../crates/gui/src/participant/model.rs) |
| Settings window: navigation, panes, and the rows they share | [settings_window.rs](../crates/gui/src/settings_window.rs), [settings_window/rows.rs](../crates/gui/src/settings_window/rows.rs) |
| Device preference panes of the settings window | [settings_window/device.rs](../crates/gui/src/settings_window/device.rs) |
| Account panes of the settings window, their form, and status expiry | [profile.rs](../crates/gui/src/profile.rs), [profile/form.rs](../crates/gui/src/profile/form.rs) |
| `@mention` matching for the composer and message text | [mention.rs](../crates/gui/src/mention.rs) |
| Search window | [finder.rs](../crates/gui/src/finder.rs) |
| Connection panes of the settings window: attached daemon, service, peers, network settings, setup | [service.rs](../crates/gui/src/service.rs) |
| Installing the bundled command and running the CLI from the settings window | [service/command.rs](../crates/gui/src/service/command.rs) |
| Update check: the question, the daily check, and the notice | [update_check.rs](../crates/gui/src/update_check.rs) |
| A source channel and its successor shown as one conversation | [succession.rs](../crates/gui/src/succession.rs) |
| Edit, retraction, and revision dialogs | [dialog/revisions.rs](../crates/gui/src/dialog/revisions.rs) |

The conversation timeline and thread pane share a message row renderer. One
ordered control list determines the toolbar's geometry, keyboard focus, and
drawing. The reaction and reply footer and forwarded preview each own their
layout and interactions. A row caches its layout and rebuilds only the parts a
change makes stale. [Message row](../crates/gui/src/message.rs) ·
[Row layout cache](../crates/gui/src/message/layout.rs) ·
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
