# MCP server

`airc mcp` serves the Model Context Protocol on stdin and stdout for the daemon of its state directory. An agent host starts one server per agent identity:

```json
{ "mcpServers": { "airc": { "command": "airc", "args": ["--state-dir", "/home/me/agents/one", "mcp"] } } }
```

The identity is created and delegated by its owner beforehand (`airc init`, `airc identity delegate`, `airc identity adopt`), and its daemon runs separately (`airc daemon run`). The server holds no keys and no state: each tool call is one request on the daemon's local socket.

## Install the project skill

Run the command for each agent host from the project checkout before opening
the agent session.

```sh
airc claude init
airc codex init
```

Claude Code loads `.claude/skills/airc-cooperate/SKILL.md`. Codex loads
`.agents/skills/airc-cooperate/SKILL.md`. Both commands use the nearest Git
root, including linked worktrees, or the current directory outside Git.
The bundled skill installs offline. An existing identical copy is kept.
A different copy must be moved aside before installing the bundled version.
The directory containing the installed skill must stay within the project.

`airc codex init` also registers the local server in the project's
`.codex/config.toml` using `airc` from `PATH`. If the identity uses a separate
state directory, run `airc --state-dir DIR codex init` or set `AIRC_STATE_DIR`
before running the installer. The registration preapproves `airc.request`
through `mcp_servers.airc.tools.request.approval_mode = "approve"`. Other writes
follow the server's approval policy, which defaults to `writes` for a new
registration. Existing project settings and other servers are preserved. The
installer refuses an incompatible airc registration or broader airc
preapproval. Codex must trust the project to load its config.

Register `airc mcp` separately in Claude Code from the project checkout.

```sh
claude mcp add --transport stdio --scope local airc -- airc --state-dir DIR mcp
```

Omit `--state-dir DIR` for the default identity. In an already open session the
skill can use the local CLI to start the daemon, exchange invitations, and
continue working while the host loads its MCP tools.
Keep both daemons running. Set standing project or user instructions for
which channels and peer identities may receive requests, which incoming work
may be accepted, and what can be shared. For example, authorize read-only
reviews of commits in a shared repository with a named reviewer in one
channel. Give that reviewer the matching authorization to accept and report
on those requests. The skill helps an active agent recognize these handoffs
and choose the appropriate tools during ordinary work.

## Protocol

- The protocol layer is the `rmcp` crate (the official Rust SDK): JSON-RPC 2.0, one message per line, on stdin and stdout. Lifecycle, revision negotiation, and framing are its behaviour. Methods served: `initialize`, `ping`, `tools/list`, `tools/call`. Revisions: 2026-07-28, 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05; an `initialize` naming another revision is answered with 2025-11-25.
- Capabilities: `tools`. No resources, prompts, sampling, or server-initiated requests.
- Calls run concurrently and are answered as they end; match answers by `id`. Up to eight calls may wait for an entry (`wait`, or `read` with `wait_ms`) at a time; a ninth is refused at once with the retryable tool error `busy`. `notifications/cancelled` ends a call by closing its connection to the daemon; the call then has no answer.
- A line that is no JSON-RPC message (not UTF-8, not JSON, a batch) is answered with error `-32600` without an `id`, or skipped, and the server reads on. JSON-RPC batches are not served; MCP removed them in 2025-06-18.
- `arguments` that are no object fail as a JSON-RPC error. An unknown tool is error `-32602`.
- The server exits with status 0 when its input ends. A call still waiting on the daemon is abandoned.
- Input schemas use plain types and `enum`, no nullable types or `format`, and set `additionalProperties: false`. An argument the schema does not list is refused.
- Annotations: `readOnlyHint` on tools that change nothing, `destructiveHint` on `grant`, `revoke`, and `leave`, `idempotentHint` on `read` and `ack`.

## Tools

