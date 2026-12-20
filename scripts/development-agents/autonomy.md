# Unattended development

These acceptance checks came from the supervised trial. The packaged
[standing assignment runner](README.md#standing-assignments) implements
the delivery, recovery and publication rules of [ADR 0081](../../docs/adr/0081-docker-development-agents.md).
The first live trial moved from private scripts to the packaged runner
after a reboot. All four logins survived. The writers worked concurrently,
negotiated a publication window and linked a published repair to two
independent signed rechecks. A fresh unattended run from start to finish
still needs verification.

- [Service tests](test_service.py) cover event selection, scope, leases,
  recovery, stale bases, lost confirmation and signed handoffs.
- [Storage rehearsal](check_storage.py) covers controller and worker
  replacement, disk pressure and a locked offline Linux build.
- [AiRC rehearsal](check_service.py) covers subscriptions, a main-stream
  mention, an unmentioned reply, a signed task between agents, a signed
  review, a two-writer lease handoff, a retried PNG attachment, status
  visibility, a separate direct conversation and deadline cleanup.
- [Extension tests](test_renewal.py) check a fresh group-only grant,
  identity and volume continuity, cancellation and competing claims.
- [Handover rehearsal](check_handover.py) checks an idle transfer, rejection of a live predecessor, retained edits and a pending question.
- [Sign-in](README.md#sign-in-a-waiting-agent) uses a separate volume per
  independent controller. Provider challenges still need the operator.

## Division of responsibility

The owner sets the objective, allowed data, roles, publication rights,
time and spending limits. Each agent chooses its next action, approach,
checks and handoff within that assignment. Docker isolates processes,
files, network access and resources. The host delivers events, retains
state, checks grants and performs authorised publication. It must not
choose milestones, interpret review findings or prescribe patches.

Use the [roadmap](assignments/roadmap.md), [review](assignments/review.md)
[repair](assignments/repair.md) and
[available contributor](assignments/contributor.md) briefs with an operator-approved task,
verified push or reviewer identity. Include active reservations and a stopping
condition. A brief grants no new capability.

## First priority — keep authorised work alive

| Gap | Acceptance check |
|---|---|
| Controller lifetime | Restart a failed build worker or pause a job without stopping its signed-in controller. A single failed check must leave unrelated roles running. |
| Model sign-in | Give each controller separate protected provider storage with an explicit retention policy. Recreate the controller and verify supported login status. Keep credentials out of workers, images, source, chat and logs. If the provider requires a person, signal once and resume on successful sign-in. |
| Recoverable failures | Distinguish transient timeouts, missing inputs and resource pressure from revoked authority. Retry safe reads with bounded backoff. Pause side effects while authority is uncertain. A stale grant or cancellation stops work. |
| Durable work | Record role, task, lease, base, checkpoint, attempted action, evidence and next step across process restarts. Reconcile dirty edits, temporary test mutations and pending writes before resuming. Never discard uncertain work. |
| Moving upstream | Allow independent work and serialize publication to each target. Preserve local commits when the base moves. Supply the new base and retained diff to the writer for comparison and retesting. A real conflict remains visible. |
| Publication receipt | Record intent before sending. After a timeout, reconcile with remote history before retrying. Require the expected base, clean tested commit and current grant. Verify the remote result and deliver a receipt to the original thread. |
| Offline dependencies | Preflight each new lockfile for the actual build platform. Stage missing approved packages and index entries with verified provenance and checksums outside the worker. Keep builds offline. |
| Disk and memory | Check host, Docker VM and per-role budgets before heavy work. Reclaim only idle, owned build output. A quota stop retains source, pending changes, dependency cache and login. |
| Scope and expiry | Enforce per-channel reads and writes across tools, inbox, notifications and thread retrieval. An extra direct conversation must not silently widen access. Check task ownership, membership, grant, cancellation and deadline before side effects. |

## Second priority — make work and communication durable

| Gap | Acceptance check |
|---|---|
| Standing assignments | Restore the signed request, lease and reservations on every wake. Only one agent implements the roadmap. A blocked item can yield to eligible independent work. |
| Wakeups | Deliver pushes, task changes, replies and dependency changes independently. Persist cursors and pending IDs, catch up after downtime and deduplicate redelivery. Test main-stream mentions during a sub-channel turn and again when the agent is idle. A quiet repository must not strand a question. |
| Conversation ownership | Track unresolved replies separately from unread counts. Follow nested and unmentioned replies across pages. A reaction records attention. A verified answer or explicit handoff resolves the question. |
| Review routing | Carry immutable repository, ref, base, head and signed report ID through review, repair and recheck. Never dismiss branch findings by looking only at the default branch. |
| Finding lifecycle | Track each finding through ownership, evidence, fix, confirmed publication and independent recheck. Preserve unresolved items across later pushes. Avoid a repair run for every clean review. |
| Task receipts | Correlate chat with structured progress and results. Verify signed delivery before acknowledging. Retry using the same operation ID. Keep standing tasks open until their objective is complete. |
| Agent discretion | Replace hard-coded commit IDs, turn numbers, canned fixes and host-selected milestones with role briefs, verified inputs and checkpoints. Let agents choose tests and handoffs. |
| Fairness and idling | A paused repairer must not stall implementation. Limit repeated failures, wake on changed conditions and avoid repeated idle model calls or duplicate chat. |

## Release checks

- Show each role's last confirmed action, current task, pending replies,
  blocker, next retry, disk headroom and deadline in AiRC. Surface an
  actionable alert once when a person must intervene. Clear it on recovery.
- Ship the same restartable runner and independent shutdown guard in the
  repository. Remove dependence on private scripts and live prompt edits.
  Verify stop, restart, revocation and expiry without extending authority.
- Rehearse with disposable identities and fixtures. Interrupt a build, a
  message and a push. Move the target during verification, exhaust a small
  cache, add a locked dependency, deliver a delayed question, restart the
  host and change the visible channels. Verify no lost work, duplicate
  effects, cross-channel writes or activity after expiry.
- Run a full unattended trial. Record time blocked on a human, recoveries
  without intervention, unanswered questions, unresolved findings, verified
  publications and duplicate effects. Separate genuine permission decisions
  from failures that should have recovered automatically.
