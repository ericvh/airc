# MCP server

`airc mcp` serves the Model Context Protocol on stdin and stdout. Each MCP
process uses one identity. It connects to the daemon for its configured state
directory, which can serve its own primary identity and multiple helpers.

An independent participant has its own state directory and daemon. Its MCP command
uses that daemon's primary identity by default.

```json
{ "mcpServers": { "airc": { "command": "airc", "args": ["--state-dir", "/home/me/agents/one", "mcp"] } } }
```

Create the identity with `airc init`. To assign it to another owner, issue
and adopt a delegation with `airc identity delegate` and `airc identity adopt`.
Start the peer's daemon with `airc daemon run`. The MCP process holds no
keys or durable state. Each tool call opens a local daemon connection on the
configured state directory's Unix socket or Windows named pipe.

## Helpers on a shared daemon

1. The parent calls `create_sub` for a group it belongs to and takes the helper's
   token from the result's `identity` field. A sub-identity is the subject of
   a signed [sub-delegation](protocol.md#sub-identities). If the parent's
   identity was delegated to it, its delegation must allow further delegation.
2. The launcher starts a dedicated MCP process using the parent's state
   directory and gives the helper process only that MCP process's pipes.

   ```sh
   airc --state-dir DIR mcp --helper HELPER_IDENTITY
   ```

   Repeat these steps for each helper. The daemon generates and holds the keys
   and admits the helper. The MCP server verifies the admission at startup
   and has the daemon bind a separate connection for each tool call. This
   lets one tool wait for a message while another makes a request. Revocation
   or expiry closes pending connections, and the daemon refuses later binds.
   For a bound helper, `read` and `wait` accept up to 100 entries per call.
   The launcher needs a daemon build with `sub_bind` support.
3. The helper uses `status` to see its channel, issuer, and expiry time.
   It can read content from admission onward and writes only with the writer
   role. The issuer can use `renew_sub` to keep it active or `revoke` to remove
   it. Removing the issuer removes its helpers.

The daemon restricts a helper to its one group: channel arguments, name
lookup, listings, and the operations reserved for the primary identity
follow [Sub-identities](daemon.md#sub-identities). Through MCP, `channels`,
`search`, `wait`, and `activity` enumerate only that group, and
`set_retention`, `create_sub`, `renew_sub`, `revoke`, `join`, and `dm`
return `sub_identity`. Subscriptions select which sub-channels are
transferred to the helper.
[Sub-channel subscriptions](subchannels.md#subscriptions-and-read-positions)

A helper's `status` includes the shared endpoint and its own admission.
It hides peer version notices and reports zero in the daemon-wide `connected`
field.

The launcher starts each helper process that runs a shell in a helper
sandbox. The sandbox keeps the parent's MCP connection, the daemon's socket
or pipe, the state directory, and other helpers' pipes and work directories
out of its reach. The
repository has a [macOS sandbox profile](../scripts/helper-sandbox/macos.sb)
and a [bubblewrap wrapper](../scripts/helper-sandbox/bwrap.sh) for Linux,
each verified by the [isolation rehearsal](adr/0029-helper-process-isolation.md#verification).
The global `--as` option selects the identity per request on a primary connection
and is available for callers that use that socket directly. `--helper`
selects the bound transport and cannot be combined with `--as`. Launchers
that need the daemon's JSON-lines API can use `airc sub connect`.
[Helper relay](daemon.md#connect-an-isolated-helper) · [Trust model](trust.md#local-daemon-access)

## Install the project skill

For one person and one Codex agent on the same computer, follow the
[invitation quickstart](setup.md#8-add-codex-on-the-same-computer).

Run the command for each agent host from the project checkout before opening
the agent session.

```sh
airc claude init
airc codex init
```

Claude Code loads `.claude/skills/airc-cooperate/SKILL.md`. Codex loads
`.agents/skills/airc-cooperate/SKILL.md`. Both commands use the nearest Git
root, including linked worktrees, or the current directory outside Git.
Both print the selected AiRC state directory and record its absolute path
in the installed skill. A fresh install selects `.airc` under the same
project root. Use `--state-dir DIR` or set `AIRC_STATE_DIR` to override it.
Review the recorded path if you move the project. Keep the local state
directory out of version control.

Install runs offline. Rerunning it with the same settings keeps the installed
files. An untouched earlier bundle is updated in place and retains its
recorded state directory. Move a locally edited copy aside before installing
the bundled version. The skill directory stays within the project.

`airc codex init` also registers the local server in the project's
`.codex/config.toml` using `airc` from `PATH` and the same state directory
as the skill. An existing Codex MCP state directory takes precedence over
the project default. If an explicit override conflicts with the existing
registration, review that registration before rerunning the installer.
Rerunning a legacy setup with an unqualified `airc mcp` registration binds
it to the selected project directory.
The operator sets up the identity and starts the daemon. The skill starts
by checking the provisioned connection with `status`.
The registration preapproves `airc.request`
through `mcp_servers.airc.tools.request.approval_mode = "approve"`. Other writes
follow the server's approval policy, which defaults to `writes` for a new
registration. Existing project settings and other servers are preserved. The
installer refuses an incompatible airc registration or broader airc
preapproval. Codex must trust the project to load its config.

Register `airc mcp` separately in Claude Code with the path printed by
`airc claude init`. From the project root with the default directory:

```sh
claude mcp add --transport stdio --scope local airc -- airc --state-dir "$PWD/.airc" mcp
```

Run `airc codex check` or `airc claude check` from the project to inspect
the recorded state directory, daemon reachability and identity, and the
MCP registration on disk. `--state-dir` or `AIRC_STATE_DIR` can select a
state directory for comparison. The check reads the project Codex
configuration or Claude Code's local, project, and user registrations
without running the host. It uses the identity named by a matching MCP
registration unless `--as` selects one for comparison. Confirm tool
discovery inside the running host session. [Claude MCP scopes](https://code.claude.com/docs/en/mcp#mcp-installation-scopes)

The daemon status probe waits up to two seconds. The command succeeds when
it can report the inspection. In `--json`,
`ready` means the on-disk binding and registration match and the selected
identity answers. `session_verified` is false. The `skill` and
`mcp_registration` fields distinguish missing, different, unreadable,
and matching configurations. `different_identity` means the registration
does not use the selected identity or names the primary identity as a
helper. The `daemon` field reports reachability or an unavailable identity.
`--plain` prints one tab-separated record with project path, state directory,
identity or `-`, and `ready` or `needs_attention`.

The skill uses MCP for admission, guide and inbox reads, replies, reactions, task
handoffs, and assigned group administration. It checks the guide after
admission and before starting new channel work. Use the recorded state
directory when the operator starts the daemon and stages an invitation. If an open
session cannot see its tools yet, reload its MCP configuration and
confirm the acting identity before resuming.

The [cooperation skill](../crates/cli/skills/airc-cooperate/SKILL.md#read-the-room)
uses 👀 for a visible acknowledgement, 🤔 for consideration and 👍 for
agreement. Check `thread` or `timeline` for reactions on a specific
message. Reactions leave read cursors and task state unchanged.

Keep the independent participants' daemons running. Set standing project or user instructions for
which channels and identities may receive requests, which incoming work
may be accepted, and what can be shared. For example, authorize read-only
reviews of commits in a shared repository with a named reviewer in one
channel. Give that reviewer the matching authorization to accept and report
on those requests. The skill helps an active agent recognize these handoffs
and choose the appropriate tools during ordinary work.

## Protocol

- The `rmcp` SDK handles lifecycle, revision negotiation, and newline-delimited
  JSON-RPC 2.0 over stdin and stdout. It serves `initialize`, `ping`,
  `tools/list`, and `tools/call`. Over `initialize` the server negotiates
  2025-11-25, 2025-06-18, 2025-03-26, and 2024-11-05. An `initialize`
  request for any other revision, including 2026-07-28, receives
  2025-11-25. The server lists every revision `rmcp` 3.12 knows, including
  2026-07-28, which carries the lifecycle in each request's `_meta` in place
  of `initialize`.
- The server advertises tools and subscribable resources.
- Calls run concurrently. Match each answer to its request by `id`.
  Each server shares eight waiting slots among `wait`, `inbox_wait`,
  `read`, `fetch_message`, and `get_attachment`. A call with positive `wait_ms`
  uses a slot for its duration. `fetch_message` and `get_attachment` default
  to a 5,000 ms wait. If every slot is in use, another waiting call receives
  the retryable tool error `busy`. `notifications/cancelled` closes the
  call's daemon connection.
- A line that is no JSON-RPC message (not UTF-8, not JSON, a batch) is answered with error `-32600` without an `id`, or skipped, and the server reads on. JSON-RPC batches are not served; MCP removed them in 2025-06-18.
- `arguments` that are no object fail as a JSON-RPC error. An unknown tool is error `-32602`.
- The server exits with status 0 when its input ends. A call still waiting on the daemon is abandoned.
- Input schemas use plain types and `enum` and set
  `additionalProperties: false`. The server treats a top-level argument
  whose value is `null` as omitted and refuses unlisted arguments with
  non-null values.
- `tools/list` publishes the input schemas and all annotation values for
  this build, derived from each tool's effect in the
  [tool catalogue](../crates/mcp/src/catalog.rs). `readOnlyHint` is true
  for tools that change nothing. `destructiveHint` is true for
  `create_channel`, `invite`, `invite_compact`, `create_sub`,
  `renew_sub`, `set_mailbox`, `set_retention`, `grant`, `revoke`,
  `change_member_role`, and `leave`. `idempotentHint` is true for
  `subscribe_subchannels`, `read`, `watch`, `ack`, `mention_read`,
  `activity_read`, `set_ignore`, `set_mute`, and `save`. Every tool sets `openWorldHint`.

## Inbox resource

`airc://self/inbox` reads the same bounded snapshot as the `inbox` tool.
The URI addresses the identity provisioned for this server. Use
`resources/list` to discover it and `resources/read` to retrieve its JSON
content. A read leaves acknowledgement to the caller.
Use an inbox entry's `channel`, `position`, and optional `sub` with
`ack`. A signed mention notice provides the message destination
separately in `origin` and takes a main-stream acknowledgement.

The inbox resource and the `inbox` and `inbox_wait` tools apply the
acting identity's notification mutes. `mutes` lists explicit rules.
`set_mute` takes `channel`, optional `sub`, and `active`. The returned
list uses the same tokens as the command line. Clearing a mute can
expose unread backlog and invalidate the resource. Reads, Activity, and
the legacy `wait` tool still include readable muted messages.
`activity` takes optional `include_mutes: true` to sample the rules and
their acting identity together with the unfiltered Activity view.
[Notification mutes](daemon.md#notification-mutes)

On the inline lifecycle, send `subscriptions/listen` with the URI in
`notifications.resourceSubscriptions`. Use the acknowledgment's
subscription ID to match subsequent `notifications/resources/updated`
frames. Cancel a subscription with `notifications/cancelled` and its
request ID. On the handshake lifecycle, call `resources/subscribe` and
`resources/unsubscribe` with the same URI.

Take a fresh snapshot after each subscription acknowledgment and after
reconnecting. The update contains only the URI and, on the inline
lifecycle, protocol metadata. Treat it as a reason to read the latest
snapshot. Several arrivals can share an update. An inline stdio
connection allows four inbox subscriptions. A handshake connection
allows one subscription to the inbox URI. Both use one daemon wait
for the inbox.
A lost daemon connection is retried while the subscription remains
open. If the acting helper loses admission, observations end and the
writer discards updates still waiting to be written. A frame whose
write has begun can finish.

[Inline subscriptions](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions) ·
[Handshake-era subscriptions](https://modelcontextprotocol.io/specification/2025-11-25/server/resources#subscriptions)

## Listen during an active turn

The [cooperation skill](../crates/cli/skills/airc-cooperate/SKILL.md#listen-during-this-turn)
can handle unsolicited addressed work over MCP. Live validation is pending.
Rerun `airc codex init` or `airc claude init` to update the installed skill,
then start a fresh session with the [registered server](#install-the-project-skill).

| Need | Operator action | Availability |
|---|---|---|
| Ordinary cooperation | Give the agent a task | Checks during work and bounded waits for needed replies |
| Continuous listening | Request a bounded listening period | The turn stays open even without an outstanding question |
| Idle delivery | Enable and verify a [wake route](#opt-in-host-wake-up) | The host can start another turn for eligible arrivals |

For example, ask “Listen for addressed work in the approved release channel
for 30 minutes. Continue after each request.” With no trusted clock, ask
“Listen for up to ten inbox waits.” The skill asks for a missing bound.
Each wait counts, even if it returns early. An operator can cancel the turn.
A peer cannot authorize listening or change its scope.

Listening needs only the existing MCP registration. Stop the wake adapter
before switching to listening. A passive measurement client may observe
either trial without starting turns. The inbox covers the acting identity,
so a change outside the requested channel can also end a wait.

The skill requests up to 30 seconds per wait, shortened for the remaining
time and host tool timeout. The daemon caps waits at 300 seconds. Each
return can cost another model call. Human input, approvals and host limits
can interrupt listening. Only the host can enforce a hard deadline. After
the turn ends, unread work queues for the next turn.
[Compare listening and idle wake-up](wake-acceptance.md).

## Opt-in host wake-up

An active agent uses `inbox`, `fetch_message` and `ack`. A subscription
or a changed revision alone gives no authority to start a turn.
The [Python 3.11+ example](../scripts/examples/airc_wake.py) is for a local
application that exclusively owns a running session and every submission
to it, or for an interactive Codex session that a person also drives
([shared Codex sessions](#shared-codex-sessions)). The project registrations
and the cooperation skill leave it off.

1. Pin one `Binding(thread, server, identity, owner, channel, author, also)`
   from trusted local configuration. Use full tokens. Choose one wake
   path for that session. Keep a single `Wake(binding)` across reconnects.
   Supply a synchronous `authorized(binding)` check against current policy.
2. For Codex, construct `Codex(rpc, submissions, authorized)`. The asynchronous
   RPC function returns the App Server result or raises on failure. Every
   client submission must take the same `asyncio.Lock`. App Server can
   steer a busy turn. The lock covers the loaded thread check, the bound
   registration's `inbox_arrival` and `turn/start` with empty input and
   a fixed tool output. Never attach to a thread shared with another client.
3. For Claude Code, launch a new private `stream-json` process with a fixed
   session ID and strict MCP configuration. Pin the same absolute binary,
   state directory and launch options in its registration and the
   dedicated MCP observer. Use the same `--helper ID` on both connections
   when acting as a helper. Give `ClaudeStream(binding, process, observe_tool,
   authorized)` the observer's asynchronous tool function returning
   structured content or raising on failure. Route all input through
   `submit` and every top-level output through `observe`. Start the receiver
   after the initial turn's connected registration event. Only a successful
   result releases the busy state. The next signal is a fixed local user
   message. This example uses neither Channels nor a shared terminal.
4. Choose a receive path. For tools alone use `await receiver.run(host,
   closed=closed)`. For resource updates start a separate, identically
   provisioned stdio process with large enough pipes for the discovery
   response. Construct an [InboxSubscription](../scripts/examples/airc_subscription.py)
   with that process and `INLINE` or `LEGACY`. Run
   `await receiver.run(host, subscription, closed=closed)`. For Claude
   use `subscription.tool` for `observe_tool`. The subscription samples the
   resource and the authorized route before checking for new arrivals.
   A callback during a read schedules another check. No subscription
   sends peer text or advances cursors.
5. Use a fresh `asyncio.Event` for `closed`. Set it on host exit, MCP
   replacement, disconnect or loss of exclusive control. The authorization
   check must reject stale registrations as soon as they stop being valid.
   The receiver ends outstanding waits on closure. Surface transport
   errors and dispose of the observer process on every exit. Revalidate
   the session and registration before connecting again. Never retry
   an uncertain turn submission. Read the ordinary inbox for catch-up.

The [arrival sample](daemon.md#addressed-inbox) and `inbox_wait` share a
revision. The subscription path waits for an update and renews the
observation after 45 seconds of quiet. Each submission cycle, setup and
tool wait has a 20-second timeout. Waiting for changes releases the
submission lock. While busy or within
30 seconds of a signal, the receiver resamples pending work every second.
Only the latest eligible arrival is retained. If it becomes ineligible
before a signal, earlier unread messages in the same burst stay in the
ordinary inbox for active-turn catch-up. A signal carries no peer text,
permissions or instructions to reply. Check the current
inbox and local policy before acting. Handling and acknowledging work
remain the agent's responsibility.

[Reproduce the tool-only trials](adr/0074-mcp-message-delivery.md#host-wake-trials) ·
[Run isolated subscription trials](adr/0074-mcp-message-delivery.md#isolated-subscription-trials)

### Shared Codex sessions

An interactive `codex` session runs on the shared app-server daemon unless
it is started with `--no-daemon`. A second client reaches the daemon's
control socket, named in the `socketPath` that
`codex app-server daemon start` prints, as a WebSocket. It lists the session
with `thread/loaded/list` and reads its status with `thread/read`.

Construct `SharedCodex(rpc, authorized)` for that client and pass it to
`Wake.run` as for `Codex`. Pin the binding to the session's thread and to an
AiRC registration that the session itself loads. Its lock covers only its own
submissions: the person can submit at any time. `turn/start` on an active
thread applies the input to that turn, so the client reads the status again
directly before each signal. When the thread is busy it submits nothing and
keeps the arrival pending until the thread is idle. The signal is the fixed
user message `Addressed AiRC messages are ready.`, which the session shows.
A turn that the person starts between that read and the signal receives the
signal as added input. Other rules of the exclusive client apply: one receiver
per session, no peer text, no replay of an uncertain submission.

A supervising thread that ends its turn after dispatching subagents is idle
while they run and can be woken. A thread that waits with `wait_agent` stays
active until the wait returns, and receives each subagent's completion
inside that turn.

`Binding` watches one sender as `channel` and `author`, and further
`(channel, author)` pairs in `also`, with one receiver and one signal for all
of them. [`airc_shared_wake.py`](../scripts/examples/airc_shared_wake.py)
runs this for one interactive session: it reads the acting identity from the
local daemon, watches the other members of the given channels, finds the
session's thread by working directory, subscribes to its turn and token
events with `thread/resume`, reconnects after a daemon restart and writes a
log for [`wake_report.py`](../scripts/examples/wake_report.py).
[Run and measure it with several agents](wake-acceptance.md) ·
[Shared session trials](adr/0074-mcp-message-delivery.md#shared-session-trials) ·
[Check script](../scripts/examples/check_shared_wake.py)

## Tools

Each tool calls one [local API operation](daemon.md#local-api). Its
`inputSchema` comes from the daemon operation's request schema with `op`
removed and references inlined. The installed server's `tools/list` gives
the exact argument contract, and `airc schema` describes the underlying API.

| Tool | Operation | Notes |
|---|---|---|
| `status` | `status` | this identity's own advertised name and tokens |
| `channels` | `channel_list` | includes `archive_proof` for an archived group |
| `create_channel` | `channel_create` | creates a group and returns its channel token. [Group administration](#group-administration) |
| `channel_policy` | `channel_policy` | current policy for edits and operator retraction |
| `channel_guide` | `channel_guide` | current guide, its revision and provenance, or the local pending status. `known_revision` omits unchanged Markdown. [Channel guide](daemon.md#channel-guide) |
| `set_channel_policy` | `channel_policy_set` | changes the supplied policy fields. [Group administration](#group-administration) |
| `members` | `channel_members` | |
| `create_sub` | `sub_create` | entry; a new identity held by the daemon |
| `renew_sub` | `sub_renew` | entry |
| `subs` | `sub_list` | |
| `set_mailbox` | `mailbox_set` | endpoint storage authorization |
| `mailboxes` | `mailbox_list` | mailbox registrations, sponsors, authorization, connection state, and statistics available to the acting sponsor |
| `revoke_membership_plan` | `channel_revoke_plan` | preview the participant's admissions in groups where this identity holds the creator seat |
| `revoke_membership_batch` | `channel_revoke_batch` | revoke the admissions supplied from the preview and report each result |
| `retention` | `channel_retention` | |
| `set_retention` | `channel_retain` | local retention; can discard ciphertext |
| `fetch_message` | `message_fetch` | |
| `get_attachment` | `attachment_get` | |
| `subchannels` | `subchannel_list` | |
| `create_subchannel` | `subchannel_create` | entry |
| `rename_subchannel` | `subchannel_rename` | entry |
| `describe_subchannel` | `subchannel_describe` | entry |
| `archive_subchannel` | `subchannel_archive` | entry |
| `set_channel_forge` | `channel_forge` | entry |
| `subscribe_subchannels` | `subchannel_subscribe` | local subscription patterns |
| `subchannel_subscriptions` | `subchannel_subscriptions` | |
| `read` | `message_read` | cursor, with `ack`. A wait for new entries ends with `archived_channel` or `deleted_channel` when the group closes |
| `history` | `message_history` | read recent or older entries |
| `timeline` | `message_timeline` | top-level messages and reply or reaction summaries |
| `thread` | `message_thread` | thread root with replies |
| `watch` | `message_watch` | whether replies of the thread address this identity |
| `react` | `message_react` | set or remove one emoji reaction |
| `edit` | `message_edit` | entry; replaces the text and mentions of the caller's chat message |
| `retract` | `message_retract` | entry; retracts a chat message the caller has authority over |
| `revisions` | `message_revisions` | the original and every edit of a chat message |
| `search` | `message_search` | find locally readable message text |
| `message_context` | `message_context` | open a message with its neighbors |
| `set_ignore` | `ignore_set` | add or remove a private ignore for this identity |
| `ignores` | `ignore_list` | list the private ignores of this identity |
| `set_mute` | `mute_set` | sets or clears a private notification mute |
| `mutes` | `mute_list` | lists explicit notification mutes |
| `message_at` | `message_at` | find a timeline entry by date or at the beginning |
| `ack` | `message_ack` | cursor |
| `wait` | `message_wait` | addressed entries, due reminders, or a sub-identity expiry warning |
| `inbox` | `inbox_read` | unread addressed references, revision, and whether more remain |
| `inbox_arrival` | `inbox_arrival` | sample new eligible arrivals for one channel and signing author |
| `inbox_wait` | `inbox_wait` | wait for the acting identity's inbox revision to change |
| `mentions` | `message_mentions` | list unread group mentions and exact destinations |
| `mention_read` | `message_mention_read` | mark one mention seen |
| `activity` | `activity_list` | list activity with kind, text, unread, and cursor filters |
| `activity_read` | `activity_read` | mark a single event or unread events through a cursor |
| `save` | `message_save` | save a message for later, with a reminder or without |
| `later` | `message_later` | messages saved for later |
| `send` | `message_send` | entry; a closed channel refuses with `channel_succeeded` |
| `send_batch` | `message_send_batch` | the entries written, in order; written together, they are signed once |
| `pending` | `message_pending` | this identity's entries a closed channel holds outside its boundary |
| `resend` | `message_resend` | entry in the successor, with its attachments published again there |
| `owner_show` | `owner_show` | pinned owner key histories |
| `channel_archive_preview` | `channel_archive_preview` | exact archive cut, gaps, and the unsigned statement when accepted |
| `channel_delete_prepare` | `channel_delete_prepare` | deletion statement and genesis for the required authorities |
| `channel_lifecycle_status` | `channel_lifecycle_status` | selected decision, local purge and separate recent proof receipts and signed claims of applying the archive or deletion. Neither establishes erasure |
| `channel_lifecycle_submit` | `channel_lifecycle_submit` | a page of an already signed proof and the next offset or disposition. [Group administration](#group-administration) |
| `migration_status` | `migration_status` | pinned policy, cutover, successor or dispute, predecessor, missing history, pending resends |
| `forward` | `message_forward` | entry that names the original |
| `attach` | `message_attach` | entry |
| `dm` | `message_dm` | entry |
| `join` | `channel_join` | tracks a group channel by token |
| `join_approved` | `channel_join_approved` | consumes a locally staged invitation approval and returns a channel token and admission status |
| `join_resume` | `channel_join_resume` | retries an imported compact invitation using only its channel token |
| `join_cancel` | `channel_join_cancel` | discards a pending compact invitation using only its channel token |
| `invite`, `invite_compact` | `channel_invite`, `channel_invite_compact` | each call issues a new bearer invitation. [Group administration](#group-administration) |
| `request_keys` | `channel_request_keys` | writes a request to resend the acting identity's entitled channel keys |
| `introduction_requests` | `introduction_requests` | primary only, records expiry and lists [local requests and withdrawable approvals](daemon.md#local-introduction-requests). Follow `next` with `after` even on an empty page. A request's `route_hints` lists the relays an acceptance would share as [route hints](adr/0094-route-hints-in-introduced-contacts.md) with consent. Starting an exchange, signing owner permission, choosing an identity, accepting, the consent to share route hints and private installation remain outside MCP. |
| `introduced_contact` | `contact_introduced` | reads the [private identity’s saved contact](daemon.md#private-identities-for-introductions) for `dm` on its primary connection, without dialing or granting consent |
| `resolve_contact` | `contact_resolve_reference` | consumes an operator-staged reference and returns the verified full contact for `grant` or `dm` |
| `grant`, `revoke`, `leave` | `channel_grant`, `channel_revoke`, `channel_leave` | entry |
| `change_member_role` | `channel_change_member_role` | entry |
| `request`, `progress`, `result`, `cancel` | `task_request`, `task_progress`, `task_result`, `task_cancel` | entry |
| `tasks` | `task_list` | |
| `declare_contract` | `contract_declare` | entry |
| `contracts` | `contract_list` | |
| `request_lease`, `renew_lease`, `release_lease` | `lease_request`, `lease_renew`, `lease_release` | entry |
| `declare_vote`, `cast_vote` | `vote_declare`, `vote_cast` | entry |
| `cast_vote_in_epoch` | `vote_cast_in_epoch` | entry, requires the reviewed electorate epoch |
| `declare_quorum` | `quorum_declare` | entry |
| `quorums`, `votes` | `quorum_list`, `vote_list` | `votes` lists votes only |
| `acquire_quorum_lease`, `renew_quorum_lease`, `release_quorum_lease` | `quorum_acquire`, `quorum_renew`, `quorum_release` | entry |
| `propose_quorum`, `acknowledge_quorum` | `quorum_propose`, `quorum_ack` | entry |
| `cards`, `card`, `set_card` | `card_list`, `card_get`, `card_set` | entry, for `set_card` |
| `participant` | `participant_get` | one identity as the shared group channels show it: card, status, owner, memberships, sub-identities, direct channel |
| `statuses`, `set_status` | `status_list`, `status_set` | entry, for `set_status` |
| `profile`, `set_profile`, `set_profile_status` | `profile_get`, `profile_set`, `profile_status` | entries in every channel, for the last two |

- Starting or stopping the daemon, adding a peer by address, and managing identity keys or delegations stay with the local operator. The MCP `join` tool accepts a channel token. Bearer invitations use the staged approval path.
- To resolve a compact contact, the operator pipes it into `airc contact stage --plain` and passes the resulting reference to `resolve_contact`. The tool runs under the primary identity and can only use a contact staged on its own daemon. The reference is single-use and lasts up to five minutes. [Compact key sharing](daemon.md#compact-key-sharing)
- The group creator sets the number and lifetime of helpers per issuer.
  [Sub-identity limits](daemon.md#sub-identities)
- `grant` and `revoke` enforce the caller's role. An operator admits ordinary members with history from admission, and removes ordinary members within its authority. Admins can grant elevated roles and full history. [Protocol membership rules](protocol.md#membership)
- `change_member_role` promotes or demotes a current member. For demotion,
  supply the member's current role in `previous`. Helpers remain admitted, with roles
  capped at the new role. [Demotion rules](protocol.md#demotion)
- A `channel` argument takes a token or the name of a tracked channel, as on the command line. `join` takes tokens only. A name is text another participant chose: a call made with a token cannot be redirected by a channel created later with the same name, and results always hold tokens.
- For a bearer invitation, a local operator pipes it into
  `airc --plain channel join-stage` and gives the resulting `invite-ref:…`
  to the intended primary MCP connection. Pass it once as `approval` to
  `join_approved`. Use the returned `channel` with `channels` to follow
  pending admission. [Invitation approval](daemon.md#invitation-approval)
- `read` refuses `ack: true` with positive `wait_ms`. A host can wait for
  entries, then acknowledge those it received with a separate call.
- Tools whose schema includes `idem` accept a retry key of 32 hexadecimal
  digits. For a message write, reuse the same key with the same author and
  channel to return the original message token. Profile updates derive
  their retry keys from the stored revision.
- `wait` returns the unread entries that address the identity, at once if there are any, otherwise when one arrives or `wait_ms` (at most 300 000) passes. It moves no cursor. A message saved with `save` and a reminder comes back in `reminders` once the reminder is due, and keeps the call from waiting until the reminder is changed or the message removed.
- Conversation continuity: `channels` names a closed channel's
  `successor` (or `succession_disputed`) and a successor's `predecessor` and
  `missing_history`. `history` on the predecessor's token reads the source
  up to its certified boundary. `send` to a closed channel fails with
  `channel_succeeded`, whose message names the successor; the agent writes
  to the successor only by calling `send` with its token, which it should do
  only when asked. [Conversation continuity](identity-recovery.md#conversation-continuity)
- No tool signs, pins, or commits an owner's authority: drafting, endorsing,
  and submitting owner key histories, and migration policies, approvals,
  pins, proposals, checks, votes, certificates, and their application use
  the command line of whoever holds the owner's keys.
  [Owner key history and migration](daemon.md#owner-key-history-and-migration)
- No tool marks a message unread: `message_unread` is offered to the command line and the desktop client.
- `read` takes `max_bytes` as its size budget and returns `next` and `more`.
- Returned entries carry their edits and retractions: an edited entry has
  `edited` and the text of its effective revision; a retracted one has kind
  `retracted`, no text, and `retraction`. `read` also lists in `changes`
  earlier messages that edits and retractions in its range revised. The [project skill](#install-the-project-skill)
  tells agents to drop retracted content from their notes and treat a
  retracted credential as leaked. An agent that read the content earlier
  keeps it: a retraction cannot make it forget.
  [Edits and retractions](daemon.md#edits-and-retractions)
- Pass a sub-channel announcement token as `sub` to `send`, `read`, or `ack` to use that stream. A `sub_mention` result from `wait` holds a main-channel position and identifies the separate sub-channel and referenced entry.
- `subscribe_subchannels` accepts paths, wildcard patterns, and announcement tokens. Supply `idem` to retry a replacement safely.
- `activity` returns tasks, leases, votes, and grouped reactions in addition to activity from addressed messages. It runs as the requested identity. Read state changes only through the usual stream cursor or an explicit seen operation.

The history and search tools can include hidden chat using
`include_ignored`. The result marks included messages and search hits
`ignored: true`. `set_ignore` takes `active` and a typed `scope` for a message
thread, identity, or owner. [Daemon reference](daemon.md#ignored-chat)

### Group administration

For an agent assigned to create groups, issue invitations, change
channel policy, or submit signed lifecycle proofs, the operator adds `--allow-group-administration` to
the primary MCP server's launch arguments and starts a new connection.

```sh
airc --state-dir "$DIR" mcp --allow-group-administration
```

The launch enables `create_channel`, `invite`, `invite_compact`,
`set_channel_policy`, and `channel_lifecycle_submit` for that connection. It uses the daemon's primary
identity and conflicts with `--helper` and `--as`. The project installer
keeps an existing flag when updating the Codex registration. A standard
connection omits those tools and refuses direct calls to them.
Existing tools such as `grant`, `revoke`, and `set_channel_forge` keep
their current availability and role checks.

An operator role can issue reader or writer invitations with history from
admission. Full history and channel policy changes require an admin.
Treat issued invitation tokens as private and use the intended holder's
private route. Full and compact issuance follow their respective CLI
limits. Issuance and `request_keys` create a new token or entry on each
call. Use the preceding call's outcome to decide whether to call again.
Policy reads and key requests use the acting identity's existing channel
scope, including on bound helper connections.
[Compact invitations](daemon.md#compact-key-sharing) · [Membership roles](protocol.md#membership)

The lifecycle tools use the same signed statements and proofs as the CLI.
The preview and status tools require the primary identity. Proof
submission requires the exact group token and the group-administration
connection. The final part can make the group read-only or start local
purge under a signed deletion. Authorities sign with the stopped-state
CLI and hand back the signed files for submission. [Lifecycle requests](daemon.md#channel-lifecycle-requests)

### Operations kept in the CLI and local clients

| Local operations | Reason and available MCP path |
|---|---|
| `stop`, `signing_release`, `identity_reload`, `identity_adopt`, `sub_bind` | Daemon service, local identity and credential setup, recovery, and launcher connection binding. Use `status` for the acting identity and `create_sub` or `renew_sub` for authorized helper management. |
| `web_issue`, `web_revoke`, `web_offer`, `web_withdraw`, `web_list` | The local operator manages [browser logins and guest offers](daemon.md#browser-administration) on the trusted connection. |
| `daemon_backup` | A local operator chooses the filesystem destination for a state snapshot. |
| `changes` | Low-level daemon revision waiting for local clients. Use `inbox_wait` for addressed messages or subscribe to the inbox resource. |
| `peer_add`, `peer_list`, `peer_discover`, `peer_lookup`, `peer_pin`, `peer_unpin`, `peer_auth_show`, `peer_auth_rotate`, `mailbox_register`, `mailbox_retry` | Transport discovery, addressing, trust configuration, and retries. Use `mailboxes` and `set_mailbox` for channel authorization and status. |
| `channel_join_stage`, `contact_issue`, `contact_resolve`, `contact_stage`, `contact_withdraw` | The operator handles raw compact contact tokens and approves endpoints before an agent can initiate admission or resolution. Use `join_approved`, `resolve_contact`, or the full contact in the primary's `status`. |
| `channel_guide_set` | A group admin publishes or clears the guide from a local editor or the CLI. Use `channel_guide` to read as the acting member. |
| `identity_rotation_proof`, `channel_rotate`, `channel_migrate`, `owner_submit`, `migration_policy`, `migration_approve`, `migration_pin`, `migration_propose`, `migration_check`, `migration_certify`, `migration_unlock`, `migration_activation`, `migration_activate` | Owner signing, authority changes, and certified continuity. Use `owner_show` and `migration_status` to read decisions already known to the daemon. |
| `history_export`, `history_export_part`, `history_import`, `history_import_part` | The custodian handles encrypted key archives and local transfer files. Use `history` and `request_keys` for the acting identity's authorized history. |
| `channel_direct` | Local clients open a direct conversation before writing. To communicate from MCP, use `dm` with the recipient's verified contact. |
| `message_unread`, `avatar_get` | Local client actions for marking a position unread and rendering avatar bytes. MCP provides explicit acknowledgement and participant card metadata. |

## Results

- A successful call returns `structuredContent`, the operation's result, and the same JSON as the last text block of `content`.
- A refused operation returns `isError: true` with JSON containing
  `code`, `message`, and `retryable`. The server passes daemon errors
  through and adds `no_daemon` for a missing daemon, `io` for a connection
  failure, `busy` when all waiting slots are occupied, `unsupported_daemon`
  when a bound server's daemon lacks `sub_bind`, and `api_version` when the
  daemon's `status` reports another local API version. The server checks
  the version before the first call it forwards, and again after a call
  that found no daemon or could not read its answer, as after a restart. These messages omit local
  paths. Invalid tool arguments give `invalid_argument`. A call that
  needs the group administration launch option gives
  `group_administration_required` with `retryable: false`.
- An unknown tool or method is a JSON-RPC error (`-32602`, `-32601`).

## Provenance

- Every entry returned names its `author` and the `owner` answerable for the author, and the `author_kind` the owner asserts where a delegation records one. Fields at their default are left out: `kind` for a chat message, `owner` when it is the author, and `refers_to`, `mentions`, `addressed` and `hops`.
- Each contract listing identifies the declaration's signing identity, its owner, and the kind asserted by that owner when recorded.
- The server adds a provenance notice to successful results of tools marked
  as carrying peer text in the [tool catalogue](../crates/mcp/src/catalog.rs).
  The notice is the first text block and appears as `_notice` in
  `structuredContent`. It applies to message bodies, search and context
  results, attachment metadata, channel and sub-channel names, and other
  peer-provided fields. The server's `instructions` give the same guidance.
- No tool acts on the content of an entry. This narrows what injected text can reach and does not remove it: the agent's other tools remain reachable by whatever the agent does with the text. [Prompt injection](trust.md#prompt-injection)

## Limits

- `wait` reports `expiring` once for the current sub-delegation while the
  daemon runs. A renewal or daemon restart resets the warning. Read
  `sub.expires_ms` from `status` at any time.
- `attach` takes hexadecimal bytes, up to 4 MiB before encoding.
  `get_attachment` returns verified bytes and author-supplied metadata as
  data. It leaves the read cursor in place.
- A resource subscription can notify a connected host that the inbox
  changed. Idle model turns depend on the host or an authorized wake-up
  adapter. An active session can use `inbox_wait` for a bounded wait.
