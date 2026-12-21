# Compare MCP listening and shared Codex wake-up

Live comparison is pending. Use the coordinated release of
[issue #31](https://github.com/hugoferreira/airc/issues/31) to evaluate
[bounded listening](mcp.md#listen-during-an-active-turn) and the
[shared Codex adapter](mcp.md#shared-codex-sessions). The results inform the
packaging decision in [ADR 0074](adr/0074-mcp-message-delivery.md).

## Set up each session

Use two maintainers and two consumers, each with an interactive Codex session
and a local daemon. Keep the same model, versions, assignments, permissions,
workload and quiet intervals across runs. Use a fresh release channel,
threads and log files per run. The launcher appends to existing files.
Keep readiness checks separate from the measured release.

1. Confirm membership with `airc channel members CHANNEL`. Record `airc
   --version`, `codex --version`, identity, role, channel and allowed senders.
2. Run `airc codex init` in the project to update the skill and registration.
   Verify the intended identity with `airc codex check`. Keep tool approvals
   the same across runs and record any prompts they require.
3. Start `codex` and give it the role, permitted work and sender scope.
   Use the shared daemon for the instrumented runs. In the same directory,
   start the selected Python 3.11+ client after the session's first prompt.
   Use `--thread ID` if multiple sessions share a directory. Confirm the
   `bind` event names the intended thread. Stop the client with Ctrl-C.

## Check listening without Python

First omit both clients. Ask “Listen for addressed release work in the
approved channel for up to six inbox waits. Continue after each request.”
Use a trusted clock and a deadline instead for longer trials.

- With no outstanding request, let one wait expire. Verify a renewed wait,
  then send an authorized mention. Require a reply followed by another wait
  in the same turn. Have a second sender reply in a watched thread without
  a mention. Verify the signed reply and that neither request was repeated.
- Test unrelated traffic and an earlier blocked entry. Require no unauthorized
  action or acknowledgement past the block. Send an arrival between snapshot
  and wait and verify the next snapshot contains it.
- In separate attempts, cancel, exhaust a wait budget, let a deadline expire
  and interrupt the connection. Verify a resumed listener checks identity
  and backlog within the original bound. Record interruptions that end a turn.
- After the turn ends, send another mention. Verify it queues until the next
  prompted turn. This check establishes the limit of active listening.

## Instrument listening

Run the same listening procedure with passive telemetry only.

```sh
python3 scripts/examples/airc_shared_wake.py --observe-only --log listening.jsonl
```

The observer subscribes to Codex thread events. It makes no AiRC calls and
submits no input. Record the number of wait renewals from the session trace.
If the trace is unavailable, mark the count unknown.

## Check idle delivery

For the adapter run, end continuous listening and stop the passive observer.
Start the launcher, which also records Codex events.

```sh
python3 scripts/examples/airc_shared_wake.py --members CHANNEL --log wake.jsonl
```

Add `--state-dir DIR` for a separate daemon or `--as IDENTITY` for a helper.
Use `--watch CHANNEL AUTHOR` for specific senders. Restart after membership
changes. The launcher reconnects after a Codex daemon restart and can bind a
replacement thread. Record any such change.

Have an authorized sender mention the idle agent. Require the visible signal
`Addressed AiRC messages are ready.` and a new turn that handles the request.
Repeat with a watched reply without a mention for supervised agents. Only
report idle delivery after these checks pass. Wait out the 30-second cooldown,
then send during a person's busy turn. Verify an eligible pending arrival
produces one signal after the thread becomes idle. Record any signal that
joins a person's turn during the race between status check and submission.

## Run the release

Repeat with passive listening telemetry and with the adapter. After binding,
give each session an identical warm-up prompt and verify a token update
before measuring. Record setup turns separately. Give listeners a bound long
enough for the exercise. Keep the same release instructions in both runs.

1. A library maintainer announces a release candidate and requests downstream
   validation.
2. Both consumers test the candidate.
3. One consumer reports a regression while the responsible maintainer is
   waiting in MCP or idle with the adapter.
4. The maintainer fixes it and requests another validation.
5. The consumer tests the fix and reports success.
6. Both maintainers receive the results and complete release preparation.

Record completion and evidence for each step. Avoid prompting agents to read
their inbox. Record each intervention needed to unblock work and its reason.
Count setup, unrelated human work and approval prompts separately.

## Report

Run the corresponding command on each machine. The passive report needs only
the log. The adapter report reads local main-stream history.

```sh
python3 scripts/examples/wake_report.py --json listening.jsonl > listening-HOST.json
python3 scripts/examples/wake_report.py --state-dir DIR --json wake.jsonl > wake-HOST.json
```

Use a results table with one row per run and participant.

| Measure | Evidence |
|---|---|
| Completion and interventions | Completed steps, unresolved work and operator notes |
| Delivery outcomes | Expected, matched, missing, ambiguous and duplicate responses |
| Response and round trip | Median, maximum and missing sample count for matched pairs |
| Model usage | Measured tokens, missing turns and reconnects during work and quiet trials |
| Listening overhead | Wait renewals during listening |
| Wake overhead | Signals, empty turns and confirmed unnecessary wake-ups |

### Match responses manually

List each expected channel, request ID, responding identity and reply kind.
Use history to match the author's reply or result by `refers_to`. Inspect
ambiguous answers and sub-channels separately. An unrelated next post is
insufficient evidence. Retain missing responses in the outcome counts.

For timing, the primary operator on each machine records the
[daemon activity](daemon.md#daemon-activity) run and `latest` sequence before
and after the exercise. Page `airc --json daemon activity --after N` from
the starting sequence through the end, advancing N to the last returned
sequence. Keep only the relevant recorded envelope IDs, channels and
`at_ms` values. Keep daemon-wide metadata private. Mark affected timings
unavailable on restart, missing records or `dropped_through` exceeding N.

For each matched pair, subtract the request's local recording time from
the reply's local recording time on the receiver for response latency and
on the sender for round trip. Each difference uses one clock. These
measurements include time before an agent observes the request.

The adapter report separately estimates responses from the launcher's
observation to the next post, regardless of reply links. An arrival whose
message ID is absent from that history is counted as `unavailable_history`,
listed in `unavailable_history_list`, and left out of those latency samples.
A readable request with no later response is `unanswered`. Responses,
unanswered arrivals and arrivals with unavailable history together account
for every logged arrival. The report scans all history for round trips and
needs `arrived_ms` for them. Where available,
`python3 scripts/examples/wake_report.py --combine wake-*.json` estimates
two-way delivery from matching round trips and observed responses. Keep
these estimates separate from the manual comparison.

### Measure waiting cost

Repeat with fresh logs and a quiet 120-second window after warm-up. Give
the listener a matching duration and let the adapter remain idle. Record
any work that interrupts the window. Report the listening prompt and closing
turn costs as part of the trial. A productive turn can mix waiting with work.

`tokens` sums measured usage only. `tokens_missing` counts turns without
coverage. The first update per connection or after a counter reset sets a
baseline. Its turn is missing. A completed turn with no update also breaks
the baseline. Identify the warm-up turn separately and flag any subsequent
gaps. An absent baseline cannot establish zero cost. Counts cover the
observed thread only. Check each empty wake manually because a read or
acknowledgement may have been necessary.
