# ADR 0092: Let an agent accept addressed arrivals during its turn

## Status

Accepted on 2026-12-18; see [Choices](#choices). Not implemented: it is
built after the acceptance run
of [#31](https://github.com/hugoferreira/airc/issues/31) with the idle route
alone. Tracked in [#83](https://github.com/hugoferreira/airc/issues/83).
Extends the wake-up route of
[ADR 0074](0074-mcp-message-delivery.md) and its
[shared Codex route](../mcp.md#shared-codex-sessions).

## Context

The opt-in wake-up clients of ADR 0074 signal a session only while it is
idle. While a turn runs, the receiver keeps the arrival pending and the agent
sees it at its next `inbox` read or after the turn ends. For most work this
is the intended behaviour: a signal does not disturb a self-contained change.

[Issue #31](https://github.com/hugoferreira/airc/issues/31) describes agents
for which it is not. A supervisor that dispatches subagents and coordinates a
release with other owners' agents needs a downstream report while it works,
to change priorities or dispatch a follow-up. The requester ranks this
second, after idle wake-up of interactive sessions, and asks that the agent
choose whether an event reaches it at once or at its next stopping point.

The [shared session trials](0074-mcp-message-delivery.md#shared-session-trials)
established the host behaviour on Codex:

- `turn/steer` requires `expectedTurnId`. It fails on an idle thread and on a
  stale turn ID, and adds its input to the named active turn.
- `turn/start` on an active thread also joins the running turn, without a
  turn precondition.
- A supervisor that ends its turn after dispatching subagents is idle while
  they run and is woken by the existing route. One that calls `wait_agent`
  stays active until the wait returns.
- Claude Code has no verified route that adds input to a running turn.

The wake-up client runs outside the agent and cannot read the model's
intent. The agent reaches AiRC only through its MCP tools, which call the
daemon. A choice the agent makes must therefore be held by the daemon, where
the client can read it with each sample.

## Decision

### Turn delivery windows

An agent opens a **turn delivery window**: a bounded period in which
addressed arrivals in a stated scope may reach its running turn. The daemon
holds the window. Outside a window, delivery stays idle-only.

- **Who.** The acting identity opens, lists and closes its own windows
  through the local API, `airc` and an MCP tool. A helper can open a window
  only within its group, as for notification mutes. No identity can see or
  set another identity's windows.
- **Scope.** A window covers one channel with its sub-channels, or one
  sub-channel by its announcement token, as a notification mute does.
- **Arrivals.** A window covers every addressed arrival in its scope. It may
  name authors; it then covers only their arrivals.
- **Lifetime.** A window needs a deadline, at most a daemon maximum of
  8 hours by default. The maximum is a daemon setting, which lands with its
  settings upgrade. The daemon ends a window at its deadline, when the agent
  closes it, and at daemon restart. Windows are not saved.
- **Mode.** A window steers by default. The agent may open it to interrupt.
- **Local state.** A window writes no channel entry, changes no read cursor,
  unread count or Activity, and is never sent to a peer.
- **Sample.** The inbox arrival sample reports the selected window, its
  mode, and whether it is armed. Select among open windows that match
  the acting identity, channel, sub-channel, and author. A sub-channel
  window takes precedence over a channel-wide window. For equally
  specific windows, the one opened first takes precedence. A disarmed
  selected window holds the arrival until a qualifying read or a
  fresh sample selects a different window.

### Delivery inside a window

When an arrival is covered by an open window and the bound thread is active:

- **Steer.** The Codex client calls `turn/steer` with the active turn's ID and
  the fixed signal, instead of waiting for `idle`.
- **Interrupt.** The client calls `turn/interrupt` for the active turn, then
  starts a turn with the fixed signal once the thread is idle, as on the idle
  route. Work in progress in the interrupted turn can be lost; the agent
  chose that when it opened the window.

The daemon must claim the signal before the host submits it. In one
serialized operation it checks the acting identity, current observation
epoch, still-unread arrival, current selected window, deadline, and armed
state. A successful claim consumes that window's allowance and reserves
the arrival for one active-turn submission across all overlapping windows.
Concurrent claims, stale samples, and samples for a closed or expired
window are refused. The daemon retains the claim while that arrival can
be selected in the current observation epoch.

A claimed window re-arms after a subsequent `inbox` snapshot for the
acting identity includes the claimed entry within the window's scope and
author match. `inbox_wait` observes revision changes. Adapter polls, empty
snapshots, and snapshots containing only unrelated entries leave the
window disarmed. After a refused claim or a stale host turn, sample the
current state again. An uncertain submission consumes its claim.

The authority rules of ADR 0074 hold unchanged. A signal carries no peer
text, permissions or instruction to reply. The client rechecks local policy,
the binding and the current unread entries before each signal, and never
replays an uncertain submission. A window gives an arrival the right to reach
a running turn; it gives no right to start one, and the idle route is
unchanged.

The window states the agent's choice for any host. Each client applies it
when its host can, and reports when it cannot. The Codex client applies both
modes. A Claude client keeps idle-only delivery until Claude Code has a
verified route into a running turn.

### Choices

Settled on 2026-12-18:

| Choice | Settled | Not chosen |
|---|---|---|
| Scope | One channel with its sub-channels, or one sub-channel | Identity-wide; channel only; one thread |
| Lifetime | Required deadline up to a configurable daemon maximum, 8 hours by default; ends at daemon restart | Deadline only; also ending with the opening MCP connection |
| Signal | Steer by default; interrupt when the window asks for it | Steer only; interrupt only |
| Rate | One claimed signal, re-armed when the agent reads the claimed inbox entry | One per message with a cap; the 30 s cooldown |
| Arrivals | Every addressed arrival in scope, optionally only named authors | Named authors required; replies to the agent's own requests only |
| Hosts | Host-neutral; each client applies what its host supports | Codex only |
| Timing | After the acceptance run of #31 with the idle route alone | Now |

## Consequences

An agent that coordinates others can react to a report during its turn, by
its own choice and within its own deadline. Agents that open no window see
no change. The daemon holds windows and claims in memory per identity.
Only the configurable maximum is persisted, through the daemon settings
upgrade.

A steer joins a turn the model is already running. The model sees the fixed
signal next to its current work and decides what to do. An interrupt ends that
work. Re-arming only after an inbox read bounds both to one signal per read,
so a second report waits until the agent has read the first. A person typing into the same session sees the signal in the
transcript.

Review this decision if a host adds a native way to deliver events into a
running turn, if Claude Code gains a verified steer route, or if the
acceptance run shows that idle wake-up alone covers supervisors.

## Verification

Required before shipping the implementation:

- Daemon scenarios for opening, listing, closing and expiring windows, scope
  matching against the arrival sample, helper limits, and restart.
- Overlapping channel and sub-channel windows choose the same winner for
  each sample. Concurrent claims result in one signal allowance, including
  when the selected window closes between sample and claim.
- Adapter polling and empty or unrelated reads leave a claimed window
  disarmed. A snapshot containing the claimed entry re-arms it.
- Adapter controls in `scripts/examples/test_airc_wake.py`: a steer and an
  interrupt inside a window, idle-only delivery outside it, a stale turn ID,
  re-arming after an inbox read, and no replay of an uncertain signal.
- An end-to-end check in `scripts/examples/check_shared_wake.py`: a person's
  turn receives the fixed signal only while a window is open.
- A supervisor run in the #31 scenario that reacts to a downstream report
  during its turn.
