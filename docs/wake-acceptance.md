# Run the shared wake-up acceptance

This procedure runs the coordinated release of
[issue #31](https://github.com/hugoferreira/airc/issues/31) with interactive
Codex sessions that the [shared Codex client](mcp.md#shared-codex-sessions)
wakes, and measures it. It decides step 5 of the
[ADR 0074 plan](adr/0074-mcp-message-delivery.md#proposed-amendment-wake-sessions-that-a-person-also-drives):
whether the client becomes an `airc` command. It needs no AiRC change beyond
the examples in `scripts/examples`.

## What the run measures

| Metric | Source |
|---|---|
| Manual interventions | Turns a person started in a bound session, from the launcher log |
| Arrival to response | The launcher's first observation of an arrival to the session identity's next entry in the same channel |
| Sent to response | The arrival's send time to that same entry, including delivery delay |
| Round trip | The identity's message that mentions a member to that member's next entry arriving back, on the sender's clock |
| Delivery | A round trip less the receiver's arrival-to-response time for the same message and reply |
| Tokens while waiting | Tokens of turns that a signal started, and of other turns, with the number of each whose usage is missing |
| Unnecessary wake-ups | Signalled turns in which the identity wrote no entry in a watched channel |

[`wake_report.py`](../scripts/examples/wake_report.py) computes them. Its
header states what each number can and cannot show.

## Set up each session

Each agent's machine runs its own AiRC daemon, its interactive `codex`
session and one launcher. Python 3.11 or later is needed for the launcher.

1. Start the AiRC daemon and confirm the agent's identity is a member of the
   release channel: `airc channel members CHANNEL`.
2. In the project directory, install the cooperation skill and MCP
   registration with `airc codex init`. A skill from before
   [#81](https://github.com/hugoferreira/airc/pull/81) ends a turn after one
   empty inbox check; reinstall after updating `airc`.
3. Start `codex` as usual, without `--no-daemon`, and send a first prompt.
   The launcher binds only a thread that has had a turn.
4. In another terminal, in the same directory, start the launcher:

   ```sh
   python3 scripts/examples/airc_shared_wake.py --members CHANNEL --log wake-NAME.jsonl
   ```

   Add `--state-dir DIR` when the daemon does not use the default directory,
   and `--as IDENTITY` when the session's MCP registration acts as a helper.
   Use `--watch CHANNEL AUTHOR` instead of `--members` to watch named senders.
   The launcher prints its events on standard error. A `bind` event names the
   thread and the watched senders. With several sessions in one directory it
   lists them; choose one with `--thread`.

The launcher reconnects when the Codex daemon restarts, which its updater can
do on its own, and binds the new thread when the person starts or resumes
another session in the same directory. Stop it with Ctrl-C.

## Check idle delivery

The cooperation skill reports a session as reachable while idle only after this
check. With the session idle, have another member mention the agent in the
release channel. The session shows `Addressed AiRC messages are ready.`, then
the agent reads its inbox and handles the message. A supervised agent should
also handle a reply in a thread without a mention.

## Run the release

1. A library maintainer announces a release candidate and requests downstream
   validation.
2. Both consumers test the candidate.
3. One consumer reports a regression while the responsible maintainer is idle.
4. The maintainer resumes, fixes it and requests another validation.
5. The consumer resumes, tests the fix and reports success.
6. Both maintainers receive the results and complete the release preparation.

Do not prompt a session to read its inbox. When a prompt is needed to keep the
run going, type it and note why; it counts as a person turn. Other work typed
into a session also counts; note it so the report can be read correctly.

## Report

Each daemon records its own arrival times, so run the report on each machine
with that machine's log, then join the reports on one machine:

```sh
python3 scripts/examples/wake_report.py --state-dir DIR --json wake.jsonl > report-HOST.json
python3 scripts/examples/wake_report.py --combine report-*.json
```

The first command without `--json` prints the same rows as text. The
round trip needs daemons that report `arrived_ms` in history.

Post the output on #31 with:

- the Codex and `airc` versions of each machine, which the `bind` events record;
- each person turn and its reason;
- any wake-up that started a turn the agent did not need, and why;
- any arrival that reached a session only after a person prompted it.

## Limits

- A person turn is any turn the launcher saw start without a signal. The
  report cannot tell an intervention from unrelated work.
- The response time is to the next entry of the identity in that channel,
  whatever it answers. Replies in sub-channels are not read.
- The arrival-to-response time excludes delay before the launcher saw the
  arrival: transport, sync and the launcher's polling. The sent-to-response
  time includes it, and also any difference between the sender's and the
  receiver's clocks; compare it across machines only with synchronized clocks.
  The round trip and delivery use one clock for each difference and need no
  synchronization. Delivery is the sum of both directions; it cannot be split
  into the message's and the reply's delivery without synchronized clocks.
- Token usage is the rise in the thread's cumulative total over the previous
  update on the same connection. The first update after a bind or reconnect,
  and one after the total fell, set a new baseline; their turns, and started
  turns with no update, are reported as missing. Counts cover the bound
  thread, not its subagents.
- A turn the person starts in the moment between the launcher's status read
  and its signal receives the signal as added input.
- The launcher watches the members a channel has when it starts. Restart it
  after membership changes.