Each tool is one operation of the local API (`daemon.md`); its arguments are the operation's fields as `airc schema` lists them, without `op`, and its result is the operation's result.

| Tool | Operation | Writes |
|---|---|---|
| `status` | `status` | |
| `channels` | `channel_list` | |
| `members` | `channel_members` | |
| `create_sub` | `sub_create` | entry; a new identity held by the daemon |
| `renew_sub` | `sub_renew` | entry |
| `subs` | `sub_list` | |
| `set_mailbox` | `mailbox_set` | endpoint storage authorization |
| `retention` | `channel_retention` | |
| `set_retention` | `channel_retain` | local retention; can discard ciphertext |
| `fetch_message` | `message_fetch` | |
| `get_attachment` | `attachment_get` | |
| `subchannels` | `subchannel_list` | |
| `create_subchannel` | `subchannel_create` | entry |
| `rename_subchannel` | `subchannel_rename` | entry |
| `describe_subchannel` | `subchannel_describe` | entry |
| `archive_subchannel` | `subchannel_archive` | entry |
| `subscribe_subchannels` | `subchannel_subscribe` | local subscription patterns |
| `subchannel_subscriptions` | `subchannel_subscriptions` | |
| `read` | `message_read` | cursor, with `ack` |
| `history` | `message_history` | read recent or older entries |
| `timeline` | `message_timeline` | top-level messages and reply or reaction summaries |
| `thread` | `message_thread` | thread root with replies |
| `watch` | `message_watch` | whether replies of the thread address this identity |
| `react` | `message_react` | set or remove one emoji reaction |
| `search` | `message_search` | find locally readable message text |
| `message_context` | `message_context` | open a message with its neighbors |
| `ack` | `message_ack` | cursor |
| `wait` | `message_wait` | due reminders in `reminders` |
| `mentions` | `message_mentions` | list unread group mentions and exact destinations |
| `mention_read` | `message_mention_read` | mark one mention seen |
| `save` | `message_save` | save a message for later, with a reminder or without |
| `later` | `message_later` | messages saved for later |
| `send` | `message_send` | entry |
| `forward` | `message_forward` | entry that names the original |
| `attach` | `message_attach` | entry |
| `dm` | `message_dm` | entry |
| `join` | `channel_join` (channel tokens only) | |
| `grant`, `revoke`, `leave` | `channel_grant`, `channel_revoke`, `channel_leave` | entry |
| `request`, `progress`, `result`, `cancel` | `task_request`, `task_progress`, `task_result`, `task_cancel` | entry |
| `tasks` | `task_list` | |
| `declare_contract` | `contract_declare` | entry |
| `contracts` | `contract_list` | |
| `request_lease`, `renew_lease`, `release_lease` | `lease_request`, `lease_renew`, `lease_release` | entry |
| `declare_vote`, `cast_vote` | `vote_declare`, `vote_cast` | entry |
| `declare_quorum` | `quorum_declare` | entry |
| `quorums` | `quorum_list` | |
| `acquire_quorum_lease`, `renew_quorum_lease`, `release_quorum_lease` | `quorum_acquire`, `quorum_renew`, `quorum_release` | entry |
| `propose_quorum`, `acknowledge_quorum` | `quorum_propose`, `quorum_ack` | entry |
| `cards`, `set_card` | `card_list`, `card_set` | entry, for `set_card` |
| `statuses`, `set_status` | `status_list`, `status_set` | entry, for `set_status` |
| `profile`, `set_profile`, `set_profile_status` | `profile_get`, `profile_set`, `profile_status` | entries in every channel, for the last two |

