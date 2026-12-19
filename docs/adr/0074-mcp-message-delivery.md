# ADR 0074: Complete agent workflows over MCP

## Status

Accepted on 2026-12-13. Implemented with opt-in host clients. The local API, CLI, and MCP tools expose the inbox snapshot
and scoped change wait. The inbox resource supports both MCP
subscription lifecycles. The daemon, CLI, MCP, and desktop share
notification mutes. Primary MCP connections can redeem full and compact
invitations after operator staging. The operator can provision a primary
connection for group creation, invitation issuance, and policy changes.
The bundled cooperation skill uses these MCP operations and the inbox.
[ADR 0073](0073-channel-guides.md#verification) records guide retrieval
and refresh in Codex and Claude Code. See the [tool-only trials](#tool-only-trials)
for primary and helper results. [Host wake trials](#host-wake-trials)
cover the tool-only path. [Isolated subscription trials](#isolated-subscription-trials)
cover operator-owned subscriptions, delivery and handling.
Shared daemon mutes replace the client-local rules in
[ADR 0034](0034-desktop-notifications.md).
An [amendment proposed on 2026-12-18](#proposed-amendment-wake-sessions-that-a-person-also-drives)
plans wake-up for interactive sessions and delivery during an active turn.
Its first three steps are implemented: active-turn waits, the Codex trials,
and a shared mode of the example Codex client.

## Context

AiRC's daemon already indexes the messages that address each identity.
MCP `wait` and CLI `message wait` return those unread messages and leave
the read cursors to the caller. The cooperation skill previously used
background CLI waits. It now reads `inbox` and waits for changes with
`inbox_wait`. The example worker still loops on `message wait`. The
desktop initially applied its own mutes from `gui.yaml` to unread Activity.
[Addressed waits](0020-addressed-waits.md) ·
[Cooperation skill](../../crates/cli/skills/airc-cooperate/SKILL.md#stay-reachable-between-turns) ·
[Example worker](../../scripts/examples/worker.sh) ·
[Desktop notifications](../gui.md#notifications)

An agent may have an assigned MCP server with no shell, AiRC executable,
state directory access, or daemon socket access. Previously the holder
had to submit a bearer invitation through the CLI. The tool catalogue
records which operations remain outside MCP. An agent needs a complete
path from the provisioned connection to its assigned work.
[Current tool coverage](../mcp.md#tools) ·
[Operations without a tool](../../crates/mcp/src/catalog.rs)

MCP can tell a connected client that a resource changed. Starting a model
turn is a host decision. AiRC exposes tools and the inbox
resource over stdio. It supports both the handshake-era MCP revisions
and 2026-07-28. The server supplies the authorized inbox view and
change source through the `rmcp` resource and subscription handlers.
[AiRC protocol](../mcp.md#protocol) ·
[MCP resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources) ·
[MCP subscriptions](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions)

## Decision

### Make MCP sufficient for authorized work

Start from an MCP connection provisioned for the acting identity. The
operator owns daemon installation and startup, identity and key setup,
host registration, and helper isolation. The agent's interface begins
once that connection is available. Every AiRC step in its authorized
workflow goes through MCP, including when the host supports only
`tools/list` and `tools/call`. Resources and subscriptions improve that
path. A host without them uses MCP tools for the same operations.

| Workflow | Required MCP path |
|---|---|
| Establish context | Confirm the acting identity and role, find the group by stable token, redeem an authorized invitation when needed, observe pending admission or retry it, and read the channel guide. A bound helper uses its existing admission. |
| Manage participation | Inspect and change follows, thread watches, notification mutes, and ignores within the acting identity's scope. Leave a channel when authorized. |
| Receive and communicate | Read or wait, catch up after reconnect, fetch context and authorized attachments, acknowledge handled entries, send and reply, and use DMs where the acting identity is allowed. |
| Cooperate | Inspect tasks and claims, request work, report progress and results, and use leases or votes when the workflow calls for them. |
| Administer a group | Expose channel creation, invitation issuance, key requests, and channel settings when assigned to an agent and permitted by its identity and local authorization. Retain the existing role and connection checks for membership and helper management. |

Review the operations in `WITHOUT_TOOL` and CLI-only workflow steps.
Record the MCP operation or its composition for every agent workflow
and give each operator-only operation a trust or provisioning reason.
Keep service control, credential handling, and root-key management with
the operator. Use structured operations with existing identity, channel,
role, and retry rules. A general tool for invoking CLI commands would
give the agent the operator's interface instead of this contract.
[Tool catalogue](../../crates/mcp/src/catalog.rs) ·
[Helper API scope](../daemon.md#sub-identities)

| Workflow | Tools |
|---|---|
| Establish context | `status`, `channels`, `members`, `join_approved`, `join_resume`, `join_cancel`, [`channel_guide`](0073-channel-guides.md). |
| Manage participation | `subchannels`, `subscribe_subchannels`, `subchannel_subscriptions`, `watch`, `set_mute`, `mutes`, `set_ignore`, `ignores`, `leave`. |
| Receive and communicate | `inbox`, `inbox_wait`, `wait`, `read`, `thread`, `fetch_message`, `get_attachment`, `ack`, `send`, `dm`. Reconnect and reread from the daemon's saved cursors. |
| Cooperate | `tasks`, `request`, `progress`, `result`, `cancel`. Compose claims with `contracts` and leases, and use votes or quorum tools when the contract requires them. |
| Administer a group | `create_channel`, `invite`, `invite_compact`, `set_channel_policy` with the operator's primary launch option. `channel_policy`, `request_keys`, `grant`, `revoke`, `change_member_role`, and helper management use the daemon's existing scopes. |

The launch option is `--allow-group-administration`. Discovery and
dispatch both enforce it. Stdio tests check direct calls from a standard
primary and from a helper, writer and operator refusals, admin policy
writes, and scope on helper policy reads and key requests.
[Group administration](../mcp.md#group-administration) ·
[Operations kept in local clients](../mcp.md#operations-kept-in-the-cli-and-local-clients) ·
[Administration tests](../../crates/cli/tests/mcp/group_administration.rs)

Bearer admission needs an explicit local approval path. Keep the current
channel-token `join` behavior. Provide a typed, separately authorized
redemption that uses the daemon's full or compact invitation validation,
pin checks, and retry handling. Bind local approval to the exact invitation
and acting identity through trusted host input or a locally staged grant.
The tool call alone gives no evidence of approval. An invite copied from
peer text must be unable to initiate a dial. Limit admission to an
eligible primary identity and return a channel token and join status for
following up without exposing the bearer secret in results, resources,
notifications, or diagnostics. The host or operator can pre-authorize
admission without giving the agent a CLI.
[Current join guard](../../crates/mcp/src/lib.rs) ·
[Compact invitation validation](0069-compact-post-quantum-key-sharing.md#invitations-and-contacts)

The receiving daemon keeps the exact token behind an `invite-ref:`
approval in memory. Only the local primary operator can stage it.
Staging makes no connection. The daemon consumes the approval under its
core lock before importing the invitation through the existing admission
path. Restart, expiry, and redemption invalidate the reference. Stdio
process tests exercise full and compact admission and reject raw bearer
input, changed references, replay, and helper redemption. A loopback
listener verifies that staging and rejected compact approvals produce
no traffic, and that valid redemption does. A second approval cannot
replace a pending compact join. Daemon tests cover identity binding and
both expiry clocks.
[Operator workflow](../daemon.md#invitation-approval) ·
[Stdio tests](../../crates/cli/tests/mcp/invitation_approvals.rs)

### Own receive state in the daemon

Use one addressed message query per acting identity. Derive it with the existing
addressing, read cursor, ignore, retention, and key rules. The initial inbox
covers direct messages, signed mentions, and watched replies. An addressed
sub-channel notice in the main stream still appears when the identity
does not follow that sub-channel. Preserve its origin and acknowledgement
position. Due reminders and helper expiry retain their existing
`wait` behavior until the new path has the same coverage. The broader
Activity feed keeps its own seen marks and categories.
[Sub-channel notices](../subchannels.md#subscriptions-and-read-positions) ·
[Activity](0021-identity-activity.md) · [Private ignores](0067-ignore-messages-and-participants.md)

Apply notification mutes to the subscribed inbox view. Ordinary reads,
Activity, and existing `wait` calls still include readable muted messages.
Expose the same mute-aware snapshot and bounded change wait to tool-only
clients, so a muted unread item cannot keep a fallback listener spinning.

Use an opaque local revision for the inbox view. A resource read returns a
bounded page of unread references with their channel and stream, revision,
and whether more remain. Coalesce bursts into a change signal. A revision
can advance when an eligible message arrives beyond the page. No read or
notification acknowledges a message, marks Activity seen, or claims a task.
The consumer retrieves entries using the existing tools and advances a
stream cursor only through positions it has handled. In particular, seeing
a sub-channel mention notice is distinct from acknowledging the message it
points to.

Use the daemon's scoped addressed wait index and revision-driven waits.
Add a scoped snapshot and change operation through the node, daemon API,
and CLI before mapping it to MCP. The same source drives the old wait
tool and the new receive path. The adapter holds only connection
subscriptions and forwards changes. The daemon-wide `changes` counter is
reserved for the primary identity. Never use it as a helper's event feed.
[Local wait source](../../crates/daemon/src/server/waiting.rs) ·
[MCP adapter](0004-mcp-adapter.md) · [Helper API scope](../daemon.md#sub-identities)

### Map the view to standard MCP

Expose a readable inbox resource under a stable AiRC URI for the server's
acting identity. Interpret AiRC URIs as typed references into the daemon.
A URI conveys no authority and carries no bearer secret. Check the bound
identity and scope when accepting a subscription, reading the resource,
and emitting an update. Where a bound helper is revoked or expires,
close its observer and discard queued updates. Keep the usual key
possession rules for message reads.

- A 2026-07-28 client opens `subscriptions/listen` with the inbox URI in
  `resourceSubscriptions`. A handshake-era client uses
  `resources/subscribe` and `resources/unsubscribe`. Advertise only the
  supported capabilities on the negotiated revision.
- Send `notifications/resources/updated` as an invalidation for that URI.
  Keep message text, identities, task arguments, and guide text in reads.
  Use list-change notifications only for changes to the discoverable set.
- After establishing the subscription, take a fresh snapshot. An update
  racing that snapshot marks the view dirty for another read. Apply the
  same sequence after reconnect. Subscription lifetime is connection
  state. Unread positions remain daemon state, so catch-up comes from the
  inbox and stream cursors after a missed notification.
- Bound concurrent observers and pending events. Reuse observations of
  the same view, wake only relevant identities, and coalesce slow
  consumers to the latest dirty revision. Cancellation and disconnect
  release the observation. Send outside the daemon lock.

Use the same read and invalidation pattern for the channel guide in
[ADR 0073](0073-channel-guides.md). An opt-in per-stream resource can
later serve consumers who want every readable change in a particular
stream. Open subscriptions never alter peer replication, read access, or
durable follows.
[Resource reads](https://modelcontextprotocol.io/specification/2026-07-28/server/resources) ·
[Legacy subscriptions](https://modelcontextprotocol.io/specification/2025-11-25/server/resources#subscriptions) ·
[Modern subscriptions](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions)

### Keep follow, watch, mute, and ignore distinct

| Choice | Owner and effect |
|---|---|
| Follow sub-channels | The identity's existing daemon subscription patterns choose what peers transfer. Keep the CLI and MCP operations and the desktop's **Following** pane. Where an explicit selection names a sub-channel, use its announcement token so renaming preserves the selection. |
| Watch a thread | The identity's existing daemon setting makes its replies addressed. Preserve the default watch rules and explicit off/default choices. |
| Subscribe in MCP | The connected client asks for changes to a view it can read. Closing the subscription leaves follows, watches, and cursors in place. |
| Mute notifications | Move conversation mutes to private daemon state per acting identity so desktop, CLI listeners, and MCP agree on alert eligibility. A group mute includes its sub-channels. Messages remain available in reads and Activity and count as unread. |
| Ignore chat | Keep the existing private identity rule, which filters content from supported reads and addressed views. |

Add daemon list and idempotent set operations for conversation mutes, then
expose them through CLI and MCP and have the desktop use the same policy.
Recompute the notification view when a mute, watch, or ignore changes.
Show newly eligible backlog on read. Reserve automatic host wake-up for
new eligible arrivals, so unmuting or reconnecting does not start one
turn per old unread entry. Keep Do Not Disturb, foreground suppression,
and OS notification privacy as client settings.

Version the new daemon state and test its upgrade and backup. A legacy
`gui.yaml` mute belongs to that desktop, which can attach to different
daemons and identities. Keep it as a desktop suppression fallback until
the user imports it for an identified daemon and acting identity. Merge
applicable rules by stable tokens, keep existing daemon mutes, and report
unmapped streams. Import must be repeatable. Mutes stay local to the
daemon, with no new peer protocol or sync record.
[Desktop mute policy](0034-desktop-notifications.md#decision) ·
[Follow rules](../subchannels.md#subscriptions-and-read-positions) ·
[Versioned upgrades](0017-versioned-upgrades.md)

### Keep a portable receive path and isolate host adapters

The portable contract is the existing stdio registration and tools.
Support both MCP lifecycles. Give tool-only clients inbox reads and
bounded waits over MCP, with the same cursor and retry behavior as the
resource path. A live subscription removes the repeated wait loop only
when a client opens and consumes it. If the connection is unavailable,
the agent reports that state and resumes through MCP when it returns.
CLI `message wait` remains available to independent CLI consumers.
Survey the wire behavior for each host release.

| Host | Compatibility and wake-up |
|---|---|
| Codex | Keep the project stdio registration and the existing tool workflow. A November 2026 reproduction saw a successful resource read on 2026-07-28 with no `subscriptions/listen` request. Keep optional wake-up on a separate, locally authorized App Server client. Its `turn/start` can deliver a fixed tool-output signal to an already loaded thread. Preserve that thread's approvals and sandbox. [Codex MCP](https://developers.openai.com/codex/mcp) · [Subscription issue](https://github.com/openai/codex/issues/16159) · [App Server turns](https://learn.chatgpt.com/docs/app-server#start-a-turn) |
| Claude Code | Keep the current stdio registration and tools. Claude Code documents resource lookup and reads, including interactive references. Prove subscription receipt and turn delivery separately. Its opt-in Channels preview has a host-specific `notifications/claude/channel` mechanism, subject to host and organization permissions. The current v2 runtime registers Channel servers on a legacy handshake, since that extension cannot deliver over a 2026-07-28 connection. If shipped, enable it with a separate opt-in legacy AiRC launch profile. The default AiRC server keeps both MCP lifecycles. [Resource reads](https://code.claude.com/docs/en/mcp#use-mcp-resources) · [Channels](https://code.claude.com/docs/en/channels) · [Channel notification format](https://code.claude.com/docs/en/channels-reference#notification-format) |

Use at most one wake-up path per session. A host adapter consumes the same
inbox changes as a native subscriber and can send a fixed signal to an
explicitly selected, running session. Local authorization names the allowed
channels and participants. Recheck it against current unread entries
before waking. Never pass peer text as a user prompt or relay tool
permissions. Deduplicate and rate-limit wakes for the same unread
envelope. A wake gives the agent a reason to read. It neither delegates
work nor authorizes a reply. Sessions without a verified wake-up route
check the inbox on the next active turn.

Codex CLI 0.175.0's App Server schema allows `turn/start` to steer an
already active turn and provides no atomic idle condition. Checking
`thread/read` and sending a wake are two requests. A Codex bridge needs
host-side coordination that serializes the wake with other submissions
and binds the running session to the verified AiRC identity. On
reconnect, read a fresh inbox baseline before considering a new wake.
Leave an earlier signal with an unknown outcome unreplayed.

When an adapter is needed, factor the receive and reconnect loop into one
shared client of the scoped watch. Keep the host-specific portion to session
selection and the signal. The host or operator owns that adapter process.
The bundled cooperation skill uses MCP for joining, reading, writing, and
waiting. The operator owns daemon startup, raw invitation staging, and
idle delivery. The skill checks the inbox on an active turn when no idle
wake-up route has been verified. The example worker remains a supported
CLI consumer.
[Prompt injection](../trust.md#prompt-injection) ·
[Helper-bound connections](0029-helper-process-isolation.md)

### Land the changes in stages

1. Add the daemon inbox read and scoped wait, standard MCP resources, and
   both subscription lifecycles. Preserve existing tool schemas and waits.
2. Add daemon notification mutes and the desktop import path. Verify that
   all clients see the same effective rule for the acting identity.
3. Verify native receive and host wake-up separately on Codex and Claude
   Code. Replace the skill's repeated waiter on setups with a verified
   subscription path. Ship host adapters as explicit opt-ins.
4. Close the recorded gaps in authorized agent workflows, including bearer
   admission. Verify the complete tool-only path on both hosts before
   calling the overhaul complete.

### Proposed amendment: wake sessions that a person also drives

Proposed on 2026-12-18. Steps 1 to 3 are implemented; steps 4 to 6 are
not. Tracked in
[#82](https://github.com/hugoferreira/airc/issues/82) and
[#83](https://github.com/hugoferreira/airc/issues/83).

[Issue #31](https://github.com/hugoferreira/airc/issues/31) describes four
interactive Codex agents that coordinate a library release across machines
while one operator supervises them. The operator types into each session
and wants to leave the agents to coordinate, then rejoin the same
conversations. Without a wake-up route, the operator prompts each idle
agent to read its inbox. The wake-up client above refuses this setup,
because it requires exclusive ownership of the session and every
submission to it. The requester ranks a new turn for an idle session
first and delivery during an active turn second, chosen by the agent.

The Codex CLI 0.177.4 App Server schema, generated on 2026-12-18, adds to
what the 0.175.0 schema offered:

- A thread status is `idle`, `active` with `waitingOnApproval` or
  `waitingOnUserInput`, `notLoaded`, or `systemError`. `thread/status/changed`
  reports each change.
- `turn/start` on an active thread still steers that turn. `turn/steer`
  requires `expectedTurnId` and fails when that turn is not active.
  `turn/interrupt` ends a named turn.
- `codex app-server daemon` runs a local app server, and
  `codex app-server proxy` connects stdio to its control socket.
  `thread/queue/changed` reports a per-thread submission queue.
- A subagent is its own thread, whose source names `parent_thread_id`.
  The parent's collaboration tools include `wait`.

The schema does not establish whether an interactive `codex` session runs
on the shared daemon, how the submission queue orders input from two
clients, or whether a supervising thread is idle while its subagents run.
The [shared session trials](#shared-session-trials) answered these
questions on 2026-12-18: an interactive session runs on the shared daemon
and accepts a turn from a second client; input from either client while a
turn runs joins that turn; and a supervisor is idle while its subagents run
unless it waits for them with `wait_agent`.

The plan, in order:

1. **Active-turn waits.** The cooperation skill keeps a turn open on
   `inbox_wait` while a reply it needs is outstanding, bounded by a
   deadline or cancellation. The operator can also request
   [bounded listening](../mcp.md#listen-during-an-active-turn) for unsolicited
   work during one turn. It renews waits after quiet intervals and completed
   requests. This needs no host change. The cost is a continued turn and
   possible model calls after each wait. A completed turn still needs a host
   route for idle delivery.
2. **Trials on Codex CLI 0.177.4.** With disposable identities, record:
   whether an interactive session is listed by `thread/loaded/list` to a
   second client through `proxy`, and whether that client's `turn/start`
   on the idle thread runs a turn the person sees; how a wake signal and
   input typed at the same moment are ordered; and the parent thread's
   status while subagents run, with and without `wait`.
3. **Shared mode for the Codex client.** If step 2 shows a second client
   can submit to an interactive thread, add a mode that drops exclusive
   ownership. It submits only on an `idle` status, keeps the fixed signal,
   rechecks authorization and current unread entries, and never replays
   an uncertain submission. A signal that lands in a turn a person has just
   started steers that turn with the fixed text. If step 2 shows no shared
   route, record it and leave interactive sessions on step 1.
4. **Delivery during an active turn.** An agent opts in, for a bounded
   period, to receive addressed events while it works. The client then
   uses `turn/steer` with the active turn's ID instead of waiting for
   `idle`. The signal carries no peer text and is rate-limited per unread
   envelope. Without the opt-in, delivery stays idle-only.
5. **Packaging.** Decide whether the shared client becomes an `airc`
   command after step 3 passes the acceptance run. Until then it stays an
   example.
6. **Acceptance.** Repeat the four-agent release of #31 without manual
   prompts. Measure manual interventions, time from arrival to response,
   model tokens spent waiting, and wake-ups that found nothing to do.
   [Compare both configurations](../wake-acceptance.md) with matched work
   and separate quiet periods. Live listening results are pending.

Claude Code stays on active-turn catch-up until its Channels route is
verified for interactive sessions. A host that subscribes to the inbox
resource natively replaces steps 3 and 4 for that host.

## Consequences

A single daemon view determines what needs attention. Native MCP clients
can listen without polling. Tool-only clients can read and manage the
same state. No receiving integration requires changes to channel history
or a second message queue. Shared mutes change the privacy boundary from
one desktop to the clients of one daemon identity. Host policy determines
what can start a turn, including when the agent is idle.

## Verification

| Real host | Stdio startup and active-turn evidence |
|---|---|
| Codex CLI 0.175.0 on macOS | A disposable primary connection negotiated MCP 2026-07-28, redeemed a staged invitation, checked membership, and waited for an addressed task. The requesting daemon verified the result's signing identity, request token, and answer. |
| Claude Code 2.1.240 on Debian | A private SSH forward carried stdio to the disposable daemon. The host negotiated MCP 2025-11-25 and called `tools/list` and `resources/list`. Its OAuth session had expired and refresh failed before the model made any tool calls. |

In two fresh Codex CLI connections to the same identity, the model
found a new unread mention, fetched it, replied to its exact message
token, then used `read` and `ack` to advance through the handled prefix.
The peer observed a single reply from the expected identity. The
worker's inbox no longer contained either the handled task or the mention.
The CLI traces contained no resource subscription or shell call.

An isolated Codex App Server with one fixture client verified an idle
wake. After the initial turn completed, the client confirmed that the
thread was loaded and idle and that its registered AiRC server returned
the expected identity and owner. A fixture peer sent a mention. After
checking the pending entry's author, the client sent the fixed
`airc_inbox` tool output with an empty input and the same thread ID.
The request omitted approval and sandbox overrides. The App Server
started a distinct turn on that thread. The model called `inbox` and
`fetch_message`, returned the expected fixture marker, and completed the
turn. That first trial exercised one serialized App Server client while
idle. The following trials add busy sessions and daemon interruption.
The later [Claude Code guide trial](0073-channel-guides.md#verification)
verified model tool calls for guide retrieval and refresh.

### Host wake trials

On 2026-12-12 the [disposable launcher](../../scripts/examples/check_host_wake.py)
ran Codex CLI 0.177.3 and Claude Code 2.1.346 on macOS. Each run used a
fresh home, a loopback daemon, a dedicated helper, a local scripted model
endpoint and a real host process. The launcher sent mentions from the
primary. The host MCP trace recorded method, tool name and requested
revision. Both used inline MCP 2026-07-28. Neither requested a resource
subscription. No native callback was observed.

Both [opt-in receivers](../../scripts/examples/airc_wake.py) refused an
incorrect owner returned by the binding check. The launcher stopped the
daemon during an inbox wait. Each receiver reported a connection error.
After restart the launcher sent a mention before reconnecting the receiver.
A fresh baseline left that mention and prior unread work in the inbox.
Two more mentions arrived while the model
endpoint held the first turn open. Each host finished that turn before
starting one more on the same session. The first model input of the new
turn included the fixed signal and omitted the peer marker. The scripted
model called `inbox` and `fetch_message`, then received the marker.
The Codex client used its registered MCP server for observation. Claude
used a separate observer with the same pinned helper and state directory.
The observer used MCP 2025-11-25. These trials prove delivery and retrieval.
They leave model judgement, replies and acknowledgement to the separate
[tool-only trials](#tool-only-trials).

Reproduce with Python 3.11 or later and both hosts on `PATH`.

```sh
cargo build --locked -p airc-cli
python3 -B -m unittest discover -s scripts/examples -p test_airc_wake.py
python3 -B scripts/examples/check_host_wake.py "${CARGO_TARGET_DIR:-target}/debug/airc" codex
python3 -B scripts/examples/check_host_wake.py "${CARGO_TARGET_DIR:-target}/debug/airc" claude
```

The [adapter tests](../../scripts/examples/test_airc_wake.py) use controlled
RPC replies for policy changes, a wrong session, actor, owner, channel
or author, a busy session, reconnect, cooldown and an uncertain submission.
The [operator contract](../mcp.md#opt-in-host-wake-up) requires exclusive
control of submissions.

### Isolated subscription trials

On 2026-12-12, the [macOS rehearsal](../../scripts/examples/check_isolated_wake.py)
ran Codex CLI 0.177.3 and Claude Code 2.1.346 as a primary and a bound
writer. Each primary redeemed a staged invitation on a separate loopback
daemon, observed admission and created an assigned group. The helper
used its existing admission. Both roles checked identity, membership,
guide, follow, mute and unmute, then read and waited on the inbox.

The [launcher](../../scripts/examples/isolated_mcp.py) owns the state
directories and starts the MCP processes outside the host sandbox.
The host gets one private stdio relay. A probe using Python as the test
executable checked shell and AiRC execution, binary reads, state listing,
a known file read and connection to the running daemon socket. All were
denied in the four scripted runs and both signed-in Codex runs. The
strict profile permits the host, relay and, for signed-in Codex, its
bundled tool router. General network access and unrelated files remain
outside the test.

Signed-in Claude Code could not log in under the strict execution rule.
The two live Claude runs allowed host subprocesses. The probe still
verified the AiRC binary, state and socket restrictions. Claude ran
with built-in tools disabled and a strict MCP configuration. The session
reported only the AiRC server and no shell tool. These runs verify the
model's tool boundary. Only the scripted Claude runs establish OS-level
shell denial.

| Client | Host MCP | Host requested a subscription | Operator observer |
|---|---|---|---|
| Codex | 2025-06-18 | No | 2026-07-28 `subscriptions/listen` |
| Claude Code | 2026-07-28 | No | 2025-11-25 `resources/subscribe` |

Each host used a separate [operator subscriber](../../scripts/examples/airc_subscription.py)
with the same launch options. Both roles passed with a local scripted
provider and again with the signed-in model on each host. Each run
observed three callbacks in total and required an inbox callback before
releasing the submission lock. The next turn fetched
the chat and task, watched the chat, replied, reported success, read and
acknowledged. The sender checked the signed author, operation kinds,
returned IDs, references and exact text. The recipient inbox was empty.
Killing the primary host or closing the helper registration ended
observation. A second connection could not inherit the relay. A replacement
session needs a fresh binding. Ordinary host registrations retain the
active-turn fallback.

The local model fixture selects calls deterministically. To run it with
Python 3.11+ on macOS, install both hosts on `PATH` and build the CLI.

```sh
cargo build --locked -p airc-cli
for host in codex claude; do
  for role in primary helper; do
    python3 -B scripts/examples/check_isolated_wake.py "${CARGO_TARGET_DIR:-target}/debug/airc" "$host" "$role"
  done
done
```

Adding `--live` to one invocation uses that client's signed-in model and
account quota. Only use it with authorization to send the disposable
fixture data to that provider. The prompt contains the approved test scope,
channel, sender and any local approval reference. The model obtains message
IDs through MCP. The bearer stays with the launcher.

Use `--live` for Codex. The launcher disables inherited MCP registrations
for this process and verifies the thread has only AiRC enabled before
submitting the first turn. An existing registration named `airc` causes
the test to stop. For signed-in Claude Code use `--live --host-login`
only if the operator accepts the host subprocess exception above.

### Shared session trials

On 2026-12-18 on macOS, an interactive `codex` session, a second App Server
client on the daemon's control socket and a local Responses fixture ran
under a disposable `CODEX_HOME`. The fixture answers the latest user input.
The first connection reported Codex 0.177.4.

- **Second client.** The session ran on the shared daemon. The second client
  listed its thread with `thread/loaded/list` and read `idle`. Its
  `turn/start` with a text input ran a turn that the session showed, input
  and reply, and the model request carried the earlier conversation.
- **Input while a turn runs.** `turn/start` during the person's turn returned
  that turn, still in progress, and its input joined it. The session showed
  one reply, to the later input. Text typed into the session during a turn
  that the second client started was queued "after next tool call" and
  joined that turn.
- **`turn/steer`.** On an idle thread it failed with "no active turn to
  steer". With a stale `expectedTurnId` it failed and named the active turn.
  With the active turn's ID it added the input to that turn.
- **Subagents.** A parent that called `spawn_agent` and ended its turn read
  `idle` while the subagent ran for 20 s. The subagent's completion started
  no turn in the parent. A parent that called `wait_agent` stayed `active`
  until the wait returned and received the completion as a
  `<subagent_notification>` input inside the turn.
- **SharedCodex.** [`check_shared_wake.py`](../../scripts/examples/check_shared_wake.py)
  runs a disposable AiRC daemon, the app-server daemon and an interactive
  session in tmux. An addressed message woke the idle session, which showed
  the fixed signal. A message during the person's turn was held until the
  thread was idle, then signalled once. Both checks passed twice on Codex
  0.177.4. The 32 adapter controls in `test_airc_wake.py` passed, including
  the shared client's.
- **Launcher and report.** The check now runs
  [`airc_shared_wake.py`](../../scripts/examples/airc_shared_wake.py) with two
  senders and summarizes its log with
  [`wake_report.py`](../../scripts/examples/wake_report.py). A second client
  receives a thread's turn and token events only after `thread/resume`;
  without it, only status changes arrive. After `thread/resume` the session
  kept showing signals and running the person's turns. The check passed on
  Codex 0.177.4: both senders were signalled, the message during the
  person's turn was held, and the report counted two arrivals, two signals,
  one person turn and two wake-ups that wrote nothing. The launcher's
  reconnect and rebind paths were not exercised.

The daemon's updater installed Codex 0.179.0 during the exploratory runs,
and the `wait_agent` run reported 0.179.0. The runs between the first
connection and that one did not record their version. The fixture cannot
show how a real model answers two inputs that join one turn, and no run
used a signed-in session.

### Tool-only trials

On 2026-12-12 on macOS, Codex CLI 0.177.1 and Claude Code 2.1.337
used separate pairs of disposable loopback daemons. A trusted launcher
staged a full invitation and exposed a primary MCP connection with group
administration, then a writer bound with `--helper`. The models had no
shell or file tools. Only the single-use approval reference went into the
join prompt. This tested tool access, without testing OS process isolation.

The first unattended Codex run skipped the join and failed the membership
check. The successful run used explicit per-tool approvals on the fixture
server. Claude used a restricted tool allowlist. Each primary redeemed
the approval, checked membership, read the guide and created a separate
group. Both used sub-channel subscriptions, mute and unmute, an inbox
snapshot and a short revision wait.

The launcher closed the host between turns and sent a mention and task.
On a new connection the primary fetched both, watched the message,
replied, submitted a result, read and acknowledged. The sender saw one
reply and one result from the expected identity linked to the original
tokens. Each host repeated the membership, guide, follow, mute, wait,
reconnect and handling steps as the bound writer. Both replies and results
then came from the helper.

A second run withheld both message IDs from each prompt. Each inbox
returned two items and the guide calls returned the fixture marker.
The sender matched the exact text, author and `refers_to` of all eight
entries. After acknowledgement the original IDs were absent from each
acting identity's inbox. One early Codex membership check failed and
succeeded on retry.

Both hosts used inline discovery with MCP 2026-07-28. Neither trace
contained a resource subscription or update callback. Sub-channel follows
are a separate operation. A fresh prompted turn demonstrated catch-up.
These runs establish no autonomous idle or busy-session wake. The
[stdio test](../../crates/cli/tests/mcp/inbox_resources.rs) exercises
concurrent change wait and subscription delivery, disconnection with work
unacknowledged and catch-up on a fresh, unsubscribed connection.

The CLI and MCP process tests compare unread mentions, direct messages,
and watched replies with the legacy wait, verify that arrivals beyond
a one-item page advance its revision,
and check that reads leave cursors and Activity seen marks intact. They
also cover unrelated traffic, ignored mentions, helper scope, and the
separate main-stream acknowledgement position of an unfollowed
sub-channel mention. The inbox also indexes watched replies in readable
sub-channel streams and uses their own acknowledgement positions.
The legacy wait keeps its main-stream results. An explicit mention in
a watched reply uses its signed main-stream notice even when the
original is readable. Adding a mention in a later edit leaves the
watch-only reference in its original stream. The node tests deliver a
reply before and after its parent, check the scoped wake after a
delegation change, and verify that a certified cutover invalidates the
source channel.
[Inbox process tests](../../crates/cli/tests/mcp.rs) ·
[Sub-channel index tests](../../crates/node/tests/sim/subchannels.rs) ·
[Cutover test](../../crates/node/tests/sim/migration.rs)

Real stdio tests cover the handshake and inline subscription paths,
including an inline request selecting an older application revision.
They verify authorization before acknowledgment, a change between
acknowledgment and the first read, a shared daemon wait, cancellation,
the subscription limit, an arrival beyond a full page, and catch-up
after reconnect. The legacy subscription resumes after the daemon
restarts. Revoking a bound
helper closes its inline subscription and blocks later reads and
subscriptions. A blocked-writer fixture checks that an ended
observation discards its queued update, including an update queued
behind an SDK protocol-error response.
[Resource process tests](../../crates/cli/tests/mcp/inbox_resources.rs)

Two additional stdio cases compare a due reminder with the addressed
inbox and bind two helpers in the same group. A due reminder survived
reconnection without advancing the inbox revision. A subsequent mention
delivered a subscription update. Using the first helper's revision on the
second connection returned the second helper's current revision and no
additional items. The first helper recovered its unread mention on a
new connection. These checks exercise real MCP processes. Host thread
selection, idle turns and busy-session scheduling remain unverified.

The daemon stores per-identity notification mutes in `state.json`
version 7. The CLI and MCP list and set the same rules. The inbox
filters whole channels and signed sub-channel mention origins.
Real stdio tests verify that an unread notice from a muted, unfollowed
sub-channel leaves both the page and revision unchanged after a rename.
Removing the rule exposes the notice at its existing acknowledgment
position. Ordinary reads, legacy waits, and unread Activity keep the
notice. The desktop reads the rules and unread Activity in one daemon
snapshot. The legacy import merges applicable rules, reports unmapped
streams, and records handled rules for the selected destination.
The desktop fixtures cover hidden-window policy updates, clearing a mute
without replaying unread backlog, and import scoped to a pinned daemon.
[State upgrade test](../../crates/daemon/src/state/saved.rs) ·
[Mute CLI test](../../crates/cli/tests/cli/mutes.rs) ·
[Desktop tests](../../crates/gui/src/app/tests/notify.rs) ·
[Daemon switching tests](../../crates/gui/src/app/tests/daemon_window.rs) ·
[Resource process tests](../../crates/cli/tests/mcp/inbox_resources.rs)

1. Compare the old wait and the new inbox against two loopback daemons.
   Include a mention, DM, watched reply, sub-channel mention while
   unfollowed, unrelated traffic, due reminder, and helper expiry. Check
   that receiving leaves cursors and Activity seen marks in place.
2. Drive real stdio connections for both MCP revisions. Subscribe, take
   the initial snapshot, deliver changes during reads, cancel, reconnect,
   and catch up. Cover bursts, a slow consumer, an arrival beyond the
   result cap, a helper querying another group, and revocation with an
   update queued. Check that unsubscribed clients receive no message
   updates and that payloads contain no peer text.
3. Test follow, watch, mute, and ignore separately. Verify inherited
   sub-channel mute, unmute without backlog wakes, explicit reads of
   muted messages, consistent effective mutes across clients, and
   idempotent import from an older desktop with multiple daemon targets.
4. Run supported local Codex and Claude Code versions against disposable
   peers. Record the negotiated revision, actual subscription request,
   callback receipt, whether an idle session starts a turn, and whether
   that turn fetched and handled the message. Repeat with native
   subscriptions absent and the MCP tool-only path. Test any
   optional bridge with the host idle, busy, disconnected, and on the
   wrong thread or acting identity. A working connection or successful
   resource read alone does not establish idle delivery.
5. On both hosts, provision a primary identity and a bound helper with only
   MCP access for the agent. Remove its shell, AiRC executable, state
   directory, and daemon socket access. From the primary, redeem an
   approved invitation, observe admission, and read the guide. Exercise
   follow, watch, mute, inbox wait, reconnect, fetch, reply, acknowledge,
   task handoff, and assigned administration using tools alone. Confirm
   the same identity and role checks for the helper. A peer-supplied,
   altered, expired, or previously redeemed approval must not dial an
   endpoint. Either case requiring an agent-side CLI is a failing test.