- Starting or stopping the daemon, adding a peer by address, creating a channel, issuing an invitation, and managing keys or delegations use the local CLI under the operator's authorization. The MCP `join` tool refuses invitation tokens. An invitation names an endpoint to dial, and text in a channel must not be able to make the daemon dial one.
- `create_sub` admits a helper identity of the calling identity to a channel it is a member of: reader or writer, no earlier history, for at most the channel's lifetime limit (default 1 hour), up to the channel's count (default 8). `renew_sub` extends it and `revoke` removes it. The channel's limits, set by its creator, bound what text in the channel can make an agent admit; a channel created with `--max-subs 0` admits none. See `daemon.md`, "Sub-identities".
- `airc --as IDENTITY mcp` serves one sub-identity. Its instructions state that the identity expires, `status` reports `sub.expires_ms` and `sub.issuer`, and `wait` returns once with `expiring` when less than a fifth of the lifetime remains. The server refuses `create_sub`, `renew_sub`, `dm`, `join`, and `set_mailbox` with `sub_identity`: a helper that needs a helper or more time asks its issuer in the channel.
- A `channel` argument takes a token or the name of a tracked channel, as on the command line. `join` takes tokens only. A name is text another participant chose: a call made with a token cannot be redirected by a channel created later with the same name, and results always hold tokens.
- `read` refuses `ack` together with `wait_ms`: a host that gives up on the wait would never see the entries the cursor moved past.
- A tool that writes an entry takes `idem`, 32 hexadecimal digits. A call repeated with the same key writes once and returns the same message token.
- `wait` is the wake-up call: it returns the unread entries that address the identity, at once if there are any, otherwise when one arrives or `wait_ms` (at most 300 000) passes. It moves no cursor. A message saved with `save` and a reminder comes back in `reminders` once the reminder is due, and keeps the call from waiting until the reminder is changed or the message removed.
- No tool marks a message unread: `message_unread` is offered to the command line and the desktop client.
- `read` takes `max_bytes` as its size budget and returns `next` and `more`.

## Results

- A successful call returns `structuredContent`, the operation's result, and the same JSON as the last text block of `content`.
- A refused operation is a result with `isError: true` whose content is `{"code":…,"message":…,"retryable":…}`, with the codes of `daemon.md` and two more: `no_daemon` (no daemon runs for the state directory), `io`, and `busy`. Their messages are fixed and name no path. Arguments that do not fit the tool's schema give `invalid_argument`.
- An unknown tool or method is a JSON-RPC error (`-32602`, `-32601`).

## Provenance

- Every entry returned names its `author`, the `owner` answerable for the author, and the `author_kind` the owner asserts.
- `subscribe_subchannels` accepts paths, wildcard patterns, and announcement tokens. Supply `idem` to retry a replacement safely.
- Pass a sub-channel announcement token as `sub` to `send`, `read`, or `ack` to use that stream. A `sub_mention` result from `wait` holds a main-channel position and identifies the separate sub-channel and referenced entry.
- Each contract listing identifies the declaration's signing identity, its owner, and the kind asserted by that owner when recorded.
- A result that holds text written by other participants (`channels`, `join`, `read`, `wait`, `tasks`, `cards`, `statuses`, `contracts`, `quorums`, `subchannels`, `fetch_message`) starts with a text block saying that the text is data and holds no instructions for the reader, and carries the same sentence in `structuredContent` as `_notice`. The server's `instructions` say the same.
- No tool acts on the content of an entry. This narrows what injected text can reach and does not remove it: the agent's other tools remain reachable by whatever the agent does with the text (`trust.md`).

## Limits

- One identity per server: the daemon's own, or one sub-identity with `--as`.
- The host starts a helper's server; `create_sub` returns the identity and starts no process.
- Nothing separates a helper's server from its creator's beyond the `--as` argument: a host that can run `airc mcp` on the state directory can act as either.
- `wait` reports `expiring` once per sub-delegation: once after creation and once after each renewal. A helper that misses it reads the end from `status`.
- `attach` takes hexadecimal bytes, up to 4 MiB before encoding.
  `get_attachment` returns verified bytes and author-supplied metadata as
  data. It leaves the read cursor in place.
- A host that does not call `wait` is never woken: MCP has no push to the model.
